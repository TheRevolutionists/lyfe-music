//! The channel effects: Easy EQ, Punch (a one-knob compressor), Distortion, Stereo Chorus, Tempo
//! Delay, Space Reverb and Loudness. Each has a handful of controls that do something you can hear
//! over their whole travel.
//!
//! Echoes, reverb and chorus are added to the sound rather than blended with it: turning up
//! "Amount" never turns the instrument down. Delay times follow the song's tempo.

use crate::biquad::{Biquad, FilterType};
use crate::params::{Params, choice, lin, log, toggle};
use crate::space::{Shape, Space};
use crate::util::{DelayLine, Smoother, flush, frames_in, ms_to_samples, sane_channels, sane_sr, time_coef};
use crate::{Category, Plugin, PluginInfo, Transport, Unit, db_to_gain, gain_to_db};
use std::f32::consts::{FRAC_1_SQRT_2, TAU};

use super::dynamics::Maximizer;

macro_rules! infos {
    ($($konst:ident, $id:literal, $name:literal, $short:literal, $cat:ident, $params:expr;)*) => {
        $(pub static $konst: PluginInfo = PluginInfo {
            id: $id, name: $name, short_name: $short, category: Category::$cat, params: $params, is_instrument: false, audiosuite: true,
        };)*
    };
}

infos! {
    EASY_EQ_INFO, "lyfe_eq", "Easy EQ", "EasyEQ", Eq, &[
        lin("low", "Bass", -15.0, 15.0, 0.0, Unit::Db),
        lin("mid", "Mids", -15.0, 15.0, 0.0, Unit::Db),
        lin("high", "Treble", -15.0, 15.0, 0.0, Unit::Db),
        lin("sweep", "Filter", -100.0, 100.0, 0.0, Unit::None),
    ];
    PUNCH_INFO, "lyfe_punch", "Punch", "Punch", Dynamics, &[
        lin("amount", "Amount", 0.0, 100.0, 45.0, Unit::Percent),
        log("attack", "Attack", 0.5, 80.0, 12.0, Unit::Ms),
        log("release", "Release", 20.0, 800.0, 120.0, Unit::Ms),
    ];
    DRIVE_INFO, "lyfe_drive", "Distortion", "Distort", Harmonic, &[
        choice("type", "Type", DRIVES, 0),
        lin("amount", "Amount", 0.0, 100.0, 40.0, Unit::Percent),
        lin("tone", "Tone", -100.0, 100.0, 0.0, Unit::None),
        lin("mix", "Mix", 0.0, 100.0, 100.0, Unit::Percent),
    ];
    CHORUS_INFO, "lyfe_chorus", "Stereo Chorus", "StChorus", Modulation, &[
        lin("amount", "Amount", 0.0, 100.0, 50.0, Unit::Percent),
        log("rate", "Rate", 0.1, 6.0, 0.7, Unit::Hz),
        lin("depth", "Depth", 0.0, 100.0, 45.0, Unit::Percent),
    ];
    DELAY_INFO, "lyfe_delay", "Tempo Delay", "TmpDelay", Delay, &[
        choice("time", "Time", TIMES, 6),
        lin("repeats", "Repeats", 0.0, 95.0, 40.0, Unit::Percent),
        lin("amount", "Amount", 0.0, 100.0, 35.0, Unit::Percent),
        log("tone", "Tone", 500.0, 18_000.0, 5000.0, Unit::Hz),
        toggle("ping_pong", "Ping-pong", true),
    ];
    REVERB_INFO, "lyfe_reverb", "Space Reverb", "SpaceRev", Reverb, &[
        choice("type", "Type", SPACES, 2),
        lin("amount", "Amount", 0.0, 100.0, 35.0, Unit::Percent),
        lin("length", "Length", 25.0, 250.0, 100.0, Unit::Percent),
        lin("tone", "Tone", -100.0, 100.0, 0.0, Unit::None),
        lin("pre_delay", "Pre-Delay", 0.0, 150.0, 0.0, Unit::Ms),
    ];
    LOUD_INFO, "lyfe_loud", "Loudness", "Loudness", Dynamics, &[
        lin("amount", "Amount", 0.0, 24.0, 6.0, Unit::Db),
        lin("ceiling", "Ceiling", -12.0, 0.0, -0.5, Unit::Db),
    ];
}

const DRIVES: &[&str] = &["Warm", "Tube", "Guitar Amp", "Fuzz"];
const TIMES: &[&str] =
    &["1/32", "1/16 triplet", "1/16", "1/16 dotted", "1/8 triplet", "1/8", "1/8 dotted", "1/4 triplet", "1/4", "1/4 dotted", "1/2", "1 bar"];
/// Each time in quarter notes ("1 bar" follows the time signature).
const QUARTERS: [f64; 11] = [0.125, 1.0 / 6.0, 0.25, 0.375, 1.0 / 3.0, 0.5, 0.75, 2.0 / 3.0, 1.0, 1.5, 2.0];
const SPACES: &[&str] = &["Room", "Studio", "Hall", "Plate", "Cathedral"];

/// Makes the effect with this id.
pub(crate) fn create(id: &str) -> Option<Box<dyn Plugin>> {
    Some(match id {
        "lyfe_eq" => Box::new(Fx::new(&EASY_EQ_INFO, EasyEq::new())),
        "lyfe_punch" => Box::new(Fx::new(&PUNCH_INFO, Punch::new())),
        "lyfe_drive" => Box::new(Fx::new(&DRIVE_INFO, Drive::new())),
        "lyfe_chorus" => Box::new(Fx::new(&CHORUS_INFO, Chorus::new())),
        "lyfe_delay" => Box::new(Fx::new(&DELAY_INFO, TempoDelay::new())),
        "lyfe_reverb" => Box::new(Fx::new(&REVERB_INFO, SpaceReverb::new())),
        "lyfe_loud" => Box::new(Loud::new()),
        _ => return None,
    })
}

/// What an effect does to a stereo signal, a frame at a time.
trait Core: Send {
    fn prepare(&mut self, sr: f32);
    fn reset(&mut self);
    /// Takes the controls' values (smoothing what would click).
    fn set(&mut self, p: &Params, sr: f32, song: &Song);
    fn frame(&mut self, x: [f32; 2]) -> [f32; 2];
    /// Seconds it goes on sounding after its input ends.
    fn tail(&self) -> f32 {
        0.0
    }
    fn reduction_db(&self) -> f32 {
        0.0
    }
}

/// What effects need to know about the song.
#[derive(Clone, Copy, PartialEq)]
struct Song {
    tempo: f64,
    /// Quarter notes in a bar.
    bar: f64,
}

/// An effect as a plugin: mono tracks are fed to both sides and folded back, channels past the
/// second pass through.
struct Fx<C: Core> {
    info: &'static PluginInfo,
    p: Params,
    sr: f32,
    ch: usize,
    song: Song,
    core: C,
}

impl<C: Core> Fx<C> {
    fn new(info: &'static PluginInfo, core: C) -> Self {
        Self { info, p: Params::new(info.params), sr: 48_000.0, ch: 2, song: Song { tempo: 120.0, bar: 4.0 }, core }
    }
}

impl<C: Core> Plugin for Fx<C> {
    fn info(&self) -> &'static PluginInfo {
        self.info
    }

    fn set_param(&mut self, id: &str, value: f32) -> bool {
        let known = self.p.set(id, value).is_some();
        if known {
            self.core.set(&self.p, self.sr, &self.song);
        }
        known
    }

    fn param(&self, id: &str) -> Option<f32> {
        self.p.get(id)
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        self.core.prepare(self.sr);
        self.core.set(&self.p, self.sr, &self.song);
        self.core.reset();
    }

    fn reset(&mut self) {
        self.core.reset();
    }

    fn set_transport(&mut self, t: &Transport) {
        let song = Song {
            tempo: if t.tempo.is_finite() && t.tempo > 1.0 { t.tempo } else { 120.0 },
            bar: f64::from(t.numerator.clamp(1, 32)) * 4.0 / f64::from(t.denominator.clamp(1, 64)),
        };
        if song != self.song {
            self.song = song;
            self.core.set(&self.p, self.sr, &self.song);
        }
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.ch.min(io.len());
        let frames = frames_in(io, frames, ch);
        let sane = |v: f32| if v.is_finite() { v } else { 0.0 };
        match io {
            [one] => {
                for x in one.iter_mut().take(frames) {
                    let v = sane(*x);
                    let [l, r] = self.core.frame([v, v]);
                    *x = 0.5 * (l + r);
                }
            }
            [left, right, ..] if ch >= 2 => {
                for (l, r) in left.iter_mut().zip(right.iter_mut()).take(frames) {
                    [*l, *r] = self.core.frame([sane(*l), sane(*r)]);
                }
            }
            _ => {}
        }
    }

    fn tail_samples(&self) -> usize {
        ms_to_samples(self.core.tail() * 1000.0, self.sr) as usize
    }

    fn gain_reduction_db(&self) -> f32 {
        self.core.reduction_db()
    }
}

// ---------------------------------------------------------------------------------------------

/// Bass, mids and treble, and a DJ filter: left of the middle it closes down to the bass, right of
/// it only the top is left.
struct EasyEq {
    sr: f32,
    gains: [Smoother; 3],
    sweep: Smoother,
    bands: [[Biquad; 3]; 2],
    /// The filter's two sides, closing down and opening up; both always run, so moving between
    /// them never starts one from nothing.
    closing: [[Biquad; 2]; 2],
    opening: [[Biquad; 2]; 2],
    tick: usize,
    /// How much of each side is heard.
    sides: [Smoother; 2],
}

impl EasyEq {
    const STEP: usize = 8;

    fn new() -> Self {
        Self {
            sr: 48_000.0,
            gains: [Smoother::new(0.0); 3],
            sweep: Smoother::new(0.0),
            bands: Default::default(),
            closing: Default::default(),
            opening: Default::default(),
            tick: 0,
            sides: [Smoother::new(0.0); 2],
        }
    }

    fn design(&mut self) {
        let [low, mid, high] = [0, 1, 2].map(|i| self.gains[i].advance(Self::STEP));
        let sweep = self.sweep.advance(Self::STEP) / 100.0;
        self.sides[0].set((-sweep / 0.05).clamp(0.0, 1.0));
        self.sides[1].set((sweep / 0.05).clamp(0.0, 1.0));
        let sr = self.sr;
        for b in &mut self.bands {
            b[0].set(FilterType::LowShelf, 130.0, FRAC_1_SQRT_2, low, sr);
            b[1].set(FilterType::Peak, 1000.0, 0.6, mid, sr);
            b[2].set(FilterType::HighShelf, 5500.0, FRAC_1_SQRT_2, high, sr);
        }
        let down = (19_000.0 * 0.0075f32.powf((-sweep).max(0.0))).min(0.42 * sr);
        let up = 22.0 * 230f32.powf(sweep.max(0.0));
        for (side, kind, hz) in [(&mut self.closing, FilterType::LowPass, down), (&mut self.opening, FilterType::HighPass, up)] {
            for b in side {
                // Two in a row with a little resonance: a filter that is heard to move.
                b[0].set(kind, hz, 0.54, 0.0, sr);
                b[1].set(kind, hz, 1.5, 0.0, sr);
            }
        }
    }
}

impl Core for EasyEq {
    fn prepare(&mut self, sr: f32) {
        self.sr = sr;
        self.gains.iter_mut().for_each(|s| s.set_time(25.0, sr));
        self.sweep.set_time(40.0, sr);
        self.sides.iter_mut().for_each(|s| s.set_time(8.0, sr));
    }

    fn reset(&mut self) {
        self.gains.iter_mut().for_each(Smoother::snap);
        self.sweep.snap();
        self.bands.iter_mut().flatten().chain(self.closing.iter_mut().flatten()).chain(self.opening.iter_mut().flatten()).for_each(Biquad::reset);
        self.design();
        self.sides.iter_mut().for_each(Smoother::snap);
        self.tick = 0;
    }

    fn set(&mut self, p: &Params, _sr: f32, _song: &Song) {
        for (i, g) in self.gains.iter_mut().enumerate() {
            g.set(p.v(i));
        }
        self.sweep.set(p.v(3));
    }

    fn frame(&mut self, x: [f32; 2]) -> [f32; 2] {
        if self.tick == 0 {
            self.design();
        }
        self.tick = (self.tick + 1) % Self::STEP;
        let [closing, opening] = [0, 1].map(|i| self.sides[i].next());
        let mut y = x;
        for (c, v) in y.iter_mut().enumerate() {
            *v = chain(&mut self.bands[c], *v);
            let (down, up) = (chain(&mut self.closing[c], *v), chain(&mut self.opening[c], *v));
            *v += (down - *v) * closing + (up - *v) * opening;
        }
        y
    }
}

// ---------------------------------------------------------------------------------------------

/// A compressor on one knob: more Amount lowers the threshold, steepens the ratio and makes up the
/// level, so it gets denser rather than quieter.
struct Punch {
    amount: Smoother,
    attack: f32,
    release: f32,
    level: f32,
    reduction: f32,
}

impl Punch {
    fn new() -> Self {
        Self { amount: Smoother::new(0.45), attack: 0.0, release: 0.0, level: 0.0, reduction: 0.0 }
    }
}

impl Core for Punch {
    fn prepare(&mut self, sr: f32) {
        self.amount.set_time(30.0, sr);
    }

    fn reset(&mut self) {
        self.amount.snap();
        self.level = 0.0;
        self.reduction = 0.0;
    }

    fn set(&mut self, p: &Params, sr: f32, _song: &Song) {
        self.amount.set(p.v(0) / 100.0);
        self.attack = time_coef(p.v(1), sr);
        self.release = time_coef(p.v(2), sr);
    }

    fn frame(&mut self, x: [f32; 2]) -> [f32; 2] {
        let a = self.amount.next();
        let peak = x[0].abs().max(x[1].abs());
        let threshold = -8.0 - 28.0 * a;
        let slope = 1.0 - 1.0 / (1.0 + 7.0 * a);
        // Six dB of knee.
        let over = gain_to_db(peak.max(1.0e-6)) - threshold;
        let over = if over < -3.0 {
            0.0
        } else if over < 3.0 {
            (over + 3.0).powi(2) / 12.0
        } else {
            over
        };
        let want = over * slope;
        let coef = if want > self.level { self.attack } else { self.release };
        self.level = flush(want + (self.level - want) * coef);
        self.reduction = self.level;
        let g = db_to_gain(-self.level - threshold * slope * (0.36 + 0.14 * a));
        // With Amount at zero this is a wire.
        x.map(|v| v * g)
    }

    fn reduction_db(&self) -> f32 {
        self.reduction
    }
}

// ---------------------------------------------------------------------------------------------

/// Distortion at four times the sample rate (so the new overtones don't fold back as noise):
/// tape-like warmth, an uneven tube, a guitar amp with its speaker, and a fuzz.
struct Drive {
    sr: f32,
    kind: usize,
    amount: Smoother,
    tone: Smoother,
    mix: Smoother,
    up: [[Biquad; 2]; 2],
    down: [[Biquad; 2]; 2],
    pre: [[Biquad; 2]; 2],
    cab: [[Biquad; 4]; 2],
    shelf: [Biquad; 2],
    dc: [[f32; 2]; 2],
    tick: usize,
    /// Fades a change of type.
    fade: f32,
}

impl Drive {
    fn new() -> Self {
        Self {
            sr: 48_000.0,
            kind: 0,
            amount: Smoother::new(0.4),
            tone: Smoother::new(0.0),
            mix: Smoother::new(1.0),
            up: Default::default(),
            down: Default::default(),
            pre: Default::default(),
            cab: Default::default(),
            shelf: Default::default(),
            dc: [[0.0; 2]; 2],
            tick: 0,
            fade: 1.0,
        }
    }

    /// The curve of each type for a signal already raised to its drive.
    #[inline]
    fn shape(kind: usize, x: f32) -> f32 {
        match kind {
            0 => x.tanh(),
            // One half of the wave gives way before the other: even overtones.
            1 | 2 => {
                let x = x + 0.22;
                if x >= 0.0 { x / (1.0 + x.powf(1.6)).powf(0.625) } else { 1.15 * (x / 1.15).tanh() }
            }
            _ => (1.6 * x).clamp(-1.0, 1.0) * 0.85 + 0.15 * (4.0 * x).sin() * (1.0 - x.abs()).max(0.0),
        }
    }
}

/// One sample through filters in a row.
#[inline]
fn chain(filters: &mut [Biquad], x: f32) -> f32 {
    filters.iter_mut().fold(x, |v, f| f.process_sample(v))
}

impl Core for Drive {
    fn prepare(&mut self, sr: f32) {
        self.sr = sr;
        for s in [&mut self.amount, &mut self.tone, &mut self.mix] {
            s.set_time(25.0, sr);
        }
        let (fast, cut) = (4.0 * sr, (0.42 * sr).min(19_000.0));
        for c in 0..2 {
            for f in [&mut self.up[c], &mut self.down[c]] {
                f[0].set(FilterType::LowPass, cut, 0.541, 0.0, fast);
                f[1].set(FilterType::LowPass, cut, 1.307, 0.0, fast);
            }
            // The amp: tight lows and forward mids going in, a 12-inch speaker coming out.
            self.pre[c][0].set(FilterType::HighPass, 110.0, 0.6, 0.0, sr);
            self.pre[c][1].set(FilterType::Peak, 750.0, 0.7, 5.0, sr);
            self.cab[c][0].set(FilterType::HighPass, 80.0, 0.9, 0.0, sr);
            self.cab[c][1].set(FilterType::Peak, 2600.0, 1.1, 4.0, sr);
            self.cab[c][2].set(FilterType::LowPass, 4700.0, 0.8, 0.0, sr);
            self.cab[c][3].set(FilterType::LowPass, 5600.0, 0.6, 0.0, sr);
        }
    }

    fn reset(&mut self) {
        for s in [&mut self.amount, &mut self.tone, &mut self.mix] {
            s.snap();
        }
        for f in self.up.iter_mut().chain(&mut self.down).chain(&mut self.pre).flatten() {
            f.reset();
        }
        self.cab.iter_mut().flatten().chain(&mut self.shelf).for_each(Biquad::reset);
        self.dc = [[0.0; 2]; 2];
        self.tick = 0;
        self.fade = 1.0;
    }

    fn set(&mut self, p: &Params, _sr: f32, _song: &Song) {
        let kind = p.choice(0).min(DRIVES.len() - 1);
        if kind != self.kind {
            self.kind = kind;
            self.fade = 0.0;
        }
        self.amount.set(p.v(1) / 100.0);
        self.tone.set(p.v(2) / 100.0);
        self.mix.set(p.v(3) / 100.0);
    }

    fn frame(&mut self, x: [f32; 2]) -> [f32; 2] {
        if self.tick == 0 {
            let tone = self.tone.advance(16);
            for s in &mut self.shelf {
                s.set(FilterType::HighShelf, 2200.0, 0.6, 14.0 * tone, self.sr);
            }
        }
        self.tick = (self.tick + 1) % 16;
        let a = self.amount.next();
        let mix = self.mix.next();
        self.fade += (1.0 - self.fade) * (200.0 / self.sr);
        let kind = self.kind;
        // Up to +32 dB going in (the fuzz and the amp more), most of it taken back coming out.
        let drive = db_to_gain(match kind {
            0 => 4.0 + 26.0 * a,
            1 => 6.0 + 28.0 * a,
            2 => 12.0 + 32.0 * a,
            _ => 18.0 + 30.0 * a,
        });
        let back = match kind {
            0 => 1.1 / drive.powf(0.66),
            1 => 1.35 / drive.powf(0.66),
            2 => 1.05 / drive.powf(0.66),
            _ => 1.3 / drive.powf(0.55),
        };
        let mut y = [0.0f32; 2];
        for c in 0..2 {
            let mut v = x[c];
            if kind == 2 {
                v = chain(&mut self.pre[c], v);
            }
            let mut out = 0.0;
            for k in 0..4 {
                let s = if k == 0 { 4.0 * v } else { 0.0 };
                let s = chain(&mut self.up[c], s);
                let s = Self::shape(kind, s * drive);
                out = chain(&mut self.down[c], s);
            }
            // The uneven curves push the wave to one side: take that out.
            let dc = &mut self.dc[c];
            let d = out - dc[0] + 0.9985 * dc[1];
            *dc = [out, flush(d)];
            let mut d = d;
            if kind == 2 {
                d = 1.5 * chain(&mut self.cab[c], d);
            }
            let wet = self.shelf[c].process_sample(d) * back * self.fade;
            y[c] = x[c] * (1.0 - mix) + wet * mix;
        }
        y
    }
}

// ---------------------------------------------------------------------------------------------

/// Three slightly detuned copies on each side, each wandering at its own pace.
struct Chorus {
    sr: f32,
    amount: Smoother,
    depth: Smoother,
    rate: f32,
    lines: [DelayLine; 2],
    phase: [f32; 3],
    hp: [f32; 2],
    hp_coef: f32,
}

impl Chorus {
    const DELAYS: [f32; 3] = [9.7, 14.9, 21.3];
    const PACES: [f32; 3] = [1.0, 0.77, 1.31];

    fn new() -> Self {
        Self {
            sr: 48_000.0,
            amount: Smoother::new(0.5),
            depth: Smoother::new(0.45),
            rate: 0.7,
            lines: Default::default(),
            phase: [0.0, 0.33, 0.71],
            hp: [0.0; 2],
            hp_coef: 0.0,
        }
    }
}

impl Core for Chorus {
    fn prepare(&mut self, sr: f32) {
        self.sr = sr;
        self.amount.set_time(30.0, sr);
        self.depth.set_time(60.0, sr);
        self.hp_coef = 1.0 - (-TAU * 160.0 / sr).exp();
        for l in &mut self.lines {
            l.allocate(ms_to_samples(32.0, sr) as usize);
        }
    }

    fn reset(&mut self) {
        self.lines.iter_mut().for_each(DelayLine::clear);
        self.amount.snap();
        self.depth.snap();
        self.hp = [0.0; 2];
        self.phase = [0.0, 0.33, 0.71];
    }

    fn set(&mut self, p: &Params, _sr: f32, _song: &Song) {
        self.amount.set(p.v(0) / 100.0);
        self.rate = p.v(1);
        self.depth.set(p.v(2) / 100.0);
    }

    fn frame(&mut self, x: [f32; 2]) -> [f32; 2] {
        let amount = self.amount.next();
        let depth = self.depth.next();
        // The bass stays where it is: only what is above it spreads.
        for c in 0..2 {
            self.hp[c] = flush(self.hp[c] + self.hp_coef * (x[c] - self.hp[c]));
            self.lines[c].push(x[c] - self.hp[c]);
        }
        let mut wet = [0.0f32; 2];
        for i in 0..3 {
            self.phase[i] = (self.phase[i] + self.rate * Self::PACES[i] / self.sr).fract();
            let (s, c) = (self.phase[i] * TAU).sin_cos();
            let at = |m: f32| ms_to_samples(Self::DELAYS[i] + 4.2 * depth * m, self.sr);
            wet[0] += self.lines[0].read_cubic(at(s));
            wet[1] += self.lines[1].read_cubic(at(c));
        }
        let g = 0.75 * amount;
        // A little taken back so the level stays put as the copies come in.
        let keep = 1.0 - 0.22 * amount;
        [x[0] * keep + g * wet[0] - 0.35 * g * wet[1], x[1] * keep + g * wet[1] - 0.35 * g * wet[0]]
    }

    fn tail(&self) -> f32 {
        0.04
    }
}

// ---------------------------------------------------------------------------------------------

/// Echoes in time with the song, a little darker each time round, from side to side if wanted.
struct TempoDelay {
    sr: f32,
    lines: [DelayLine; 2],
    /// The delay heard, the one it is fading to, and how far that fade is.
    now: f32,
    next: f32,
    fade: f32,
    repeats: Smoother,
    amount: Smoother,
    tone: f32,
    low: [f32; 2],
    high: [f32; 2],
    high_coef: f32,
    ping: Smoother,
}

impl TempoDelay {
    const MAX_SECS: f32 = 6.0;

    fn new() -> Self {
        Self {
            sr: 48_000.0,
            lines: Default::default(),
            now: 18_000.0,
            next: 18_000.0,
            fade: 1.0,
            repeats: Smoother::new(0.4),
            amount: Smoother::new(0.35),
            tone: 0.5,
            low: [0.0; 2],
            high: [0.0; 2],
            high_coef: 0.0,
            ping: Smoother::new(1.0),
        }
    }
}

impl Core for TempoDelay {
    fn prepare(&mut self, sr: f32) {
        self.sr = sr;
        for l in &mut self.lines {
            l.allocate((Self::MAX_SECS * sr) as usize + 8);
        }
        for s in [&mut self.repeats, &mut self.amount, &mut self.ping] {
            s.set_time(30.0, sr);
        }
        self.high_coef = 1.0 - (-TAU * 110.0 / sr).exp();
    }

    fn reset(&mut self) {
        self.lines.iter_mut().for_each(DelayLine::clear);
        self.now = self.next;
        self.fade = 1.0;
        for s in [&mut self.repeats, &mut self.amount, &mut self.ping] {
            s.snap();
        }
        self.low = [0.0; 2];
        self.high = [0.0; 2];
    }

    fn set(&mut self, p: &Params, sr: f32, song: &Song) {
        let quarters = QUARTERS.get(p.choice(0)).copied().unwrap_or(song.bar);
        let want = ((quarters * 60.0 / song.tempo) as f32).clamp(0.005, Self::MAX_SECS) * sr;
        if (want - self.next).abs() > 0.5 {
            // Change by fading from one echo time to the other, not by sliding (which would bend
            // the pitch of what is in the line).
            if self.fade >= 1.0 {
                self.now = self.next;
            }
            self.next = want;
            self.fade = 0.0;
        }
        self.repeats.set(p.v(1) / 100.0);
        self.amount.set(p.v(2) / 100.0);
        self.tone = 1.0 - (-TAU * p.v(3).min(0.45 * sr) / sr).exp();
        self.ping.set(if p.on(4) { 1.0 } else { 0.0 });
    }

    fn frame(&mut self, x: [f32; 2]) -> [f32; 2] {
        let repeats = self.repeats.next();
        // Full up, the first echo is as loud as the note.
        let amount = self.amount.next();
        let ping = self.ping.next();
        let mut e = [0.0f32; 2];
        for c in 0..2 {
            let mut v = self.lines[c].read(self.next);
            if self.fade < 1.0 {
                v = v * self.fade + self.lines[c].read(self.now) * (1.0 - self.fade);
            }
            self.low[c] = flush(self.low[c] + self.tone * (v - self.low[c]));
            self.high[c] = flush(self.high[c] + self.high_coef * (self.low[c] - self.high[c]));
            e[c] = self.low[c] - self.high[c];
        }
        if self.fade < 1.0 {
            self.fade = (self.fade + 1.0 / ms_to_samples(60.0, self.sr)).min(1.0);
        }
        // Ping-pong: everything goes in on the left and crosses over each time round.
        let mid = 0.5 * (x[0] + x[1]);
        let into = [x[0] + (mid * 1.3 - x[0]) * ping, x[1] * (1.0 - ping)];
        let back = [e[0] + (e[1] - e[0]) * ping, e[1] + (e[0] - e[1]) * ping];
        for c in 0..2 {
            // A soft ceiling keeps long repeats from piling up.
            let v = into[c] + repeats * back[c];
            self.lines[c].push(if v.abs() > 0.8 { v.signum() * (0.8 + ((v.abs() - 0.8) * 1.2).tanh() / 1.2) } else { v });
        }
        [x[0] + amount * e[0], x[1] + amount * e[1]]
    }

    fn tail(&self) -> f32 {
        let repeats = self.repeats.value().clamp(0.0, 0.95);
        let rounds = if repeats < 0.01 { 1.0 } else { (0.001f32.ln() / repeats.ln()).clamp(1.0, 150.0) + 1.0 };
        self.next / self.sr * rounds
    }
}

// ---------------------------------------------------------------------------------------------

struct SpaceReverb {
    sr: f32,
    space: Space,
    shape: Shape,
    /// Waits for the sound to fade out before the room changes size.
    waiting: bool,
    duck: f32,
    amount: Smoother,
}

impl SpaceReverb {
    fn new() -> Self {
        let shape = Self::shape(2, 1.0, 0.0, 0.0);
        Self { sr: 48_000.0, space: Space::new(shape), shape, waiting: false, duck: 1.0, amount: Smoother::new(0.35) }
    }

    fn shape(kind: usize, length: f32, tone: f32, pre: f32) -> Shape {
        let (size, decay, damp, pre_ms, early, drift, low_cut) = match kind {
            0 => (0.26, 0.55, 6500.0, 2.0, 0.75, 0.2, 120.0),
            1 => (0.42, 1.1, 8000.0, 6.0, 0.55, 0.3, 140.0),
            2 => (0.78, 2.4, 6200.0, 20.0, 0.35, 0.5, 120.0),
            3 => (0.40, 1.9, 12_500.0, 6.0, 0.0, 0.7, 180.0),
            _ => (1.0, 5.5, 4800.0, 32.0, 0.25, 0.6, 110.0),
        };
        Shape { size, decay: decay * length, damp_hz: (damp * 4f32.powf(tone)).clamp(900.0, 20_000.0), pre_ms: pre_ms + pre, early, drift, low_cut }
    }
}

impl Core for SpaceReverb {
    fn prepare(&mut self, sr: f32) {
        self.sr = sr;
        self.space.prepare(sr);
        self.amount.set_time(30.0, sr);
    }

    fn reset(&mut self) {
        self.space.set(self.shape);
        self.space.reset();
        self.waiting = false;
        self.duck = 1.0;
        self.amount.snap();
    }

    fn set(&mut self, p: &Params, _sr: f32, _song: &Song) {
        self.amount.set((p.v(1) / 100.0).powf(1.2) * 1.5);
        let shape = Self::shape(p.choice(0), p.v(2) / 100.0, p.v(3) / 100.0, p.v(4));
        let moved = shape.size != self.shape.size || shape.pre_ms != self.shape.pre_ms;
        self.shape = shape;
        if moved {
            self.waiting = true;
        } else if !self.waiting {
            self.space.set(shape);
        }
    }

    fn frame(&mut self, x: [f32; 2]) -> [f32; 2] {
        let step = 1.0 / ms_to_samples(20.0, self.sr);
        if self.waiting {
            self.duck -= step;
            if self.duck <= 0.0 {
                self.duck = 0.0;
                self.space.set(self.shape);
                self.waiting = false;
            }
        } else if self.duck < 1.0 {
            self.duck = (self.duck + step).min(1.0);
        }
        let w = self.space.frame(x);
        let g = self.amount.next() * self.duck;
        [x[0] + g * w[0], x[1] + g * w[1]]
    }

    fn tail(&self) -> f32 {
        self.space.tail()
    }
}

// ---------------------------------------------------------------------------------------------

/// The Maximizer on one knob: Amount is how much louder, the peaks stay under the ceiling.
struct Loud {
    p: Params,
    inner: Maximizer,
}

impl Loud {
    fn new() -> Self {
        let mut l = Self { p: Params::new(LOUD_INFO.params), inner: Maximizer::new() };
        l.inner.set_param("release", 90.0);
        l.update();
        l
    }

    fn update(&mut self) {
        // The maximizer makes up for its threshold: that far down is that much louder, less what
        // the ceiling takes.
        let ceiling = self.p.v(1);
        self.inner.set_param("ceiling", ceiling);
        self.inner.set_param("threshold", -(self.p.v(0)));
    }
}

impl Plugin for Loud {
    crate::params::param_plumbing!(LOUD_INFO);

    fn prepare(&mut self, sample_rate: f32, max_block: usize, channels: usize) {
        self.inner.prepare(sample_rate, max_block, channels);
    }

    fn reset(&mut self) {
        self.inner.reset();
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        self.inner.process(io, frames);
    }

    fn latency(&self) -> usize {
        self.inner.latency()
    }

    fn gain_reduction_db(&self) -> f32 {
        self.inner.gain_reduction_db()
    }
}

#[cfg(test)]
#[path = "fx_tests.rs"]
mod tests;
