//! 808 Bass: a mono sub-bass voice in the style of drum-machine bass drums tuned to notes.
//!
//! A sine whose pitch drops from a short "punch" above the note, an exponential amplitude decay,
//! drive (soft saturation that adds the upper harmonics small speakers need) and glide: a note
//! that starts while another is still held slides there without retriggering, which is how slide
//! notes are played. Releasing the note closes it quickly, so the note length shapes the tail.

use super::synth::{EventKind, EventQueue, MAX_EVENTS};
use crate::params::{Params, lin, log, param_plumbing};
use crate::util::{Smoother, frames_in, ms_to_samples, sane_channels, sane_sr};
use crate::{Category, ParamInfo, Plugin, PluginInfo, Unit, db_to_gain};
use std::f32::consts::TAU;

const LEVEL: usize = 0;
const TUNE: usize = 1;
const DECAY: usize = 2;
const PUNCH: usize = 3;
const PUNCH_TIME: usize = 4;
const DRIVE: usize = 5;
const GLIDE: usize = 6;
const RELEASE: usize = 7;
const VELOCITY: usize = 8;

static BASS_PARAMS: [ParamInfo; 9] = [
    lin("level", "Level", -48.0, 6.0, -4.0, Unit::Db),
    lin("tune", "Tune", -12.0, 12.0, 0.0, Unit::Semitones),
    log("decay", "Decay", 80.0, 8000.0, 1400.0, Unit::Ms),
    lin("punch", "Punch", 0.0, 100.0, 55.0, Unit::Percent),
    log("punch_time", "Punch Time", 4.0, 250.0, 35.0, Unit::Ms),
    lin("drive", "Drive", 0.0, 100.0, 30.0, Unit::Percent),
    log("glide", "Glide", 1.0, 1000.0, 70.0, Unit::Ms),
    log("release", "Release", 5.0, 2000.0, 60.0, Unit::Ms),
    lin("velocity", "Velocity Sens", 0.0, 100.0, 50.0, Unit::Percent),
];

pub static BASS808_INFO: PluginInfo = PluginInfo {
    id: "bass_808",
    name: "808 Bass",
    short_name: "808",
    category: Category::Instrument,
    params: &BASS_PARAMS,
    is_instrument: true,
    audiosuite: false,
};

/// Highest note offset the punch starts above the note, in semitones, at 100 %.
const PUNCH_SEMIS: f32 = 24.0;
/// Notes held at once that a release can fall back to.
const HELD: usize = 16;
const SILENT: f32 = 1.0e-5;

/// Coefficient that decays by 60 dB over `ms`.
fn decay60(ms: f32, sr: f32) -> f32 {
    (0.001f32.ln() / ms_to_samples(ms, sr).max(1.0)).exp()
}

fn hz(note: f32) -> f32 {
    440.0 * 2f32.powf((note - 69.0) / 12.0)
}

pub struct Bass808 {
    p: Params,
    sr: f32,
    ch: usize,
    events: EventQueue,
    level: Smoother,
    /// The pitch now and the pitch it is gliding to, in (fractional) MIDI notes.
    note: f32,
    target: f32,
    phase: f32,
    amp: f32,
    amp_coef: f32,
    punch: f32,
    punch_coef: f32,
    vel: f32,
    glide_coef: f32,
    /// Keys held, oldest first; the last is the one sounding.
    held: [u8; HELD],
    held_len: usize,
    gate: bool,
}

impl Default for Bass808 {
    fn default() -> Self {
        Self::new()
    }
}

impl Bass808 {
    pub fn new() -> Self {
        let mut b = Self {
            p: Params::new(&BASS_PARAMS),
            sr: 48_000.0,
            ch: 0,
            events: EventQueue::new(),
            level: Smoother::new(0.5),
            note: 36.0,
            target: 36.0,
            phase: 0.0,
            amp: 0.0,
            amp_coef: 0.0,
            punch: 0.0,
            punch_coef: 0.0,
            vel: 0.0,
            glide_coef: 0.0,
            held: [0; HELD],
            held_len: 0,
            gate: false,
        };
        b.update();
        b
    }

    fn update(&mut self) {
        self.level.set(db_to_gain(self.p.v(LEVEL)));
        // One-pole glide: ~99 % of the way in the Glide time.
        let n = ms_to_samples(self.p.v(GLIDE), self.sr).max(1.0);
        self.glide_coef = 1.0 - (0.01f32.ln() / n).exp();
    }

    fn hold(&mut self, note: u8) {
        // Each overlapping note-on owns a note-off, including repeated pitches.
        if self.held_len == HELD {
            self.held.copy_within(1.., 0);
            self.held_len -= 1;
        }
        self.held[self.held_len] = note;
        self.held_len += 1;
    }

    fn release_key(&mut self, note: u8) {
        if let Some(i) = self.held[..self.held_len].iter().position(|&n| n == note) {
            self.held.copy_within(i + 1..self.held_len, i);
            self.held_len -= 1;
        }
    }

    fn note_on_now(&mut self, note: u8, velocity: u8) {
        if velocity == 0 {
            self.note_off_now(note);
            return;
        }
        let legato = self.gate && self.amp > SILENT;
        self.hold(note);
        let key = f32::from(note) + self.p.v(TUNE);
        self.target = key;
        let sens = self.p.v(VELOCITY) / 100.0;
        let vel = f32::from(velocity.min(127)) / 127.0;
        if legato {
            // Slide: keep the envelope, glide the pitch.
            return;
        }
        self.note = key;
        self.phase = 0.0;
        self.amp = 1.0;
        self.vel = 1.0 - sens + sens * vel;
        self.amp_coef = decay60(self.p.v(DECAY), self.sr);
        self.punch = self.p.v(PUNCH) / 100.0;
        self.punch_coef = decay60(self.p.v(PUNCH_TIME), self.sr);
        self.gate = true;
    }

    fn note_off_now(&mut self, note: u8) {
        self.release_key(note);
        match self.held[..self.held_len].last() {
            // Another key is still down: glide back to it.
            Some(&n) => self.target = f32::from(n) + self.p.v(TUNE),
            None => {
                self.gate = false;
                self.amp_coef = self.amp_coef.min(decay60(self.p.v(RELEASE), self.sr));
            }
        }
    }

    fn apply(&mut self, kind: EventKind) {
        match kind {
            EventKind::On(n, v) => self.note_on_now(n, v),
            EventKind::Off(n) => self.note_off_now(n),
            EventKind::AllOff => {
                self.held_len = 0;
                self.gate = false;
                self.amp_coef = self.amp_coef.min(decay60(20.0, self.sr));
            }
            EventKind::Sustain(_) | EventKind::Bend(_) | EventKind::ResetControllers => {}
        }
    }

    #[inline]
    fn render(&mut self) -> f32 {
        if self.amp < SILENT {
            self.amp = 0.0;
            return 0.0;
        }
        self.note += (self.target - self.note) * self.glide_coef;
        let f = hz(self.note + self.punch * PUNCH_SEMIS);
        self.punch *= self.punch_coef;
        self.phase += f / self.sr;
        self.phase -= self.phase.floor();
        let raw = (self.phase * TAU).sin() * self.amp * self.vel;
        self.amp *= self.amp_coef;
        let drive = 1.0 + self.p.v(DRIVE) / 100.0 * 7.0;
        (raw * drive).tanh() / drive.tanh()
    }
}

impl Plugin for Bass808 {
    param_plumbing!(BASS808_INFO);

    fn prepare(&mut self, sample_rate: f32, _max_block: usize, channels: usize) {
        self.sr = sane_sr(sample_rate);
        self.ch = sane_channels(channels);
        self.level.set_time(20.0, self.sr);
        self.update();
        self.reset();
    }

    fn reset(&mut self) {
        self.amp = 0.0;
        self.gate = false;
        self.held_len = 0;
        self.events.clear();
        self.level.snap();
    }

    fn process(&mut self, io: &mut [Vec<f32>], frames: usize) {
        let ch = self.ch.min(io.len());
        let frames = frames_in(io, frames, ch);
        let mut evs = [(0usize, EventKind::AllOff); MAX_EVENTS];
        let count = {
            let sorted = self.events.sorted();
            for (d, s) in evs.iter_mut().zip(sorted) {
                *d = (s.offset, s.kind);
            }
            sorted.len().min(MAX_EVENTS)
        };
        self.events.clear();
        let mut next = 0;
        for n in 0..frames {
            while next < count {
                let Some(&(off, kind)) = evs.get(next) else { break };
                if off > n && n + 1 < frames {
                    break;
                }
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
        for &(_, kind) in evs.iter().take(count).skip(next) {
            self.apply(kind);
        }
    }

    fn tail_samples(&self) -> usize {
        ms_to_samples(self.p.v(DECAY).max(self.p.v(RELEASE)), self.sr) as usize
    }

    fn note_on(&mut self, offset: usize, note: u8, velocity: u8) {
        self.events.push(offset, EventKind::On(note, velocity));
    }

    fn note_off(&mut self, offset: usize, note: u8) {
        self.events.push(offset, EventKind::Off(note));
    }

    fn all_notes_off(&mut self) {
        self.events.push(0, EventKind::AllOff);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(b: &mut Bass808, frames: usize) -> Vec<f32> {
        let mut io = vec![vec![0.0; frames]];
        b.process(&mut io, frames);
        io.remove(0)
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    /// Zero crossings per second over `x`: twice the frequency for a sine.
    fn crossings_hz(x: &[f32], sr: f32) -> f32 {
        let n = x.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count();
        n as f32 / 2.0 / (x.len() as f32 / sr)
    }

    fn prepared() -> Bass808 {
        let mut b = Bass808::new();
        b.prepare(48_000.0, 4800, 1);
        b.set_param("punch", 0.0);
        b.set_param("drive", 0.0);
        b
    }

    #[test]
    fn plays_the_note_pitch_and_stays_in_range() {
        let mut b = prepared();
        b.note_on(0, 45, 127); // A2 = 110 Hz
        let _ = run(&mut b, 4800);
        let x = run(&mut b, 24_000);
        assert!(peak(&x) > 0.1 && peak(&x) <= 1.0001, "peak {}", peak(&x));
        let f = crossings_hz(&x, 48_000.0);
        assert!((f - 110.0).abs() < 3.0, "{f} Hz");
    }

    #[test]
    fn release_silences_it() {
        let mut b = prepared();
        b.note_on(0, 36, 100);
        let _ = run(&mut b, 2400);
        b.note_off(0, 36);
        let _ = run(&mut b, 48_000);
        assert!(peak(&run(&mut b, 480)) < 1e-4);
    }

    #[test]
    fn an_overlapping_note_glides_without_retriggering() {
        let mut b = prepared();
        b.set_param("glide", 20.0);
        b.note_on(0, 36, 100);
        let before = run(&mut b, 4800);
        // Held, then a new key: no restart of the envelope (the level keeps falling).
        b.note_on(0, 48, 100);
        let after = run(&mut b, 24_000);
        assert!(peak(&after[..480]) <= peak(&before[before.len() - 480..]) * 1.05);
        let f = crossings_hz(&after[9600..], 48_000.0);
        assert!((f - hz(48.0)).abs() < 3.0, "glided to {f} Hz");
    }

    #[test]
    fn overlapping_repeated_key_holds_until_both_notes_end() {
        let mut b = prepared();
        b.note_on(0, 36, 127);
        b.note_on(240, 36, 110);
        b.note_off(480, 36);
        let x = run(&mut b, 6400);
        assert!(peak(&x[5000..]) > 0.1);
        b.note_off(0, 36);
        let x = run(&mut b, 9600);
        assert!(peak(&x[9000..]) < 1e-4);
    }

    #[test]
    fn punch_starts_above_the_note() {
        // Measure the initial half-cycle from the phase reset. At C2 a
        // half-cycle count in a short fixed window rounds away most of the sweep.
        let periods = |punch| {
            let mut b = prepared();
            b.set_param("punch", punch);
            b.note_on(0, 36, 127);
            let x = run(&mut b, 9600);
            let crossings: Vec<_> = x.windows(2).enumerate().filter(|(_, w)| w[0] > 0.0 && w[1] <= 0.0).map(|(i, _)| i).collect();
            let last = crossings.len() - 1;
            (crossings[0] + 1, crossings[last] - crossings[last - 1])
        };
        let plain = periods(0.0);
        let punched = periods(100.0);
        assert!(punched.0 < plain.0 * 3 / 4, "{punched:?} vs {plain:?}");
        assert!(punched.1.abs_diff(plain.1) <= 2);
    }
}
