//! Lyfe Keys: four modelled acoustic instruments in one 16-voice plugin, picked by `model`.
//!
//! * Grand Piano: two slightly detuned strings per note, each a stack of stretched (inharmonic)
//!   partials that decay faster the higher they are, a felt-hammer thump at the start and dampers
//!   that stop the note on release (or when the sustain pedal lifts).
//! * Lofi Piano: the same piano with fewer, darker partials, a soft attack, a slow tape wobble,
//!   gentle saturation and a little hiss.
//! * Violin: a band-limited bowed saw with delayed vibrato, bow noise and body resonances; it
//!   sustains while held.
//! * Nylon Guitar: Karplus-Strong plucked strings with a soft (thumb) excitation and a body
//!   resonance.
//!
//! Nothing here is sampled, so the plugin ships no audio files.

use super::synth::{Event, EventKind, EventQueue, MAX_EVENTS};
use crate::biquad::{Biquad, FilterType};
use crate::osc::{Osc, Waveform};
use crate::params::{Params, choice, lin, log, param_plumbing};
use crate::util::{Smoother, frames_in, ms_to_samples, note_hz, sane_channels, sane_sr};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Unit, db_to_gain};
use std::f32::consts::{PI, TAU};

const LEVEL: usize = 0;
const MODEL: usize = 1;
const TONE: usize = 2;
const RELEASE: usize = 3;
const VELOCITY: usize = 4;

/// The models, in `model` order.
pub const MODELS: &[&str] = &["Grand Piano", "Lofi Piano", "Violin", "Nylon Guitar"];
pub const GRAND: u8 = 0;
pub const LOFI: u8 = 1;
pub const VIOLIN: u8 = 2;
pub const NYLON: u8 = 3;

static KEYS_PARAMS: [ParamInfo; 5] = [
    lin("level", "Level", -48.0, 6.0, -3.0, Unit::Db),
    choice("model", "Instrument", MODELS, 0),
    lin("tone", "Tone", 0.0, 100.0, 50.0, Unit::Percent),
    log("release", "Release", 20.0, 4000.0, 220.0, Unit::Ms),
    lin("velocity", "Velocity Sens", 0.0, 100.0, 70.0, Unit::Percent),
];

pub static KEYS_INFO: PluginInfo = PluginInfo {
    id: "lyfe_keys",
    name: "Lyfe Keys",
    short_name: "Keys",
    category: Category::Instrument,
    params: &KEYS_PARAMS,
    is_instrument: true,
    audiosuite: false,
};

const VOICES: usize = 16;
/// Partials per piano string.
const PARTIALS: usize = 12;
/// Longest Karplus-Strong delay (enough for ~20 Hz at 96 kHz).
const KS_LEN: usize = 8192;
const SILENT: f32 = 1.0e-5;
/// Tape-wobble delay line for the lofi piano.
const WOW_LEN: usize = 4096;

/// Coefficient that decays by 60 dB over `ms`.
fn decay60(ms: f32, sr: f32) -> f32 {
    (0.001f32.ln() / ms_to_samples(ms, sr).max(1.0)).exp()
}

/// A tiny xorshift for excitation noise (no allocation, deterministic).
#[derive(Clone, Copy)]
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// One partial as a rotating phasor (cheaper than a sine per sample).
#[derive(Clone, Copy, Default)]
struct Partial {
    re: f32,
    im: f32,
    c: f32,
    s: f32,
    amp: f32,
    coef: f32,
}

impl Partial {
    fn start(&mut self, hz: f32, sr: f32, amp: f32, decay_ms: f32) {
        let w = TAU * hz / sr;
        self.re = 1.0;
        self.im = 0.0;
        self.c = w.cos();
        self.s = w.sin();
        self.amp = amp;
        self.coef = decay60(decay_ms, sr);
    }

    #[inline]
    fn next(&mut self) -> f32 {
        let re = self.re * self.c - self.im * self.s;
        let im = self.re * self.s + self.im * self.c;
        self.re = re;
        self.im = im;
        self.amp *= self.coef;
        im * self.amp
    }

    fn renormalize(&mut self) {
        let m = (self.re * self.re + self.im * self.im).sqrt();
        if m > 0.0 {
            self.re /= m;
            self.im /= m;
        }
    }
}

struct Voice {
    key: u8,
    model: u8,
    /// Sounding at all.
    active: bool,
    /// Key down.
    gate: bool,
    /// Key up but held by the sustain pedal.
    pedal: bool,
    age: u64,
    vel: f32,
    hz: f32,
    /// Overall envelope (attack for bowed notes, the damper on release).
    env: f32,
    env_target: f32,
    env_coef: f32,
    /// Samples since the note began.
    t: u32,
    // Piano.
    strings: [[Partial; PARTIALS]; 2],
    thump: f32,
    thump_coef: f32,
    thump_lp: f32,
    // Guitar.
    ks: Vec<f32>,
    ks_w: usize,
    ks_delay: f32,
    ks_lp: f32,
    ks_damp: f32,
    ks_fb: f32,
    // Violin.
    osc: Osc,
    vib: f32,
    bow_lp: f32,
    // Shared tone filter and body.
    lp: f32,
    lp_coef: f32,
    body: [Biquad; 3],
    noise: Noise,
}

impl Voice {
    fn new(seed: u32) -> Self {
        Self {
            key: 0,
            model: 0,
            active: false,
            gate: false,
            pedal: false,
            age: 0,
            vel: 0.0,
            hz: 0.0,
            env: 0.0,
            env_target: 0.0,
            env_coef: 0.0,
            t: 0,
            strings: [[Partial::default(); PARTIALS]; 2],
            thump: 0.0,
            thump_coef: 0.0,
            thump_lp: 0.0,
            ks: vec![0.0; KS_LEN],
            ks_w: 0,
            ks_delay: 1.0,
            ks_lp: 0.0,
            ks_damp: 0.5,
            ks_fb: 0.0,
            osc: Osc::new(seed),
            vib: 0.0,
            bow_lp: 0.0,
            lp: 0.0,
            lp_coef: 1.0,
            body: [Biquad::design(FilterType::Peak, 300.0, 1.0, 0.0, 48_000.0); 3],
            noise: Noise(seed | 1),
        }
    }

    /// Strike/pluck/bow `key`; `bright` 0..1 comes from the Tone knob and the velocity.
    fn start(&mut self, model: u8, key: u8, vel: f32, bright: f32, sr: f32) {
        self.key = key;
        self.model = model;
        self.active = true;
        self.gate = true;
        self.pedal = false;
        self.vel = vel;
        self.hz = note_hz(f32::from(key));
        self.t = 0;
        self.lp = 0.0;
        for b in &mut self.body {
            b.reset();
        }
        match model {
            VIOLIN => self.start_violin(bright, sr),
            NYLON => self.start_guitar(bright, sr),
            _ => self.start_piano(model == LOFI, bright, sr),
        }
    }

    fn start_piano(&mut self, lofi: bool, bright: f32, sr: f32) {
        let k = f32::from(self.key);
        // Low strings ring for many seconds, the top octave for about one.
        let base_ms = (16_000.0 * 2f32.powf(-(k - 21.0) / 22.0)).clamp(900.0, 16_000.0) * if lofi { 0.7 } else { 1.0 };
        // Stretched partials: stiffer (shorter) strings are more inharmonic.
        let b = 0.000_08 * 2f32.powf((k - 21.0) / 24.0);
        let tilt = if lofi { 2.1 - 0.6 * bright } else { 1.75 - 1.0 * bright };
        let count = if lofi { 6 } else { PARTIALS };
        let nyquist = sr * 0.45;
        for (si, detune) in [0.999_6f32, 1.000_5].into_iter().enumerate() {
            for (n, p) in self.strings[si].iter_mut().enumerate() {
                let n1 = (n + 1) as f32;
                let f = self.hz * detune * n1 * (1.0 + b * n1 * n1).sqrt();
                // The hammer strikes about 1/8 along the string, which weakens every 8th partial.
                let strike = (PI * n1 / 8.0).sin().abs().max(0.15);
                let amp = if n < count && f < nyquist { strike / n1.powf(tilt) } else { 0.0 };
                p.start(f, sr, amp * 0.5, base_ms / (1.0 + 0.45 * (n1 - 1.0)));
            }
        }
        self.thump = if lofi { 0.05 } else { 0.18 } * (0.4 + bright);
        self.thump_coef = decay60(18.0, sr);
        self.thump_lp = 0.0;
        // A one-millisecond ramp avoids a click while keeping the strike sharp.
        self.env = 0.0;
        self.env_target = 1.0;
        self.env_coef = 1.0 - decay60(if lofi { 14.0 } else { 3.0 }, sr);
        let cutoff = if lofi { 900.0 + 2600.0 * bright } else { 2500.0 + 14_000.0 * bright };
        self.lp_coef = 1.0 - (-TAU * cutoff / sr).exp();
    }

    fn start_guitar(&mut self, bright: f32, sr: f32) {
        // Nylon strings are dark: a strong loss filter and a soft thumb pluck.
        self.ks_damp = 0.62 - 0.3 * bright;
        let filter_delay = self.ks_damp / (1.0 - self.ks_damp);
        self.ks_delay = (sr / self.hz - filter_delay).clamp(2.0, (KS_LEN - 2) as f32);
        let decay_s = (6.0 * 2f32.powf(-(f32::from(self.key) - 40.0) / 24.0)).clamp(0.8, 7.0);
        self.ks_fb = 0.001f32.powf(1.0 / (decay_s * self.hz));
        self.ks_lp = 0.0;
        self.ks.fill(0.0);
        let n = self.ks_delay.ceil() as usize;
        // Soft excitation: low-passed noise, with a comb for the pluck position.
        let soft = 0.75 - 0.45 * bright;
        let mut lp = 0.0;
        for i in 0..n {
            lp = lp * soft + self.noise.next() * (1.0 - soft);
            self.ks[i] = lp;
        }
        let pos = ((n as f32) * 0.18) as usize;
        for i in (pos..n).rev() {
            self.ks[i] -= self.ks[i - pos] * 0.9;
        }
        let peak = self.ks[..n].iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-6);
        for v in &mut self.ks[..n] {
            *v *= 0.6 / peak;
        }
        self.ks_w = n % KS_LEN;
        self.env = 1.0;
        self.env_target = 1.0;
        self.env_coef = 1.0;
        self.body[0].set(FilterType::Peak, 105.0, 2.0, 5.0, sr);
        self.body[1].set(FilterType::Peak, 220.0, 2.5, 3.0, sr);
        self.body[2].set(FilterType::HighShelf, 3000.0, 0.7, -6.0 + 6.0 * bright, sr);
        self.lp_coef = 1.0;
    }

    fn start_violin(&mut self, bright: f32, sr: f32) {
        self.osc.reset();
        self.vib = 0.0;
        self.bow_lp = 0.0;
        self.env = 0.0;
        self.env_target = 1.0;
        // The bow takes a moment to grip.
        self.env_coef = 1.0 - decay60(260.0, sr);
        self.body[0].set(FilterType::HighPass, 180.0, 0.7, 0.0, sr);
        self.body[1].set(FilterType::Peak, 290.0, 2.0, 6.0, sr);
        self.body[2].set(FilterType::Peak, 2900.0, 1.1, 4.0 + 4.0 * bright, sr);
        let cutoff = 3500.0 + 7000.0 * bright;
        self.lp_coef = 1.0 - (-TAU * cutoff / sr).exp();
    }

    /// The key went up (and the pedal is not holding it).
    fn release(&mut self, release_ms: f32, sr: f32) {
        self.gate = false;
        self.pedal = false;
        let ms = match self.model {
            VIOLIN => release_ms.max(120.0),
            NYLON => release_ms.max(80.0) * 1.5,
            _ => release_ms,
        };
        self.env_target = 0.0;
        self.env_coef = 1.0 - decay60(ms, sr);
    }

    #[inline]
    fn render(&mut self, sr: f32) -> f32 {
        self.t = self.t.wrapping_add(1);
        self.env += (self.env_target - self.env) * self.env_coef;
        let raw = match self.model {
            VIOLIN => self.render_violin(sr),
            NYLON => self.render_guitar(),
            _ => self.render_piano(),
        };
        let y = raw * self.env * self.vel;
        if self.env_target == 0.0 && self.env < SILENT {
            self.active = false;
        }
        y
    }

    fn render_piano(&mut self) -> f32 {
        let mut y = 0.0;
        let mut loud = 0.0f32;
        for string in &mut self.strings {
            for p in string.iter_mut() {
                if p.amp > 0.0 {
                    y += p.next();
                    loud = loud.max(p.amp);
                }
            }
        }
        if self.t.is_multiple_of(512) {
            for string in &mut self.strings {
                for p in string.iter_mut() {
                    p.renormalize();
                }
            }
        }
        if self.thump > SILENT {
            let n = self.noise.next();
            self.thump_lp += (n - self.thump_lp) * 0.08;
            y += self.thump_lp * self.thump * 3.0;
            self.thump *= self.thump_coef;
        } else if loud < SILENT {
            self.active = false;
        }
        self.lp += (y - self.lp) * self.lp_coef;
        self.lp
    }

    fn render_guitar(&mut self) -> f32 {
        let read = self.ks_w as f32 - self.ks_delay;
        let read = if read < 0.0 { read + KS_LEN as f32 } else { read };
        let i0 = read.floor() as usize % KS_LEN;
        let i1 = (i0 + 1) % KS_LEN;
        let frac = read - read.floor();
        let x = self.ks[i0] * (1.0 - frac) + self.ks[i1] * frac;
        self.ks_lp = x * (1.0 - self.ks_damp) + self.ks_lp * self.ks_damp;
        self.ks[self.ks_w] = self.ks_lp * self.ks_fb;
        self.ks_w = (self.ks_w + 1) % KS_LEN;
        let mut y = x;
        for b in &mut self.body {
            y = b.process_sample(y);
        }
        if self.t > 4800 && self.t.is_multiple_of(1024) && self.ks.iter().take(self.ks_delay as usize + 2).all(|v| v.abs() < SILENT) {
            self.active = false;
        }
        y
    }

    fn render_violin(&mut self, sr: f32) -> f32 {
        // Vibrato fades in after a quarter second, as a player's does.
        let secs = self.t as f32 / sr;
        let depth = ((secs - 0.25) / 0.4).clamp(0.0, 1.0) * 0.006;
        self.vib += 5.6 / sr;
        self.vib -= self.vib.floor();
        let f = self.hz * (1.0 + depth * (self.vib * TAU).sin());
        let saw = self.osc.next(Waveform::Saw, f / sr);
        let bow = self.noise.next();
        self.bow_lp += (bow - self.bow_lp) * 0.2;
        let mut y = saw * 0.45 + self.bow_lp * 0.06;
        self.lp += (y - self.lp) * self.lp_coef;
        y = self.lp;
        for b in &mut self.body {
            y = b.process_sample(y);
        }
        y * 0.7
    }
}

pub struct LyfeKeys {
    p: Params,
    sr: f32,
    ch: usize,
    events: EventQueue,
    level: Smoother,
    voices: Vec<Voice>,
    clock: u64,
    sustain: bool,
    // Lofi wobble and hiss.
    wow: Vec<f32>,
    wow_w: usize,
    wow_phase: f32,
    hiss: Noise,
}

impl Default for LyfeKeys {
    fn default() -> Self {
        Self::new()
    }
}

impl LyfeKeys {
    pub fn new() -> Self {
        let mut k = Self {
            p: Params::new(&KEYS_PARAMS),
            sr: 48_000.0,
            ch: 0,
            events: EventQueue::new(),
            level: Smoother::new(0.5),
            voices: (0..VOICES).map(|i| Voice::new(0x9E37_79B9 ^ (i as u32 * 7919))).collect(),
            clock: 0,
            sustain: false,
            wow: vec![0.0; WOW_LEN],
            wow_w: 0,
            wow_phase: 0.0,
            hiss: Noise(0x1234_5678),
        };
        k.update();
        k
    }

    fn update(&mut self) {
        self.level.set(db_to_gain(self.p.v(LEVEL)));
    }

    fn model(&self) -> u8 {
        self.p.choice(MODEL).min(MODELS.len() - 1) as u8
    }

    fn note_on_now(&mut self, key: u8, velocity: u8) {
        if velocity == 0 {
            self.note_off_now(key);
            return;
        }
        let sens = self.p.v(VELOCITY) / 100.0;
        let v = f32::from(velocity.min(127)) / 127.0;
        let model = self.model();
        let vel = if model == LOFI { 0.55 + 0.35 * v * sens } else { 1.0 - sens + sens * v };
        let bright = (self.p.v(TONE) / 100.0 * 0.7 + v * 0.3).clamp(0.0, 1.0);
        self.clock += 1;
        // Restrike the same key's voice, else a free one, else the oldest.
        let i = self
            .voices
            .iter()
            .position(|x| x.active && x.key == key)
            .or_else(|| self.voices.iter().position(|x| !x.active))
            .unwrap_or_else(|| self.voices.iter().enumerate().min_by_key(|(_, x)| x.age).map_or(0, |(i, _)| i));
        let sr = self.sr;
        let clock = self.clock;
        if let Some(voice) = self.voices.get_mut(i) {
            voice.start(model, key, vel, bright, sr);
            voice.age = clock;
        }
    }

    fn note_off_now(&mut self, key: u8) {
        let rel = self.p.v(RELEASE);
        let sr = self.sr;
        for v in self.voices.iter_mut().filter(|v| v.active && v.gate && v.key == key) {
            if self.sustain {
                v.gate = false;
                v.pedal = true;
            } else {
                v.release(rel, sr);
            }
        }
    }

    fn apply(&mut self, kind: EventKind) {
        let rel = self.p.v(RELEASE);
        let sr = self.sr;
        match kind {
            EventKind::On(n, v) => self.note_on_now(n, v),
            EventKind::Off(n) => self.note_off_now(n),
            EventKind::AllOff => {
                self.sustain = false;
                for v in self.voices.iter_mut().filter(|v| v.active) {
                    v.release(20.0, sr);
                }
            }
            EventKind::Sustain(on) => {
                self.sustain = on;
                if !on {
                    for v in self.voices.iter_mut().filter(|v| v.active && v.pedal) {
                        v.release(rel, sr);
                    }
                }
            }
            EventKind::Bend(_) | EventKind::ResetControllers => {}
        }
    }

    #[inline]
    fn render(&mut self) -> f32 {
        let sr = self.sr;
        let mut y = 0.0;
        let mut any = false;
        for v in self.voices.iter_mut().filter(|v| v.active) {
            y += v.render(sr);
            any = true;
        }
        y *= 0.5;
        if self.model() == LOFI {
            // Tape wobble: a slowly swaying read point in a short delay.
            self.wow[self.wow_w] = y;
            self.wow_phase += 0.55 / sr;
            self.wow_phase -= self.wow_phase.floor();
            let d = (0.006 + 0.0018 * (self.wow_phase * TAU).sin()) * sr;
            let read = self.wow_w as f32 - d;
            let read = if read < 0.0 { read + WOW_LEN as f32 } else { read };
            let i0 = read.floor() as usize % WOW_LEN;
            let i1 = (i0 + 1) % WOW_LEN;
            let frac = read - read.floor();
            y = self.wow[i0] * (1.0 - frac) + self.wow[i1] * frac;
            self.wow_w = (self.wow_w + 1) % WOW_LEN;
            if any {
                y += self.hiss.next() * 0.002;
            }
            y = (y * 1.6).tanh() / 1.6f32.tanh();
        }
        // A soft ceiling keeps big chords from clipping.
        if y.abs() > 0.8 { y.signum() * (0.8 + (y.abs() - 0.8).tanh() * 0.2) } else { y }
    }
}

impl Plugin for LyfeKeys {
    param_plumbing!(KEYS_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        self.level.set_time(20.0, self.sr);
        self.update();
        self.reset();
    }

    fn reset(&mut self) {
        for v in &mut self.voices {
            v.active = false;
            v.gate = false;
        }
        self.sustain = false;
        self.wow.fill(0.0);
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
        let mut next = 0;
        for n in 0..frames {
            while let Some(e) = evs.get(next).filter(|_| next < count) {
                if e.offset > n && n + 1 < frames {
                    break;
                }
                let kind = e.kind;
                self.apply(kind);
                next += 1;
            }
            let y = self.render() * self.level.next();
            for b in io.iter_mut().take(ch) {
                if let Some(x) = b.get_mut(n) {
                    *x = y;
                }
            }
        }
        for e in evs.iter().take(count).skip(next) {
            self.apply(e.kind);
        }
    }

    fn tail_samples(&self) -> usize {
        ms_to_samples(16_000.0, self.sr) as usize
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
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn run(k: &mut LyfeKeys, frames: usize) -> Vec<f32> {
        let mut io = vec![vec![0.0; frames]];
        k.process(&mut io, frames);
        io.remove(0)
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    fn keys(model: u8) -> LyfeKeys {
        let mut k = LyfeKeys::new();
        k.prepare(SR, 4800, 1);
        k.set_param("model", f32::from(model));
        k
    }

    /// The period between 40 and 2000 Hz by autocorrelation, as a frequency.
    fn pitch(x: &[f32]) -> f32 {
        let (lo, hi) = ((SR / 2000.0) as usize, (SR / 40.0) as usize);
        let n = x.len() - hi;
        let corr = |lag: usize| (0..n).map(|i| x[i] * x[i + lag]).sum::<f32>();
        // Every multiple of the period correlates about as well; take the first strong one.
        let all: Vec<f32> = (lo..hi).map(corr).collect();
        let top = all.iter().copied().fold(f32::MIN, f32::max);
        let mut i = all.iter().position(|&c| c >= top * 0.85).unwrap();
        while i + 1 < all.len() && all[i + 1] > all[i] {
            i += 1;
        }
        SR / (lo + i) as f32
    }

    #[test]
    fn every_model_sounds_in_range_and_stops_after_release() {
        for model in 0..MODELS.len() as u8 {
            let mut k = keys(model);
            k.note_on(0, 60, 110);
            let x = run(&mut k, 24_000);
            let p = peak(&x);
            assert!(p > 0.02 && p <= 1.0, "{}: peak {p}", MODELS[model as usize]);
            assert!(x.iter().all(|v| v.is_finite()));
            k.note_off(0, 60);
            let _ = run(&mut k, 5 * 48_000);
            assert!(peak(&run(&mut k, 480)) < 1e-3, "{} rings on", MODELS[model as usize]);
        }
    }

    #[test]
    fn every_model_plays_the_right_pitch() {
        for model in 0..MODELS.len() as u8 {
            let mut k = keys(model);
            k.note_on(0, 57, 100); // A3 = 220 Hz
            let _ = run(&mut k, 9600);
            let x = run(&mut k, 4800);
            let f = pitch(&x);
            // Within a third of a semitone (or an octave error never).
            assert!((f / 220.0).log2().abs() < 0.03, "{}: {f} Hz", MODELS[model as usize]);
        }
    }

    #[test]
    fn the_piano_keeps_ringing_with_the_pedal_down() {
        let mut k = keys(GRAND);
        k.midi(0, [0xB0, 64, 127]);
        k.note_on(0, 48, 100);
        let _ = run(&mut k, 4800);
        k.note_off(0, 48);
        let _ = run(&mut k, 24_000);
        assert!(peak(&run(&mut k, 4800)) > 0.01, "pedal let the note die");
        k.midi(0, [0xB0, 64, 0]);
        let _ = run(&mut k, 48_000);
        assert!(peak(&run(&mut k, 480)) < 1e-3);
    }

    #[test]
    fn chords_never_clip() {
        for model in 0..MODELS.len() as u8 {
            let mut k = keys(model);
            for n in [36, 48, 52, 55, 60, 64, 67, 72, 76, 79] {
                k.note_on(0, n, 127);
            }
            let x = run(&mut k, 24_000);
            assert!(peak(&x) <= 1.0, "{}: {}", MODELS[model as usize], peak(&x));
        }
    }
}
