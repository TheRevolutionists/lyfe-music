//! Recorded instruments: real pianos, strings, brass, woodwinds, mallets and an acoustic drum kit,
//! each a plugin of its own (`lyfe_inst_<id>`) that plays the multi-sampled recordings in
//! [`crate::library`].
//!
//! Each note picks the recording for its key and velocity (alternating between recordings made at
//! the same level), pitches it from its root with cubic interpolation (which also converts the
//! recording's rate), loops sustained instruments, and fades out over the instrument's release.
//! The sustain pedal holds notes; one-shot instruments ring out. Tone is a gentle low-pass, and
//! Lofi adds tape wobble, a darker top, hiss and soft saturation (the Lofi Piano starts with it on).

use std::sync::Arc;
use std::time::Duration;

use super::synth::{Event, EventKind, EventQueue, MAX_EVENTS};
use crate::library::{self, Instrument};
use crate::params::{Params, lin, log};
use crate::util::{Smoother, frames_in, ms_to_samples, sane_channels, sane_sr};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Unit, db_to_gain};
use std::f32::consts::TAU;

const LEVEL: usize = 0;
const TRANSPOSE: usize = 1;
const ATTACK: usize = 2;
const RELEASE: usize = 3;
const TONE: usize = 4;
const VELOCITY: usize = 5;
const LOFI: usize = 6;

macro_rules! params {
    ($lofi:expr) => {
        [
            lin("level", "Level", -48.0, 12.0, 0.0, Unit::Db),
            lin("transpose", "Transpose", -24.0, 24.0, 0.0, Unit::Semitones),
            log("attack", "Attack", 0.5, 2000.0, 1.0, Unit::Ms),
            lin("release", "Release", 10.0, 400.0, 100.0, Unit::Percent),
            lin("tone", "Tone", 0.0, 100.0, 100.0, Unit::Percent),
            lin("velocity", "Velocity Sens", 0.0, 100.0, 60.0, Unit::Percent),
            lin("lofi", "Lofi", 0.0, 100.0, $lofi, Unit::Percent),
        ]
    };
}

static PARAMS: [ParamInfo; 7] = params!(0.0);
static LOFI_PARAMS: [ParamInfo; 7] = params!(75.0);

/// The plugin id prefix; the rest is the instrument's folder under `sounds/`.
pub const PREFIX: &str = "lyfe_inst_";

macro_rules! instruments {
    ($( $group:literal, $id:literal, $name:literal, $short:literal, $params:ident; )*) => {
        /// Each instrument's family ("Keys", "Strings", ...), in [`INFOS`] order.
        pub static GROUPS: &[&str] = &[ $( $group, )* ];
        /// Every recorded instrument, in menu order.
        pub static INFOS: &[PluginInfo] = &[
            $( PluginInfo {
                id: concat!("lyfe_inst_", $id),
                name: $name,
                short_name: $short,
                category: Category::Instrument,
                params: &$params,
                is_instrument: true,
                audiosuite: false,
            }, )*
        ];
    };
}

instruments! {
    "Keys", "grand_piano", "Grand Piano", "GrandPno", PARAMS;
    "Keys", "upright_piano", "Upright Piano", "Upright", PARAMS;
    "Keys", "lofi_piano", "Lofi Piano", "LofiPno", LOFI_PARAMS;
    "Keys", "electric_piano", "Electric Piano", "E.Piano", PARAMS;
    "Keys", "harpsichord", "Harpsichord", "Harpsi", PARAMS;
    "Keys", "pipe_organ", "Pipe Organ", "Organ", PARAMS;
    "Keys", "clavinet", "Clavinet", "Clav", PARAMS;
    "Strings", "violin", "Violin", "Violin", PARAMS;
    "Strings", "violins", "Violin Section", "Violins", PARAMS;
    "Strings", "viola", "Viola Section", "Violas", PARAMS;
    "Strings", "cello", "Cello Section", "Cellos", PARAMS;
    "Strings", "double_bass", "Double Bass", "DblBass", PARAMS;
    "Strings", "pizzicato", "Pizzicato Strings", "Pizz", PARAMS;
    "Strings", "harp", "Harp", "Harp", PARAMS;
    "Brass", "trumpet", "Trumpet", "Trumpet", PARAMS;
    "Brass", "french_horn", "French Horn", "Horn", PARAMS;
    "Brass", "trombone", "Trombone", "Trombone", PARAMS;
    "Brass", "tuba", "Tuba", "Tuba", PARAMS;
    "Woodwinds", "flute", "Flute", "Flute", PARAMS;
    "Woodwinds", "clarinet", "Clarinet", "Clarinet", PARAMS;
    "Woodwinds", "oboe", "Oboe", "Oboe", PARAMS;
    "Woodwinds", "bassoon", "Bassoon", "Bassoon", PARAMS;
    "Woodwinds", "tenor_sax", "Tenor Sax", "TenorSax", PARAMS;
    "Woodwinds", "harmonica", "Harmonica", "Harmonic", PARAMS;
    "Woodwinds", "recorder", "Recorder", "Recorder", PARAMS;
    "Mallets & Bells", "marimba", "Marimba", "Marimba", PARAMS;
    "Mallets & Bells", "vibraphone", "Vibraphone", "Vibes", PARAMS;
    "Mallets & Bells", "xylophone", "Xylophone", "Xylo", PARAMS;
    "Mallets & Bells", "glockenspiel", "Glockenspiel", "Glock", PARAMS;
    "Mallets & Bells", "tubular_bells", "Tubular Bells", "Bells", PARAMS;
    "Mallets & Bells", "kalimba", "Kalimba", "Kalimba", PARAMS;
    "Plucked", "dulcimer", "Dulcimer", "Dulcimer", PARAMS;
    "Drums", "drum_kit", "Acoustic Drum Kit", "DrumKit", PARAMS;
}

/// The family of a recorded instrument by plugin id.
pub fn group(id: &str) -> Option<&'static str> {
    INFOS.iter().position(|i| i.id == id).and_then(|i| GROUPS.get(i).copied())
}

/// The description of a recorded instrument by plugin id.
pub fn info(id: &str) -> Option<&'static PluginInfo> {
    INFOS.iter().find(|i| i.id == id)
}

/// The instrument's folder name for a plugin id.
pub fn folder(id: &str) -> Option<&str> {
    id.strip_prefix(PREFIX)
}

const VOICES: usize = 48;
const SILENT: f32 = 1.0e-4;
/// Hi-hat notes that cut off a ringing open hat (General MIDI 42 closed, 44 pedal; 46 open).
const OPEN_HAT: u8 = 46;

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Attack,
    Hold,
    Release,
}

#[derive(Clone, Copy)]
struct Voice {
    active: bool,
    key: u8,
    zone: usize,
    pos: f64,
    step: f64,
    gain: f32,
    env: f32,
    stage: Stage,
    att_inc: f32,
    rel: f32,
    /// Released by a note-off while the sustain pedal was down.
    pedal: bool,
    age: u64,
}

impl Voice {
    const OFF: Voice = Voice {
        active: false,
        key: 0,
        zone: 0,
        pos: 0.0,
        step: 1.0,
        gain: 0.0,
        env: 0.0,
        stage: Stage::Release,
        att_inc: 1.0,
        rel: 0.0,
        pedal: false,
        age: 0,
    };
}

/// 4-point cubic (Catmull-Rom) read of `s` at `i + t`, clamped at the ends.
#[inline]
fn cubic(s: &[f32], i: usize, t: f32) -> f32 {
    let n = s.len();
    let at = |k: isize| s[(k.clamp(0, n as isize - 1)) as usize];
    let i = i as isize;
    let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
    b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
}

/// A recorded instrument.
pub struct Sampled {
    info: &'static PluginInfo,
    p: Params,
    sr: f32,
    ch: usize,
    offline: bool,
    inst: Option<Arc<Instrument>>,
    events: EventQueue,
    level: Smoother,
    voices: [Voice; VOICES],
    clock: u64,
    sustain: bool,
    round_robin: [u8; 128],
    // Tone and lofi.
    lp: [f32; 2],
    lp_coef: f32,
    wow_phase: [f32; 2],
    noise: u32,
}

impl Sampled {
    pub fn new(info: &'static PluginInfo) -> Self {
        if let Some(f) = folder(info.id) {
            library::request(f);
        }
        let mut s = Self {
            info,
            p: Params::new(info.params),
            sr: 48_000.0,
            ch: 2,
            offline: false,
            inst: None,
            events: EventQueue::new(),
            level: Smoother::new(1.0),
            voices: [Voice::OFF; VOICES],
            clock: 0,
            sustain: false,
            round_robin: [0; 128],
            lp: [0.0; 2],
            lp_coef: 1.0,
            wow_phase: [0.0, 0.37],
            noise: 0x2545_F491,
        };
        s.update();
        s
    }

    fn update(&mut self) {
        self.level.set(db_to_gain(self.p.v(LEVEL)));
        // Tone: 100% is open; lower is darker. Lofi darkens the top as well.
        let tone = self.p.v(TONE) / 100.0;
        let lofi = self.p.v(LOFI) / 100.0;
        let mut hz = 700.0 * 30f32.powf(tone);
        if lofi > 0.0 {
            hz = hz.min(16_000.0 - 13_200.0 * lofi);
        }
        self.lp_coef = if tone >= 0.999 && lofi <= 0.0 { 1.0 } else { 1.0 - (-TAU * hz / self.sr).exp() };
    }

    fn instrument(&mut self) -> Option<Arc<Instrument>> {
        if self.inst.is_none() {
            let f = folder(self.info.id)?;
            self.inst = if self.offline { library::wait(f, Duration::from_secs(30)) } else { library::ready(f) };
        }
        self.inst.clone()
    }

    /// The recording for `key` at `vel`, alternating between equal choices.
    fn pick(&mut self, inst: &Instrument, key: u8, vel: u8) -> Option<usize> {
        let fits = |z: &library::Zone| z.lo <= key && key <= z.hi && z.vlo <= vel && vel <= z.vhi;
        let count = inst.zones.iter().filter(|z| fits(z)).count();
        if count > 0 {
            let turn = usize::from(self.round_robin[usize::from(key)]) % count;
            self.round_robin[usize::from(key)] = self.round_robin[usize::from(key)].wrapping_add(1);
            return inst.zones.iter().enumerate().filter(|(_, z)| fits(z)).nth(turn).map(|(i, _)| i);
        }
        // A gap in the map: the closest recording by key, then by velocity.
        inst.zones
            .iter()
            .enumerate()
            .min_by_key(|(_, z)| {
                let dk = if key < z.lo { z.lo - key } else { key.saturating_sub(z.hi) };
                let dv = if vel < z.vlo { z.vlo - vel } else { vel.saturating_sub(z.vhi) };
                u32::from(dk) * 256 + u32::from(dv)
            })
            .map(|(i, _)| i)
    }

    fn release_coef(&self, inst: &Instrument, fast: bool) -> f32 {
        let ms = if fast { 25.0 } else { inst.release_ms * self.p.v(RELEASE) / 100.0 };
        (0.001f32.ln() / ms_to_samples(ms, self.sr).max(1.0)).exp()
    }

    fn release_voice(&mut self, i: usize, fast: bool) {
        let Some(inst) = self.inst.clone() else { return };
        let rel = self.release_coef(&inst, fast);
        let v = &mut self.voices[i];
        v.stage = Stage::Release;
        v.rel = rel;
        v.pedal = false;
    }

    fn note_on_now(&mut self, key: u8, vel: u8) {
        if vel == 0 {
            self.note_off_now(key);
            return;
        }
        let Some(inst) = self.instrument() else { return };
        // Restriking a key (or closing the hi-hat) quickly fades what it was still playing.
        for i in 0..VOICES {
            let v = self.voices[i];
            let choke = inst.one_shot && (key == 42 || key == 44) && v.key == OPEN_HAT;
            // Notes held by the pedal are still in their hold stage, so they're faded here too.
            if v.active && (v.key == key || choke) && v.stage != Stage::Release {
                self.release_voice(i, true);
            }
        }
        let Some(zi) = self.pick(&inst, key, vel) else { return };
        let z = &inst.zones[zi];
        let semis = f64::from(key) + f64::from(self.p.v(TRANSPOSE)) - f64::from(z.root) + f64::from(z.tune) / 100.0;
        let step = 2f64.powf(semis / 12.0) * f64::from(z.rate) / f64::from(self.sr);
        let sens = self.p.v(VELOCITY) / 100.0;
        let v01 = f32::from(vel) / 127.0;
        let gain = (1.0 - sens) + sens * v01.powf(1.4);
        let att = ms_to_samples(self.p.v(ATTACK), self.sr).max(1.0);
        // Steal the quietest releasing voice, else the oldest.
        let slot = (0..VOICES)
            .find(|&i| !self.voices[i].active)
            .or_else(|| {
                (0..VOICES).filter(|&i| self.voices[i].stage == Stage::Release).min_by(|&a, &b| self.voices[a].env.total_cmp(&self.voices[b].env))
            })
            .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0));
        self.clock += 1;
        self.voices[slot] = Voice {
            active: true,
            key,
            zone: zi,
            pos: 0.0,
            step,
            gain,
            env: 0.0,
            stage: Stage::Attack,
            att_inc: 1.0 / att,
            rel: 0.0,
            pedal: false,
            age: self.clock,
        };
    }

    fn note_off_now(&mut self, key: u8) {
        let Some(inst) = self.inst.clone() else { return };
        if inst.one_shot {
            return;
        }
        for i in 0..VOICES {
            let v = self.voices[i];
            if v.active && v.key == key && v.stage != Stage::Release && !v.pedal {
                if self.sustain {
                    self.voices[i].pedal = true;
                } else {
                    self.release_voice(i, false);
                }
            }
        }
    }

    fn apply(&mut self, kind: EventKind) {
        match kind {
            EventKind::On(k, v) => self.note_on_now(k, v),
            EventKind::Off(k) => self.note_off_now(k),
            EventKind::Sustain(down) => {
                self.sustain = down;
                if !down {
                    for i in 0..VOICES {
                        if self.voices[i].active && self.voices[i].pedal {
                            self.release_voice(i, false);
                        }
                    }
                }
            }
            EventKind::AllOff => {
                for i in 0..VOICES {
                    if self.voices[i].active {
                        self.release_voice(i, true);
                    }
                }
                self.sustain = false;
            }
            _ => {}
        }
    }

    fn noise(&mut self) -> f32 {
        let mut x = self.noise;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.noise = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }

    /// One stereo frame of every sounding voice.
    fn render(&mut self, inst: &Instrument, wow: f64) -> [f32; 2] {
        let mut out = [0.0f32; 2];
        for v in &mut self.voices {
            if !v.active {
                continue;
            }
            let Some(z) = inst.zones.get(v.zone) else {
                v.active = false;
                continue;
            };
            let frames = z.frames();
            if z.loop_end > 0 && v.pos >= z.loop_end as f64 {
                v.pos -= (z.loop_end - z.loop_start) as f64;
            }
            let i = v.pos as usize;
            if i + 1 >= frames && z.loop_end == 0 {
                v.active = false;
                continue;
            }
            let t = (v.pos - i as f64) as f32;
            let l = cubic(&z.channels[0], i, t);
            let r = z.channels.get(1).map_or(l, |c| cubic(c, i, t));
            match v.stage {
                Stage::Attack => {
                    v.env += v.att_inc;
                    if v.env >= 1.0 {
                        v.env = 1.0;
                        v.stage = Stage::Hold;
                    }
                }
                Stage::Hold => {}
                Stage::Release => {
                    v.env *= v.rel;
                    if v.env < SILENT {
                        v.active = false;
                    }
                }
            }
            let g = v.gain * v.env;
            out[0] += l * g;
            out[1] += r * g;
            v.pos += v.step * wow;
        }
        out
    }
}

impl Plugin for Sampled {
    fn info(&self) -> &'static PluginInfo {
        self.info
    }

    fn set_param(&mut self, id: &str, value: f32) -> bool {
        if self.p.set(id, value).is_some() {
            self.update();
            true
        } else {
            false
        }
    }

    fn param(&self, id: &str) -> Option<f32> {
        self.p.get(id)
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        let old = self.sr;
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        self.level.set_time(20.0, self.sr);
        // Voices already sounding keep their pitch at the new rate.
        let ratio = f64::from(old) / f64::from(self.sr);
        for v in &mut self.voices {
            v.step *= ratio;
        }
        self.update();
        self.reset();
    }

    fn set_offline(&mut self, offline: bool) {
        self.offline = offline;
    }

    fn reset(&mut self) {
        self.voices = [Voice::OFF; VOICES];
        self.sustain = false;
        self.lp = [0.0; 2];
        self.events.clear();
        self.level.snap();
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.ch.min(io.len());
        let frames = frames_in(io, frames, ch);
        let mut evs = [Event { offset: 0, kind: EventKind::AllOff }; MAX_EVENTS];
        let count = {
            let sorted = self.events.sorted();
            for (d, s) in evs.iter_mut().zip(sorted) {
                *d = *s;
            }
            sorted.len().min(MAX_EVENTS)
        };
        self.events.clear();
        let inst = self.instrument();
        let lofi = self.p.v(LOFI) / 100.0;
        let wow_inc = [TAU * 0.55 / self.sr, TAU * 4.7 / self.sr];
        let mut next = 0;
        for n in 0..frames {
            while next < count {
                let e = evs[next];
                if e.offset > n && n + 1 < frames {
                    break;
                }
                self.apply(e.kind);
                next += 1;
            }
            let mut y = [0.0f32; 2];
            if let Some(inst) = inst.as_deref() {
                let wow = if lofi > 0.0 {
                    self.wow_phase[0] = (self.wow_phase[0] + wow_inc[0]) % TAU;
                    self.wow_phase[1] = (self.wow_phase[1] + wow_inc[1]) % TAU;
                    1.0 + f64::from(lofi * (0.0035 * self.wow_phase[0].sin() + 0.0012 * self.wow_phase[1].sin()))
                } else {
                    1.0
                };
                y = self.render(inst, wow);
            }
            if self.lp_coef < 1.0 {
                for (c, s) in y.iter_mut().enumerate() {
                    self.lp[c] += self.lp_coef * (*s - self.lp[c]);
                    *s = self.lp[c];
                }
            }
            if lofi > 0.0 {
                let hiss = self.noise() * 0.006 * lofi;
                let drive = 1.0 + 2.5 * lofi;
                for s in &mut y {
                    *s = (*s * drive + hiss).tanh() / drive.tanh();
                }
            }
            let g = self.level.next();
            if ch >= 2 {
                io[0][n] = y[0] * g;
                io[1][n] = y[1] * g;
                for b in io.iter_mut().take(ch).skip(2) {
                    b[n] = 0.0;
                }
            } else if ch == 1 {
                io[0][n] = 0.5 * (y[0] + y[1]) * g;
            }
        }
        for e in evs.iter().take(count).skip(next) {
            self.apply(e.kind);
        }
    }

    fn tail_samples(&self) -> usize {
        let ms = self.inst.as_ref().map_or(2000.0, |i| i.release_ms * self.p.v(RELEASE) / 100.0 * 2.0 + 8000.0);
        ms_to_samples(ms, self.sr) as usize
    }

    fn note_on(&mut self, offset: usize, note: u8, velocity: u8) {
        self.events.push(offset, EventKind::On(note, velocity));
    }

    fn note_off(&mut self, offset: usize, note: u8) {
        self.events.push(offset, EventKind::Off(note));
    }

    fn midi(&mut self, offset: usize, msg: [u8; 3]) {
        let [status, d1, d2] = msg;
        let kind = match (status & 0xF0, d1) {
            (0xB0, 64) => EventKind::Sustain(d2 >= 64),
            (0xB0, 120 | 123) => EventKind::AllOff,
            _ => return,
        };
        self.events.push(offset, kind);
    }

    fn all_notes_off(&mut self) {
        self.events.push(0, EventKind::AllOff);
    }
}

#[cfg(test)]
#[path = "sampled_tests.rs"]
mod tests;
