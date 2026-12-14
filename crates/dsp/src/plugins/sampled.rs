//! Recorded instruments: real pianos, guitars, strings, brass, woodwinds, mallets and an acoustic
//! drum kit, each a plugin of its own (`lyfe_inst_<id>`) that plays the multi-sampled recordings in
//! [`crate::library`].
//!
//! Each note picks the recording for its key and velocity, taking turns between recordings made at
//! the same strength, and is resampled to its pitch with an 8-point windowed sinc. The recordings
//! are levelled against each other, so one smooth curve from key velocity to loudness is all that
//! decides how loud a note is; inside a velocity layer a softer note is a little darker too, as on
//! the real thing. Held instruments loop until the key comes up. Pianos damp like pianos: bass
//! strings take longer, the top strings have no dampers, and the key and the strings can be heard
//! as the damper lands.
//!
//! Every instrument stands in a small stereo room (Room), and has Tone (a gentle low-pass), Width
//! and Lofi (tape wobble, a darker top, hiss and soft saturation). Electric pianos add their
//! stereo tremolo and a drive, held instruments a vibrato, the grand its key noise.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use super::synth::{Event, EventKind, EventQueue, MAX_EVENTS};
use crate::library::{self, Instrument, Plays, Zone};
use crate::params::{Params, lin, log};
use crate::space::{Shape, Space};
use crate::util::{Rng, Smoother, flush, frames_in, ms_to_samples, sane_channels, sane_sr};
use crate::{Category, Plugin, PluginInfo, Unit, db_to_gain};
use std::f32::consts::TAU;

const LEVEL: usize = 0;
const TRANSPOSE: usize = 1;
const ATTACK: usize = 2;
const RELEASE: usize = 3;
const TONE: usize = 4;
const VELOCITY: usize = 5;
const LOFI: usize = 6;
const ROOM: usize = 7;
const WIDTH: usize = 8;

/// The controls every instrument has, with its own starting room and lofi, then its extra ones.
macro_rules! controls {
    ($room:expr, $lofi:expr $(, $extra:expr)*) => {
        &[
            lin("level", "Level", -48.0, 12.0, 0.0, Unit::Db),
            lin("transpose", "Transpose", -24.0, 24.0, 0.0, Unit::Semitones),
            log("attack", "Attack", 0.5, 2000.0, 1.0, Unit::Ms),
            lin("release", "Release", 10.0, 400.0, 100.0, Unit::Percent),
            lin("tone", "Tone", 0.0, 100.0, 100.0, Unit::Percent),
            lin("velocity", "Velocity Sens", 0.0, 100.0, 60.0, Unit::Percent),
            lin("lofi", "Lofi", 0.0, 100.0, $lofi, Unit::Percent),
            lin("room", "Room", 0.0, 100.0, $room, Unit::Percent),
            lin("width", "Width", 0.0, 200.0, 100.0, Unit::Percent),
            $($extra,)*
        ]
    };
}
/// Rings on its own, or has nothing extra to control.
macro_rules! plain {
    ($room:expr) => {
        controls!($room, 0.0)
    };
}
/// Held notes: bowed and blown.
macro_rules! held {
    ($room:expr) => {
        controls!($room, 0.0, lin("vibrato", "Vibrato", 0.0, 100.0, 0.0, Unit::Percent))
    };
}
/// Electric pianos.
macro_rules! electric {
    ($room:expr, $trem:expr, $drive:expr) => {
        controls!(
            $room,
            0.0,
            lin("tremolo", "Tremolo", 0.0, 100.0, $trem, Unit::Percent),
            log("trem_rate", "Trem Rate", 0.5, 12.0, 4.6, Unit::Hz),
            lin("drive", "Drive", 0.0, 100.0, $drive, Unit::Percent)
        )
    };
}

/// The plugin id prefix; the rest is the instrument's folder under `sounds/`.
pub const PREFIX: &str = "lyfe_inst_";

macro_rules! instruments {
    ($( $group:literal, $id:literal, $name:literal, $short:literal, $params:expr; )*) => {
        /// Each instrument's family ("Keys", "Strings", ...), in [`INFOS`] order.
        pub static GROUPS: &[&str] = &[ $( $group, )* ];
        /// Every recorded instrument, in menu order.
        pub static INFOS: &[PluginInfo] = &[
            $( PluginInfo {
                id: concat!("lyfe_inst_", $id),
                name: $name,
                short_name: $short,
                category: Category::Instrument,
                params: $params,
                is_instrument: true,
                audiosuite: false,
            }, )*
        ];
    };
}

instruments! {
    "Keys", "grand_piano", "Grand Piano", "GrandPno", controls!(14.0, 0.0, lin("key_noise", "Key Noise", 0.0, 100.0, 50.0, Unit::Percent));
    "Keys", "upright_piano", "Upright Piano", "Upright", plain!(14.0);
    "Keys", "lofi_piano", "Lofi Piano", "LofiPno", controls!(22.0, 55.0);
    "Keys", "electric_piano", "Electric Piano", "E.Piano", electric!(10.0, 35.0, 12.0);
    "Keys", "wurlitzer", "Wurlitzer", "Wurli", electric!(10.0, 0.0, 22.0);
    "Keys", "cp80", "Electric Grand", "E.Grand", electric!(12.0, 0.0, 0.0);
    "Keys", "pianet", "Pianet", "Pianet", electric!(10.0, 0.0, 10.0);
    "Keys", "clavinet", "Clavinet", "Clav", electric!(6.0, 0.0, 10.0);
    "Keys", "harpsichord", "Harpsichord", "Harpsi", plain!(18.0);
    "Keys", "pipe_organ", "Pipe Organ", "Organ", held!(30.0);
    "Guitars & Bass", "nylon_guitar", "Nylon Guitar", "Nylon", plain!(18.0);
    "Guitars & Bass", "electric_guitar", "Electric Guitar", "E.Guitar", electric!(12.0, 0.0, 0.0);
    "Guitars & Bass", "bass_guitar", "Bass Guitar", "E.Bass", controls!(0.0, 0.0, lin("drive", "Drive", 0.0, 100.0, 0.0, Unit::Percent));
    "Guitars & Bass", "upright_bass", "Upright Bass", "UprtBass", plain!(8.0);
    "Strings", "violin", "Violin", "Violin", held!(20.0);
    "Strings", "violins", "Violin Section", "Violins", held!(22.0);
    "Strings", "viola", "Viola Section", "Violas", held!(22.0);
    "Strings", "solo_cello", "Solo Cello", "SoloCelo", held!(20.0);
    "Strings", "cello", "Cello Section", "Cellos", held!(22.0);
    "Strings", "double_bass", "Double Bass", "DblBass", held!(16.0);
    "Strings", "pizzicato", "Pizzicato Strings", "Pizz", plain!(24.0);
    "Strings", "harp", "Harp", "Harp", plain!(22.0);
    "Brass", "trumpet", "Trumpet", "Trumpet", held!(20.0);
    "Brass", "french_horn", "French Horn", "Horn", held!(26.0);
    "Brass", "trombone", "Trombone", "Trombone", held!(20.0);
    "Brass", "tuba", "Tuba", "Tuba", held!(16.0);
    "Woodwinds", "flute", "Flute", "Flute", held!(22.0);
    "Woodwinds", "clarinet", "Clarinet", "Clarinet", held!(20.0);
    "Woodwinds", "oboe", "Oboe", "Oboe", held!(22.0);
    "Woodwinds", "bassoon", "Bassoon", "Bassoon", held!(18.0);
    "Woodwinds", "alto_sax", "Alto Sax", "AltoSax", held!(20.0);
    "Woodwinds", "tenor_sax", "Tenor Sax", "TenorSax", held!(20.0);
    "Woodwinds", "harmonica", "Harmonica", "Harmonic", held!(16.0);
    "Woodwinds", "recorder", "Recorder", "Recorder", held!(20.0);
    "Mallets & Bells", "marimba", "Marimba", "Marimba", plain!(16.0);
    "Mallets & Bells", "vibraphone", "Vibraphone", "Vibes", controls!(
        16.0, 0.0,
        lin("tremolo", "Motor", 0.0, 100.0, 0.0, Unit::Percent),
        log("trem_rate", "Motor Speed", 0.5, 12.0, 4.6, Unit::Hz)
    );
    "Mallets & Bells", "xylophone", "Xylophone", "Xylo", plain!(16.0);
    "Mallets & Bells", "glockenspiel", "Glockenspiel", "Glock", plain!(20.0);
    "Mallets & Bells", "tubular_bells", "Tubular Bells", "Bells", plain!(20.0);
    "Mallets & Bells", "kalimba", "Kalimba", "Kalimba", plain!(16.0);
    "Plucked", "dulcimer", "Dulcimer", "Dulcimer", plain!(16.0);
    "Drums", "drum_kit", "Acoustic Drum Kit", "DrumKit", plain!(0.0);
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

const VOICES: usize = 64;
const SILENT: f32 = 1.0e-4;
/// Hi-hat notes that cut off a ringing open hat (General MIDI 42 closed, 44 pedal; 46 open).
const OPEN_HAT: u8 = 46;
/// The key of voices that aren't held by one (a piano's release sounds).
const NO_KEY: u8 = 255;
/// Voices are rendered this many frames at a time, between events.
const CHUNK: usize = 64;
/// How fast a piano's strings lose their ring while a key is down, dB a second.
const RING_FADE: f32 = 8.0;

const TAPS: usize = 8;
const PHASES: usize = 512;

/// The interpolation filter: a Blackman-windowed sinc at each of [`PHASES`] positions between two
/// samples (and one past the end, for interpolating between rows).
fn sinc() -> &'static [[f32; TAPS]] {
    static TABLE: OnceLock<Vec<[f32; TAPS]>> = OnceLock::new();
    TABLE.get_or_init(|| {
        (0..=PHASES)
            .map(|p| {
                let frac = p as f64 / PHASES as f64;
                let mut row = [0.0f64; TAPS];
                for (k, v) in row.iter_mut().enumerate() {
                    let x = k as f64 - (TAPS / 2 - 1) as f64 - frac;
                    let w = 0.42 + 0.5 * (std::f64::consts::PI * x / 4.0).cos() + 0.08 * (2.0 * std::f64::consts::PI * x / 4.0).cos();
                    let s = if x.abs() < 1e-9 { 1.0 } else { (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x) };
                    *v = if x.abs() >= 4.0 { 0.0 } else { s * w };
                }
                let sum: f64 = row.iter().sum();
                row.map(|v| (v / sum / 32767.0) as f32)
            })
            .collect()
    })
}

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
    vel: u8,
    zone: usize,
    pos: f64,
    step: f64,
    gain: f32,
    env: f32,
    stage: Stage,
    att_inc: f32,
    rel: f32,
    /// One-pole low-pass: how much of each new sample gets through, and its memory.
    soft: f32,
    lp: [f32; 2],
    /// Released by a note-off while the sustain pedal was down.
    pedal: bool,
    /// When it started: in notes, and in frames.
    age: u64,
    born: u64,
}

impl Voice {
    const OFF: Voice = Voice {
        active: false,
        key: 0,
        vel: 0,
        zone: 0,
        pos: 0.0,
        step: 1.0,
        gain: 0.0,
        env: 0.0,
        stage: Stage::Release,
        att_inc: 1.0,
        rel: 0.0,
        soft: 1.0,
        lp: [0.0; 2],
        pedal: false,
        age: 0,
        born: 0,
    };
}

/// Where the extra controls are in an instrument's table, if it has them.
struct Extras {
    vibrato: Option<usize>,
    tremolo: Option<usize>,
    trem_rate: Option<usize>,
    drive: Option<usize>,
    key_noise: Option<usize>,
}

/// A recorded instrument.
pub struct Sampled {
    info: &'static PluginInfo,
    p: Params,
    extra: Extras,
    sr: f32,
    ch: usize,
    offline: bool,
    inst: Option<Arc<Instrument>>,
    _lease: Option<library::Lease>,
    table: &'static [[f32; TAPS]],
    events: EventQueue,
    level: Smoother,
    wet: Smoother,
    width: Smoother,
    bend: Smoother,
    space: Space,
    voices: [Voice; VOICES],
    clock: u64,
    now: u64,
    sustain: bool,
    round_robin: [u8; 128],
    rng: Rng,
    // Tone and lofi.
    lp: [f32; 2],
    lp_coef: f32,
    wow_phase: [f32; 2],
    hiss: f32,
    vib_phase: f32,
    trem_phase: f32,
}

/// The room every instrument stands in: a live studio room that opens up as Room rises.
fn room_shape(room: f32) -> Shape {
    Shape { size: 0.34, decay: 0.75 + 1.1 * room, damp_hz: 6500.0, pre_ms: 6.0, early: 0.55, drift: 0.25, low_cut: 130.0 }
}

impl Sampled {
    pub fn new(info: &'static PluginInfo) -> Self {
        let lease = folder(info.id).and_then(library::request);
        let find = |id: &str| info.params.iter().position(|p| p.id == id);
        let mut s = Self {
            info,
            p: Params::new(info.params),
            extra: Extras {
                vibrato: find("vibrato"),
                tremolo: find("tremolo"),
                trem_rate: find("trem_rate"),
                drive: find("drive"),
                key_noise: find("key_noise"),
            },
            sr: 48_000.0,
            ch: 2,
            offline: false,
            inst: None,
            _lease: lease,
            table: sinc(),
            events: EventQueue::new(),
            level: Smoother::new(1.0),
            wet: Smoother::new(0.0),
            width: Smoother::new(1.0),
            bend: Smoother::new(1.0),
            space: Space::new(room_shape(0.0)),
            voices: [Voice::OFF; VOICES],
            clock: 0,
            now: 0,
            sustain: false,
            round_robin: [0; 128],
            rng: Rng::new(0x2545_F491),
            lp: [0.0; 2],
            lp_coef: 1.0,
            wow_phase: [0.0, 0.37],
            hiss: 0.0,
            vib_phase: 0.0,
            trem_phase: 0.0,
        };
        s.update();
        s.wet.snap();
        s.width.snap();
        s
    }

    /// An extra control's value as 0 to 1 (0 when the instrument hasn't got it).
    fn extra(&self, idx: Option<usize>) -> f32 {
        idx.map_or(0.0, |i| self.p.v(i) / 100.0)
    }

    fn update(&mut self) {
        self.level.set(db_to_gain(self.p.v(LEVEL)));
        let room = self.p.v(ROOM) / 100.0;
        self.wet.set(1.5 * room.powf(1.3));
        self.space.set(room_shape(room));
        self.width.set(self.p.v(WIDTH) / 100.0);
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
            self.inst = if self.offline { library::wait(f, Duration::from_secs(60)) } else { library::ready(f) };
        }
        self.inst.clone()
    }

    fn drums(&self) -> bool {
        self.info.id == "lyfe_inst_drum_kit"
    }

    /// The recording for `key` at `vel`, taking turns between equal choices.
    fn pick(&mut self, inst: &Instrument, key: u8, vel: u8) -> Option<usize> {
        let fits = |z: &Zone| z.plays == Plays::Note && z.lo <= key && key <= z.hi && z.vlo <= vel && vel <= z.vhi;
        let count = inst.zones.iter().filter(|z| fits(z)).count();
        if count > 0 {
            let turn = usize::from(self.round_robin[usize::from(key & 127)]) % count;
            self.round_robin[usize::from(key & 127)] = self.round_robin[usize::from(key & 127)].wrapping_add(1);
            return inst.zones.iter().enumerate().filter(|(_, z)| fits(z)).nth(turn).map(|(i, _)| i);
        }
        // A gap in the map: the closest recording by key, then by velocity.
        inst.zones
            .iter()
            .enumerate()
            .filter(|(_, z)| z.plays == Plays::Note)
            .min_by_key(|(_, z)| {
                let dk = if key < z.lo { z.lo - key } else { key.saturating_sub(z.hi) };
                let dv = if vel < z.vlo { z.vlo - vel } else { vel.saturating_sub(z.vhi) };
                u32::from(dk) * 256 + u32::from(dv)
            })
            .map(|(i, _)| i)
    }

    /// The per-sample factor that fades 60 dB in `ms`.
    fn fade(&self, ms: f32) -> f32 {
        (0.001f32.ln() / ms_to_samples(ms, self.sr).max(1.0)).exp()
    }

    fn release_ms(&self, inst: &Instrument, key: u8) -> f32 {
        // A bass string is heavy: its damper takes longer to still it than one at the top.
        let by_key = if inst.undamped_from.is_some() { 1.7 - (f32::from(key.min(108)) - 21.0).max(0.0) / 87.0 } else { 1.0 };
        inst.release_ms * by_key * self.p.v(RELEASE) / 100.0
    }

    fn let_go(&mut self, i: usize, ms: f32) {
        let rel = self.fade(ms);
        let v = &mut self.voices[i];
        v.stage = Stage::Release;
        v.rel = rel;
        v.pedal = false;
    }

    /// The key of voice `i` came up (or the pedal that held it did).
    fn release_voice(&mut self, inst: &Instrument, i: usize) {
        let v = self.voices[i];
        self.let_go(i, self.release_ms(inst, v.key));
        // What a piano does as the damper lands.
        let held = (self.now.saturating_sub(v.born)) as f32 / self.sr;
        let noise = self.extra(self.extra.key_noise);
        for (zi, z) in inst.zones.iter().enumerate() {
            if z.plays == Plays::Note || v.key < z.lo || v.key > z.hi {
                continue;
            }
            let gain = match z.plays {
                Plays::Key => 4.0 * noise * noise * (0.4 + 0.6 * f32::from(v.vel) / 127.0),
                _ => v.gain * db_to_gain(-RING_FADE * held),
            };
            if gain > 1.0e-3 {
                self.start(inst, zi, NO_KEY, v.key, 127, gain);
            }
        }
    }

    /// Plays recording `zi` pitched for `pitch`; `key` is what holds it.
    fn start(&mut self, inst: &Instrument, zi: usize, key: u8, pitch: u8, vel: u8, gain: f32) {
        let Some(z) = inst.zones.get(zi) else { return };
        let note = z.plays == Plays::Note;
        // A hair of difference between two strikes, as two strikes have.
        let (dg, dc) =
            if note { (self.rng.bipolar() * 0.35, f64::from(self.rng.bipolar()) * if self.drums() { 6.0 } else { 1.0 }) } else { (0.0, 0.0) };
        let semis = f64::from(pitch) + f64::from(self.p.v(TRANSPOSE)) - f64::from(z.root) + (f64::from(z.tune) + dc) / 100.0;
        let step = 2f64.powf(semis / 12.0) * f64::from(z.rate) / f64::from(self.sr);
        // Where the velocity sits inside its layer: softer than it was recorded is darker.
        let sens = (self.p.v(VELOCITY) / 60.0).min(1.0);
        let under = f32::from(z.vhi.saturating_sub(vel)) / 127.0 * sens;
        let hz = (21_000.0 * 2f32.powf(-6.0 * under)).max(5.0 * 440.0 * 2f32.powf((f32::from(pitch) - 69.0) / 12.0));
        let soft = if !note || under < 0.02 || hz > 0.42 * self.sr { 1.0 } else { 1.0 - (-TAU * hz / self.sr).exp() };
        let att = ms_to_samples(if note { self.p.v(ATTACK) } else { 0.5 }, self.sr).max(1.0);
        // A one-shot sound rings as long as it was recorded, or shorter as Release comes down.
        let pct = self.p.v(RELEASE) / 100.0;
        let rel = if inst.one_shot && pct < 0.995 { self.fade(6000.0 * pct * pct / (1.0 - pct)) } else { 1.0 };
        // Steal the quietest releasing voice, else the oldest.
        let slot = (0..VOICES)
            .find(|&i| !self.voices[i].active)
            .or_else(|| {
                let loud = |i: usize| self.voices[i].env * self.voices[i].gain;
                (0..VOICES).filter(|&i| self.voices[i].stage == Stage::Release).min_by(|&a, &b| loud(a).total_cmp(&loud(b)))
            })
            .unwrap_or_else(|| (0..VOICES).min_by_key(|&i| self.voices[i].age).unwrap_or(0));
        self.clock += 1;
        self.voices[slot] = Voice {
            active: true,
            key,
            vel,
            zone: zi,
            pos: 0.0,
            step,
            gain: gain * z.gain * db_to_gain(dg),
            env: 0.0,
            stage: Stage::Attack,
            att_inc: 1.0 / att,
            rel,
            soft,
            lp: [0.0; 2],
            pedal: false,
            age: self.clock,
            born: self.now,
        };
    }

    fn note_on_now(&mut self, key: u8, vel: u8) {
        if vel == 0 {
            self.note_off_now(key);
            return;
        }
        let Some(inst) = self.instrument() else { return };
        let drums = self.drums();
        for i in 0..VOICES {
            let v = self.voices[i];
            if !v.active || v.stage == Stage::Release {
                continue;
            }
            if drums && (key == 42 || key == 44) && v.key == OPEN_HAT {
                self.let_go(i, 70.0);
            } else if v.key == key {
                // Striking what still rings: the new strike takes over from the old one. A cymbal
                // keeps most of its ring, a string only a moment of it.
                self.let_go(
                    i,
                    if drums {
                        700.0
                    } else if inst.one_shot || inst.undamped_from.is_some() {
                        160.0
                    } else {
                        70.0
                    },
                );
            }
        }
        let Some(zi) = self.pick(&inst, key, vel) else { return };
        // From the hardest strike down: about -4 dB at 100, -11 at 64 and -19 at 32.
        let v01 = 0.06 + 0.94 * f32::from(vel) / 127.0;
        let gain = v01.powf(1.8 * self.p.v(VELOCITY) / 60.0);
        self.start(&inst, zi, key, key, vel, gain);
    }

    fn note_off_now(&mut self, key: u8) {
        let Some(inst) = self.inst.clone() else { return };
        if inst.one_shot || inst.undamped_from.is_some_and(|k| key >= k) {
            return;
        }
        for i in 0..VOICES {
            let v = self.voices[i];
            if v.active && v.key == key && v.stage != Stage::Release && !v.pedal {
                if self.sustain {
                    self.voices[i].pedal = true;
                } else {
                    self.release_voice(&inst, i);
                }
            }
        }
    }

    fn apply(&mut self, kind: EventKind) {
        match kind {
            EventKind::On(k, v) => self.note_on_now(k, v),
            EventKind::Off(k) => self.note_off_now(k),
            EventKind::Sustain(down) => self.pedal(down),
            EventKind::AllOff => {
                for i in 0..VOICES {
                    if self.voices[i].active {
                        self.let_go(i, 60.0);
                    }
                }
                self.sustain = false;
            }
            EventKind::Bend(ratio) => self.bend.set(ratio),
            EventKind::ResetControllers => {
                self.bend.set(1.0);
                self.pedal(false);
            }
        }
    }

    fn pedal(&mut self, down: bool) {
        self.sustain = down;
        let Some(inst) = self.inst.clone().filter(|_| !down) else { return };
        for i in 0..VOICES {
            if self.voices[i].active && self.voices[i].pedal {
                self.release_voice(&inst, i);
            }
        }
    }

    /// Adds every sounding voice to `out`, frame by frame at `speed`.
    fn render(&mut self, inst: &Instrument, out: &mut [[f32; CHUNK]; 2], speed: &[f32]) {
        let table = self.table;
        for v in &mut self.voices {
            if !v.active {
                continue;
            }
            let Some(z) = inst.zones.get(v.zone) else {
                v.active = false;
                continue;
            };
            let frames = z.frames();
            let left = z.channels[0].as_slice();
            let right = z.channels.get(1).map(Vec::as_slice);
            let wrap = (z.loop_end - z.loop_start) as f64;
            for (n, s) in speed.iter().enumerate() {
                if z.loop_end > 0 && v.pos >= z.loop_end as f64 {
                    v.pos -= wrap;
                }
                let i = v.pos as usize;
                if z.loop_end == 0 && i + 1 >= frames {
                    v.active = false;
                    break;
                }
                let at = (v.pos - i as f64) as f32 * PHASES as f32;
                let row = (at as usize).min(PHASES - 1);
                let (a, b, f) = (&table[row], &table[row + 1], at - row as f32);
                let read = |s: &[i16]| {
                    let mut y = 0.0f32;
                    if i + 1 >= TAPS / 2 && i + TAPS / 2 < s.len() {
                        let s = &s[i + 1 - TAPS / 2..i + 1 + TAPS / 2];
                        for k in 0..TAPS {
                            y += f32::from(s[k]) * (a[k] + (b[k] - a[k]) * f);
                        }
                    } else {
                        for k in 0..TAPS {
                            let x = (i + k + 1).checked_sub(TAPS / 2).and_then(|j| s.get(j)).map_or(0.0, |x| f32::from(*x));
                            y += x * (a[k] + (b[k] - a[k]) * f);
                        }
                    }
                    y
                };
                let mut l = read(left);
                let mut r = right.map_or(l, read);
                if v.soft < 1.0 {
                    v.lp[0] += v.soft * (l - v.lp[0]);
                    v.lp[1] += v.soft * (r - v.lp[1]);
                    (l, r) = (v.lp[0], v.lp[1]);
                }
                match v.stage {
                    Stage::Attack => {
                        v.env += v.att_inc;
                        if v.env >= 1.0 {
                            v.env = 1.0;
                            v.stage = Stage::Hold;
                        }
                    }
                    Stage::Hold | Stage::Release => {
                        v.env *= v.rel;
                        if v.env < SILENT {
                            v.active = false;
                        }
                    }
                }
                let g = v.gain * v.env;
                out[0][n] += l * g;
                out[1][n] += r * g;
                v.pos += v.step * f64::from(*s);
            }
        }
    }

    /// Renders the next `n` (at most [`CHUNK`]) frames.
    fn chunk(&mut self, inst: Option<&Instrument>, n: usize) -> [[f32; CHUNK]; 2] {
        let mut out = [[0.0f32; CHUNK]; 2];
        let lofi = self.p.v(LOFI) / 100.0;
        let vibrato = self.extra(self.extra.vibrato);
        let sounding = self.voices.iter().any(|v| v.active);
        if let Some(inst) = inst.filter(|_| sounding) {
            let mut speed = [1.0f32; CHUNK];
            let wow = [TAU * 0.55 / self.sr, TAU * 4.7 / self.sr];
            for s in speed.iter_mut().take(n) {
                *s = self.bend.next();
                if lofi > 0.0 {
                    self.wow_phase[0] = (self.wow_phase[0] + wow[0]) % TAU;
                    self.wow_phase[1] = (self.wow_phase[1] + wow[1]) % TAU;
                    *s *= 1.0 + lofi * (0.0035 * self.wow_phase[0].sin() + 0.0012 * self.wow_phase[1].sin());
                }
                if vibrato > 0.0 {
                    self.vib_phase = (self.vib_phase + TAU * 5.4 / self.sr) % TAU;
                    // Up to 45 cents each way.
                    *s *= 1.0 + vibrato * 0.026 * self.vib_phase.sin();
                }
            }
            self.render(inst, &mut out, &speed[..n]);
        }
        let drive = self.extra(self.extra.drive);
        let trem = self.extra(self.extra.tremolo);
        let trem_inc = TAU * self.extra.trem_rate.map_or(0.0, |i| self.p.v(i)) / self.sr;
        let hiss_to = if sounding { lofi } else { 0.0 };
        let [left, right] = &mut out;
        for (l, r) in left.iter_mut().zip(right.iter_mut()).take(n) {
            let mut y = [*l, *r];
            if drive > 0.0 {
                // Louder notes growl more, as an amp does; the level stays about the same.
                let k = 1.0 + 9.0 * drive * drive + 1.5 * drive;
                y = y.map(|s| (s * k).tanh() / k.powf(0.72));
            }
            if trem > 0.0 {
                self.trem_phase = (self.trem_phase + trem_inc) % TAU;
                let s = self.trem_phase.sin();
                y[0] *= 1.0 - trem * 0.8 * (0.5 + 0.5 * s);
                y[1] *= 1.0 - trem * 0.8 * (0.5 - 0.5 * s);
            }
            if self.lp_coef < 1.0 {
                for (c, s) in y.iter_mut().enumerate() {
                    self.lp[c] = flush(self.lp[c] + self.lp_coef * (*s - self.lp[c]));
                    *s = self.lp[c];
                }
            }
            if lofi > 0.0 {
                // The hiss comes and goes with the playing: a silent channel is silent.
                self.hiss = flush(self.hiss + (hiss_to - self.hiss) * 2.0e-5 * if hiss_to > self.hiss { 20.0 } else { 1.0 });
                let k = 1.0 + 1.5 * lofi;
                for s in &mut y {
                    *s = ((*s + self.rng.bipolar() * 0.0022 * self.hiss) * k).tanh() / k.powf(0.8);
                }
            }
            let width = self.width.next();
            if width != 1.0 {
                let (m, s) = (0.5 * (y[0] + y[1]), 0.5 * (y[0] - y[1]) * width);
                y = [m + s, m - s];
            }
            let wet = self.wet.next();
            if wet > 1.0e-4 {
                let w = self.space.frame(y);
                y = [y[0] + wet * w[0], y[1] + wet * w[1]];
            }
            let g = self.level.next();
            (*l, *r) = (y[0] * g, y[1] * g);
        }
        self.now += n as u64;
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
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        self.level.set_time(20.0, self.sr);
        self.wet.set_time(30.0, self.sr);
        self.width.set_time(30.0, self.sr);
        self.bend.set_time(4.0, self.sr);
        self.space.prepare(self.sr);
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
        self.hiss = 0.0;
        // The same song plays the same way every time.
        self.round_robin = [0; 128];
        self.rng = Rng::new(0x2545_F491);
        self.events.clear();
        self.space.reset();
        self.bend.set(1.0);
        for s in [&mut self.level, &mut self.wet, &mut self.width, &mut self.bend] {
            s.snap();
        }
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
        let mut next = 0;
        let mut n = 0;
        while n < frames {
            while next < count && (evs[next].offset <= n || n + 1 >= frames) {
                self.apply(evs[next].kind);
                next += 1;
            }
            let until = if next < count { evs[next].offset.min(frames - 1).max(n + 1) } else { frames };
            let len = (until - n).min(CHUNK);
            let [l, r] = self.chunk(inst.as_deref(), len);
            if ch >= 2 {
                io[0][n..n + len].copy_from_slice(&l[..len]);
                io[1][n..n + len].copy_from_slice(&r[..len]);
                for b in io.iter_mut().take(ch).skip(2) {
                    b[n..n + len].fill(0.0);
                }
            } else if ch == 1 {
                for (o, (l, r)) in io[0][n..n + len].iter_mut().zip(l.iter().zip(&r)) {
                    *o = 0.5 * (l + r);
                }
            }
            n += len;
        }
        for e in evs.iter().take(count).skip(next) {
            self.apply(e.kind);
        }
    }

    fn tail_samples(&self) -> usize {
        let ms = self.inst.as_ref().map_or(2000.0, |i| i.release_ms * self.p.v(RELEASE) / 100.0 * 2.0 + 8000.0);
        ms_to_samples(ms + 1000.0 * self.space.tail(), self.sr) as usize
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
            (0xB0, 121) => EventKind::ResetControllers,
            (0xE0, _) => {
                let v = (i32::from(d2 & 127) << 7 | i32::from(d1 & 127)) - 8192;
                // Two semitones each way.
                EventKind::Bend(2f32.powf(v as f32 / 8192.0 * 2.0 / 12.0))
            }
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
