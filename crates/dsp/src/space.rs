//! A stereo room: early reflections, then a dense 16-line feedback delay network. The recorded
//! instruments' Room control and the Lyfe Reverb effect share it.
//!
//! The network's delays are spread over one room size and mixed with a Hadamard matrix, each line
//! loses level and top end for its length (so the tail fades evenly), and a few lines drift slowly
//! so long tails shimmer instead of ringing at fixed pitches.

use crate::util::{DelayLine, flush, sane_sr};
use std::f32::consts::TAU;

const LINES: usize = 16;
const DIFFUSERS: usize = 4;
const TAPS: usize = 10;
const MAX_SIZE: f32 = 1.0;
const MAX_PRE_MS: f32 = 200.0;

/// Line lengths in ms at size 1 (a hall), mutually irregular so no two reinforce a pitch.
const LINE_MS: [f32; LINES] = [41.3, 46.9, 52.1, 57.7, 62.3, 67.9, 71.9, 77.3, 83.1, 88.7, 93.7, 98.9, 104.3, 109.7, 115.1, 121.3];
const DIFF_MS: [[f32; DIFFUSERS]; 2] = [[2.11, 3.47, 5.83, 8.69], [2.39, 3.13, 6.31, 8.09]];
/// Early reflections at size 1: (ms, left gain, right gain).
const EARLY: [(f32, f32, f32); TAPS] = [
    (7.9, 0.80, 0.22),
    (11.3, 0.20, 0.78),
    (17.1, 0.66, 0.30),
    (21.7, -0.26, -0.62),
    (28.9, -0.52, 0.18),
    (34.3, 0.20, 0.50),
    (43.7, 0.40, -0.20),
    (52.9, -0.16, 0.36),
    (64.1, 0.28, 0.14),
    (73.3, 0.12, -0.26),
];

/// What a room sounds like.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Shape {
    /// 0.05 (a booth) to 1 (a cathedral).
    pub(crate) size: f32,
    /// Seconds for the tail to fall 60 dB.
    pub(crate) decay: f32,
    /// Where the walls start to swallow the highs.
    pub(crate) damp_hz: f32,
    pub(crate) pre_ms: f32,
    /// The share of early reflections against the tail, 0 to 1.
    pub(crate) early: f32,
    /// How far the tail drifts, 0 to 1.
    pub(crate) drift: f32,
    /// Removes rumble from what enters the room.
    pub(crate) low_cut: f32,
}

#[derive(Default)]
struct Allpass {
    buf: Vec<f32>,
    pos: usize,
}

impl Allpass {
    #[inline]
    fn process(&mut self, x: f32, g: f32) -> f32 {
        let Some(slot) = self.buf.get_mut(self.pos) else { return x };
        let d = *slot;
        let v = x + g * d;
        *slot = flush(v);
        self.pos += 1;
        if self.pos >= self.buf.len() {
            self.pos = 0;
        }
        d - g * v
    }
}

#[inline]
fn mix16(v: &mut [f32; LINES]) {
    let mut h = 1;
    while h < LINES {
        let mut i = 0;
        while i < LINES {
            for j in i..i + h {
                let (a, b) = (v[j], v[j + h]);
                v[j] = a + b;
                v[j + h] = a - b;
            }
            i += h * 2;
        }
        h *= 2;
    }
    v.iter_mut().for_each(|x| *x *= 0.25);
}

/// The room itself: feed it a stereo frame, get the reflections alone back.
pub(crate) struct Space {
    sr: f32,
    shape: Shape,
    input: [DelayLine; 2],
    diff: [[Allpass; DIFFUSERS]; 2],
    lines: [DelayLine; LINES],
    len: [f32; LINES],
    gain: [f32; LINES],
    low: [f32; LINES],
    damp: [f32; LINES],
    hp: [f32; 2],
    hp_coef: f32,
    pre: f32,
    tap: [usize; TAPS],
    phase: f32,
    /// Keeps the room equally loud whatever its size and decay.
    level: f32,
    /// Samples since anything went in or the tail was still audible.
    quiet: usize,
}

impl Space {
    pub(crate) fn new(shape: Shape) -> Self {
        Self {
            sr: 48_000.0,
            shape,
            input: Default::default(),
            diff: Default::default(),
            lines: Default::default(),
            len: [1.0; LINES],
            gain: [0.0; LINES],
            low: [0.0; LINES],
            damp: [0.0; LINES],
            hp: [0.0; 2],
            hp_coef: 0.0,
            pre: 1.0,
            tap: [1; TAPS],
            phase: 0.0,
            level: 1.0,
            quiet: usize::MAX / 2,
        }
    }

    pub(crate) fn prepare(&mut self, sr: f32) {
        self.sr = sane_sr(sr);
        let n = |ms: f32| (ms * 0.001 * self.sr) as usize;
        let longest = EARLY.iter().map(|e| e.0).fold(0.0, f32::max) * MAX_SIZE;
        for d in &mut self.input {
            d.allocate(n(MAX_PRE_MS + longest) + 8);
        }
        for (side, ms) in self.diff.iter_mut().zip(DIFF_MS) {
            for (a, ms) in side.iter_mut().zip(ms) {
                a.buf = vec![0.0; n(ms).max(1)];
                a.pos = 0;
            }
        }
        for (l, ms) in self.lines.iter_mut().zip(LINE_MS) {
            l.allocate(n(ms * MAX_SIZE) + 64);
        }
        self.apply();
        self.reset();
    }

    pub(crate) fn reset(&mut self) {
        self.input.iter_mut().for_each(DelayLine::clear);
        self.diff.iter_mut().flatten().for_each(|a| a.buf.iter_mut().for_each(|v| *v = 0.0));
        self.lines.iter_mut().for_each(DelayLine::clear);
        self.low = [0.0; LINES];
        self.hp = [0.0; 2];
        self.phase = 0.0;
        self.quiet = usize::MAX / 2;
    }

    pub(crate) fn set(&mut self, shape: Shape) {
        if shape != self.shape {
            self.shape = shape;
            self.apply();
        }
    }

    fn apply(&mut self) {
        let s = self.shape;
        let size = s.size.clamp(0.05, MAX_SIZE);
        let decay = s.decay.clamp(0.1, 30.0);
        let sr = self.sr;
        self.pre = (s.pre_ms.clamp(0.0, MAX_PRE_MS) * 0.001 * sr).max(1.0);
        for (t, e) in self.tap.iter_mut().zip(EARLY) {
            *t = (self.pre + e.0 * size * 0.001 * sr) as usize;
        }
        // Small rooms keep some spread: a booth is not a hall scaled down to a comb.
        let scale = 0.12 + 0.88 * size;
        for i in 0..LINES {
            let secs = LINE_MS[i] * scale * 0.001;
            self.len[i] = secs * sr;
            self.gain[i] = 10f32.powf(-3.0 * secs / decay).min(0.9998);
            // Longer lines pass the walls less often, so each pass takes more of the highs.
            let hz = (s.damp_hz.clamp(500.0, 20_000.0) * (0.08 / secs).powf(0.35)).min(0.45 * sr);
            self.damp[i] = (-TAU * hz / sr).exp();
        }
        self.hp_coef = 1.0 - (-TAU * s.low_cut.clamp(10.0, 2000.0) / sr).exp();
        // The tail's energy grows with decay and shrinks with the lines' length.
        let mean = 0.083 * scale;
        self.level = (mean / decay * 13.8).sqrt().min(1.0) * 1.15;
    }

    /// Seconds until the tail is inaudible.
    pub(crate) fn tail(&self) -> f32 {
        self.shape.decay * 1.3 + 0.2
    }

    /// One frame of the room's sound for one frame of input. Costs almost nothing when silent.
    #[inline]
    pub(crate) fn frame(&mut self, x: [f32; 2]) -> [f32; 2] {
        if x[0].abs().max(x[1].abs()) > 1.0e-6 {
            self.quiet = 0;
        } else {
            self.quiet = self.quiet.saturating_add(1);
            // Once a whole tail has passed there is nothing left in the lines.
            if self.quiet as f32 > (self.tail() + 1.0) * self.sr {
                return [0.0; 2];
            }
        }
        let mut dry = [0.0f32; 2];
        for c in 0..2 {
            let v = if x[c].is_finite() { x[c] } else { 0.0 };
            self.hp[c] = flush(self.hp[c] + self.hp_coef * (v - self.hp[c]));
            self.input[c].push(v - self.hp[c]);
            dry[c] = self.input[c].read(self.pre);
        }
        let mut early = [0.0f32; 2];
        for (t, (_, l, r)) in self.tap.iter().zip(EARLY) {
            let (a, b) = (self.input[0].tap(*t), self.input[1].tap(*t));
            early[0] += l * (0.8 * a + 0.2 * b);
            early[1] += r * (0.2 * a + 0.8 * b);
        }
        for (side, v) in self.diff.iter_mut().zip(&mut dry) {
            for a in side {
                *v = a.process(*v, 0.62);
            }
        }
        self.phase += 0.43 / self.sr;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        let (s, c) = (self.phase * TAU).sin_cos();
        let depth = self.shape.drift * 0.00035 * self.sr;
        let drift = [s, 0.0, c, 0.0, -s, 0.0, -c, 0.0, c, 0.0, -s, 0.0, -c, 0.0, s, 0.0];
        let mut v = [0.0f32; LINES];
        for i in 0..LINES {
            let raw = self.lines[i].read(self.len[i] + depth * (1.0 + drift[i]));
            self.low[i] = flush(raw + (self.low[i] - raw) * self.damp[i]);
            v[i] = self.low[i] * self.gain[i];
        }
        let mut late = [0.0f32; 2];
        for (i, o) in v.iter().enumerate() {
            late[i & 1] += if i & 2 == 0 { *o } else { -*o };
        }
        mix16(&mut v);
        for (i, l) in self.lines.iter_mut().enumerate() {
            l.push(v[i] + 0.5 * if i & 4 == 0 { dry[i & 1] } else { -dry[i & 1] });
        }
        let e = self.shape.early.clamp(0.0, 1.0);
        let g = self.level * 0.9 * (1.0 - 0.5 * e);
        [late[0] * g + early[0] * e * 0.55, late[1] * g + early[1] * e * 0.55]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALL: Shape = Shape { size: 0.6, decay: 2.0, damp_hz: 7000.0, pre_ms: 10.0, early: 0.4, drift: 0.5, low_cut: 60.0 };

    fn impulse(shape: Shape, secs: f32) -> Vec<[f32; 2]> {
        let mut s = Space::new(shape);
        s.prepare(48_000.0);
        (0..(secs * 48_000.0) as usize).map(|n| s.frame(if n == 0 { [1.0, 1.0] } else { [0.0; 2] })).collect()
    }

    fn energy(x: &[[f32; 2]]) -> f32 {
        x.iter().map(|f| f[0] * f[0] + f[1] * f[1]).sum()
    }

    #[test]
    fn the_tail_fades_at_the_decay_time_and_is_stereo() {
        let x = impulse(HALL, 3.0);
        assert!(x.iter().flatten().all(|v| v.is_finite()));
        let at = |t: f32| 10.0 * energy(&x[(t * 48_000.0) as usize..((t + 0.1) * 48_000.0) as usize]).log10();
        let per_sec = at(0.4) - at(1.4);
        // 2 s for 60 dB is 30 dB a second; the highs go faster.
        assert!((26.0..50.0).contains(&per_sec), "{per_sec} dB/s");
        let side: f32 = x.iter().map(|f| (f[0] - f[1]).powi(2)).sum();
        assert!(side > 0.3 * energy(&x), "left and right differ");
    }

    #[test]
    fn every_size_is_about_equally_loud_and_stable() {
        let mut all = Vec::new();
        for (size, decay) in [(0.08, 0.3), (0.25, 0.7), (0.6, 2.0), (1.0, 6.0)] {
            let mut s = Space::new(Shape { size, decay, ..HALL });
            s.prepare(48_000.0);
            let mut rng = crate::util::Rng::new(7);
            let x: Vec<[f32; 2]> = (0..48_000 * 8).map(|_| s.frame([0.2 * rng.bipolar(), 0.2 * rng.bipolar()])).collect();
            let rms = (energy(&x[48_000 * 7..]) / 96_000.0).sqrt();
            all.push(20.0 * rms.log10());
        }
        let (lo, hi) = all.iter().fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
        assert!(hi - lo < 6.0 && hi < -8.0, "{all:?}");
    }
}
