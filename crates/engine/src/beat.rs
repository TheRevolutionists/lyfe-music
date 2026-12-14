//! Beat mode: the pattern-first way of making music (a channel rack, step patterns and a playlist of
//! pattern clips), layered on the multitrack session.
//!
//! Every channel in the rack drives one Instrument track (Drum Synth, Sampler or Synth), so the
//! mixer, plugins, bounce, export and save all work on beats unchanged. The pattern data itself
//! ([`Beat`]) is kept inside the session as JSON on one hidden track ([`STORE_TRACK`]), which puts it
//! in every Undo snapshot and every saved file without a format change.
//!
//! After each change, [`compile`] rewrites the managed MIDI clips (named with [`CLIP_MARK`]) on the
//! channel tracks from the patterns: the whole song in Song mode, or the current pattern on a loop
//! in Pattern mode. Those clips are derived data: edit the patterns, not the clips.

use serde::{Deserialize, Serialize};
use soundcraft_midi::{Note, Sequence};
use soundcraft_model::{ChannelFormat, Clip, ClipContent, Insert, Session, TrackId, TrackKind};
use soundcraft_time::{BarBeat, Range, Samples, TICKS_PER_QUARTER};
use std::collections::BTreeMap;

/// The hidden track whose comments hold the [`Beat`] as JSON.
pub const STORE_TRACK: &str = "Lyfe Beat Data";
/// Name prefix of the MIDI clips [`compile`] writes; any clip with it on a channel track is rewritten.
pub const CLIP_MARK: &str = "\u{25A6} ";
/// Ticks in one step (a sixteenth note).
pub const STEP_TICKS: i64 = TICKS_PER_QUARTER / 4;
/// Steps in one 4/4 bar.
pub const STEPS_PER_BAR: u16 = 16;
/// Most steps a pattern can have (eight bars of sixteenths).
pub const MAX_STEPS: u16 = 128;
/// Ticks in one 4/4 bar.
pub const BAR_TICKS: u32 = STEP_TICKS as u32 * STEPS_PER_BAR as u32;
/// Furthest a piano-roll note may reach (999 bars).
pub const MAX_NOTE_TICKS: u32 = BAR_TICKS * 999;
/// Most playlist lanes.
pub const MAX_LANES: u16 = 128;
/// The data format of [`Beat`]; raise it when a change needs a migration.
pub const VERSION: u32 = 1;

/// Pattern colours (calm, readable on dark).
pub const PATTERN_COLORS: [[u8; 3]; 12] = [
    // Lyfe blue and pink first.
    [92, 152, 230],
    [236, 124, 174],
    [45, 190, 170],
    [92, 196, 104],
    [214, 186, 64],
    [240, 140, 60],
    [232, 84, 110],
    [196, 96, 208],
    [120, 120, 220],
    [60, 160, 200],
    [170, 200, 80],
    [220, 110, 80],
];

/// What makes a channel's sound.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Sound {
    /// One voice of the built-in Drum Synth, by its General-MIDI-style note (36 kick, 38 snare,
    /// 39 clap, 42 closed hat, 46 open hat, 45/48/50 toms, 49 crash, 51 ride).
    Drum {
        note: u8,
    },
    /// The built-in Sampler playing an imported sample one-shot. The sample lives on the track's
    /// Sampler insert.
    Sample,
    /// The built-in subtractive synth, playing `root` plus each step's pitch offset.
    Synth {
        root: u8,
    },
    Bass808,
    /// Lyfe Keys, an acoustic model: 0 grand piano, 1 lofi piano, 2 violin, 3 nylon guitar.
    Keys {
        model: u8,
    },
    /// A recorded instrument (`lyfe_inst_<name>`). With `note`, one fixed key of it, like one
    /// piece of the acoustic drum kit; without, played from middle C like any pitched sound.
    Instrument {
        id: String,
        #[serde(default)]
        note: Option<u8>,
    },
}

impl Sound {
    pub fn plugin(&self) -> &'static str {
        match self {
            Sound::Drum { .. } => "drum_synth",
            Sound::Sample => "sampler",
            Sound::Bass808 => "bass_808",
            Sound::Synth { .. } => "subtractive_synth",
            Sound::Keys { .. } => "lyfe_keys",
            Sound::Instrument { id, .. } => soundcraft_dsp::plugin_info(id).map_or("sampler", |i| i.id),
        }
    }

    /// The MIDI note a step with pitch offset `pitch` plays.
    pub fn note(&self, pitch: i8) -> u8 {
        let base = match self {
            Sound::Drum { note } => return *note,
            Sound::Sample => 60,
            Sound::Bass808 => 36,
            Sound::Synth { root } => *root,
            Sound::Keys { .. } => 60,
            Sound::Instrument { note: Some(n), .. } => return *n,
            // Basses start where a bass plays.
            Sound::Instrument { id, .. } if matches!(id.as_str(), "lyfe_inst_bass_guitar" | "lyfe_inst_upright_bass") => 36,
            Sound::Instrument { .. } => 60,
        };
        (i16::from(base) + i16::from(pitch)).clamp(0, 127) as u8
    }

    /// Whether steps change pitch (Drum Synth voices are fixed by their note).
    pub fn pitched(&self) -> bool {
        !matches!(self, Sound::Drum { .. } | Sound::Instrument { note: Some(_), .. })
    }
}

/// One row of the channel rack.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Channel {
    pub id: u64,
    pub name: String,
    pub sound: Sound,
    /// The Instrument track this channel plays on; made by [`compile`] when missing.
    #[serde(default)]
    pub track: Option<u64>,
}

/// One cell of the step sequencer.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub on: bool,
    /// Note-on velocity 1..=127.
    pub vel: u8,
    /// Semitones from the channel's root (pitched sounds only).
    #[serde(default)]
    pub pitch: i8,
    /// Gate length in ticks; zero preserves the original short step.
    #[serde(default)]
    pub length: u32,
    #[serde(default)]
    pub slide: bool,
}

impl Default for Step {
    fn default() -> Self {
        Step { on: false, vel: 100, pitch: 0, length: 0, slide: false }
    }
}

/// A note drawn in the piano roll (pitched channels).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PNote {
    /// Start, in ticks from the pattern's start.
    pub start: u32,
    /// Length in ticks (> 0).
    pub len: u32,
    /// MIDI key 0..=127.
    pub key: u8,
    /// Velocity 1..=127.
    pub vel: u8,
    #[serde(default)]
    pub slide: bool,
}

/// A pattern: every channel's steps for a few bars.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Pattern {
    pub id: u64,
    pub name: String,
    pub color: [u8; 3],
    /// Length in steps (sixteenths), 1..=[`MAX_STEPS`].
    pub steps: u16,
    /// Each channel's steps, by channel id. A missing row is all off.
    #[serde(default)]
    pub rows: BTreeMap<u64, Vec<Step>>,
    /// Each pitched channel's piano-roll notes, by channel id.
    #[serde(default)]
    pub notes: BTreeMap<u64, Vec<PNote>>,
    /// The channels this pattern is for, when it was started from one instrument: the rack then
    /// shows only these (and any other that plays in it). `None` shows every channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only: Option<Vec<u64>>,
}

impl Pattern {
    /// Whether the rack shows `channel` while this pattern is open.
    pub fn shows(&self, channel: u64) -> bool {
        self.only.as_ref().is_none_or(|o| o.contains(&channel)) || self.plays(channel)
    }

    /// Keep `channel` in view when the pattern shows only some.
    pub fn include(&mut self, channel: u64) {
        if let Some(only) = &mut self.only
            && !only.contains(&channel)
        {
            only.push(channel);
        }
    }

    /// Whole bars the pattern spans (a partial bar counts as one).
    pub fn bars(&self) -> u32 {
        self.length_ticks().div_ceil(BAR_TICKS).max(1)
    }

    pub fn step(&self, channel: u64, i: usize) -> Step {
        self.rows.get(&channel).and_then(|r| r.get(i)).copied().unwrap_or_default()
    }

    /// The row for `channel`, grown to the pattern's length.
    pub fn row_mut(&mut self, channel: u64) -> &mut Vec<Step> {
        let n = usize::from(self.steps);
        let row = self.rows.entry(channel).or_default();
        if row.len() < n {
            row.resize(n, Step::default());
        }
        row
    }

    pub fn is_empty(&self) -> bool {
        self.rows.values().all(|r| r.iter().take(usize::from(self.steps)).all(|s| !s.on)) && self.notes.values().all(Vec::is_empty)
    }

    /// The pattern's length in ticks.
    pub fn ticks(&self) -> u32 {
        u32::from(self.steps) * STEP_TICKS as u32
    }

    /// The pattern's full length: its steps, or further, to the end of the bar where its last
    /// piano-roll note ends. Drawing past the end makes the pattern longer, as in FL Studio.
    pub fn length_ticks(&self) -> u32 {
        let notes = self.notes.values().flatten().map(|n| n.start.saturating_add(n.len)).max().unwrap_or(0);
        self.ticks().max(notes.div_ceil(BAR_TICKS) * BAR_TICKS)
    }

    /// Whether `channel` has anything to play in this pattern.
    pub fn plays(&self, channel: u64) -> bool {
        self.rows.get(&channel).is_some_and(|r| r.iter().take(usize::from(self.steps)).any(|s| s.on))
            || self.notes.get(&channel).is_some_and(|n| !n.is_empty())
    }
}

/// A pattern clip in the playlist.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Placement {
    pub id: u64,
    pub pattern: u64,
    /// Playlist lane, from 0 at the top.
    pub lane: u16,
    /// First bar, from 0.
    pub bar: u32,
}

/// Everything Beat mode knows about a session.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Beat {
    pub version: u32,
    pub channels: Vec<Channel>,
    pub patterns: Vec<Pattern>,
    pub placements: Vec<Placement>,
    /// The pattern being edited (and looped in Pattern mode).
    pub current: u64,
    /// Song mode plays the playlist; Pattern mode loops the current pattern.
    pub song_mode: bool,
    /// Swing, 0..=1: how far every second sixteenth is pushed late (1 = a full triplet feel).
    #[serde(default)]
    pub swing: f32,
    pub next_id: u64,
}

impl Default for Beat {
    fn default() -> Self {
        Beat {
            version: VERSION,
            channels: Vec::new(),
            patterns: Vec::new(),
            placements: Vec::new(),
            current: 0,
            song_mode: false,
            swing: 0.0,
            next_id: 1,
        }
    }
}

impl Beat {
    pub fn new_id(&mut self) -> u64 {
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        id
    }

    pub fn pattern(&self, id: u64) -> Option<&Pattern> {
        self.patterns.iter().find(|p| p.id == id)
    }

    pub fn pattern_mut(&mut self, id: u64) -> Option<&mut Pattern> {
        self.patterns.iter_mut().find(|p| p.id == id)
    }

    pub fn channel(&self, id: u64) -> Option<&Channel> {
        self.channels.iter().find(|c| c.id == id)
    }

    /// The current pattern, made if there is none.
    pub fn current_mut(&mut self) -> &mut Pattern {
        if self.pattern(self.current).is_none() {
            let id = self.add_pattern(None);
            self.current = id;
        }
        let cur = self.current;
        // Just ensured above.
        match self.patterns.iter().position(|p| p.id == cur) {
            Some(i) => &mut self.patterns[i],
            None => unreachable_pattern(&mut self.patterns),
        }
    }

    /// Add a pattern (a copy of `from`, or an empty bar) after the others; returns its id.
    pub fn add_pattern(&mut self, from: Option<u64>) -> u64 {
        let id = self.new_id();
        let n = self.patterns.len();
        let color = PATTERN_COLORS[n % PATTERN_COLORS.len()];
        let name = format!("Pattern {}", n + 1);
        let p = match from.and_then(|f| self.pattern(f)).cloned() {
            Some(mut p) => {
                p.id = id;
                p.name = format!("{} copy", p.name);
                p.color = color;
                p
            }
            None => Pattern { id, name, color, steps: STEPS_PER_BAR, rows: BTreeMap::new(), notes: BTreeMap::new(), only: None },
        };
        self.patterns.push(p);
        id
    }

    /// Remove a pattern and its clips; keeps at least one pattern.
    pub fn remove_pattern(&mut self, id: u64) {
        if self.patterns.len() <= 1 {
            return;
        }
        self.patterns.retain(|p| p.id != id);
        self.placements.retain(|p| p.pattern != id);
        if self.current == id {
            self.current = self.patterns.first().map(|p| p.id).unwrap_or(0);
        }
    }

    pub fn toggle_step(&mut self, pattern: u64, channel: u64, i: usize) {
        if let Some(p) = self.pattern_mut(pattern)
            && i < usize::from(p.steps)
        {
            let s = &mut p.row_mut(channel)[i];
            s.on = !s.on;
        }
    }

    pub fn set_step(&mut self, pattern: u64, channel: u64, i: usize, step: Step) {
        if let Some(p) = self.pattern_mut(pattern)
            && i < usize::from(p.steps)
        {
            p.row_mut(channel)[i] = Step { vel: step.vel.clamp(1, 127), ..step };
        }
    }

    /// Turn on every `every`th step of a channel (and clear the rest), FL-style "fill each N steps".
    pub fn fill(&mut self, pattern: u64, channel: u64, every: usize) {
        if let Some(p) = self.pattern_mut(pattern) {
            let every = every.max(1);
            for (i, s) in p.row_mut(channel).iter_mut().enumerate() {
                s.on = i % every == 0;
            }
        }
    }

    pub fn clear_row(&mut self, pattern: u64, channel: u64) {
        if let Some(p) = self.pattern_mut(pattern) {
            p.rows.remove(&channel);
        }
    }

    /// Rotate a channel's steps by `by` (positive = later).
    pub fn shift_row(&mut self, pattern: u64, channel: u64, by: i32) {
        if let Some(p) = self.pattern_mut(pattern) {
            let row = p.row_mut(channel);
            let n = row.len();
            if n > 0 {
                let k = by.rem_euclid(n as i32) as usize;
                row.rotate_right(k);
            }
        }
    }

    /// Set a pattern's length in steps, keeping the steps that still fit.
    pub fn set_steps(&mut self, pattern: u64, steps: u16) {
        if let Some(p) = self.pattern_mut(pattern) {
            p.steps = steps.clamp(1, MAX_STEPS);
            let n = usize::from(p.steps);
            for row in p.rows.values_mut() {
                row.truncate(n);
            }
        }
    }

    /// Add a piano-roll note (the pattern grows to hold it); returns its index.
    pub fn add_note(&mut self, pattern: u64, channel: u64, note: PNote) -> Option<usize> {
        let p = self.pattern_mut(pattern)?;
        let end = MAX_NOTE_TICKS;
        if note.start >= end {
            return None;
        }
        let n = PNote { len: note.len.clamp(1, end - note.start), key: note.key.min(127), vel: note.vel.clamp(1, 127), ..note };
        let v = p.notes.entry(channel).or_default();
        // Drawing over a note of the same key at the same start replaces it.
        v.retain(|x| !(x.key == n.key && x.start == n.start));
        v.push(n);
        v.sort_by_key(|x| (x.start, x.key));
        v.iter().position(|x| *x == n)
    }

    /// Replace the note at `index` (moving or resizing it); the pattern grows to hold it.
    pub fn set_note(&mut self, pattern: u64, channel: u64, index: usize, note: PNote) {
        if let Some(p) = self.pattern_mut(pattern) {
            let end = MAX_NOTE_TICKS;
            if let Some(v) = p.notes.get_mut(&channel)
                && index < v.len()
            {
                let start = note.start.min(end.saturating_sub(1));
                v[index] = PNote { start, len: note.len.clamp(1, end - start), key: note.key.min(127), vel: note.vel.clamp(1, 127), ..note };
            }
        }
    }

    pub fn remove_note(&mut self, pattern: u64, channel: u64, index: usize) {
        if let Some(v) = self.pattern_mut(pattern).and_then(|p| p.notes.get_mut(&channel))
            && index < v.len()
        {
            v.remove(index);
        }
    }

    /// Place `pattern` in the playlist at `lane`/`bar`, replacing any clip it would overlap there.
    pub fn place(&mut self, pattern: u64, lane: u16, bar: u32) -> Option<u64> {
        let bars = self.pattern(pattern)?.bars();
        let lane = lane.min(MAX_LANES - 1);
        let overlaps = |p: &Placement, b: &Beat| {
            let len = b.pattern(p.pattern).map_or(1, Pattern::bars);
            p.lane == lane && p.bar < bar + bars && bar < p.bar + len
        };
        let keep: Vec<Placement> = self.placements.iter().filter(|p| !overlaps(p, self)).cloned().collect();
        self.placements = keep;
        let id = self.new_id();
        self.placements.push(Placement { id, pattern, lane, bar });
        Some(id)
    }

    pub fn move_placement(&mut self, id: u64, lane: u16, bar: u32) {
        if let Some(p) = self.placements.iter_mut().find(|p| p.id == id) {
            p.lane = lane.min(MAX_LANES - 1);
            p.bar = bar;
        }
    }

    pub fn remove_placement(&mut self, id: u64) {
        self.placements.retain(|p| p.id != id);
    }

    /// Bars the song spans (the end of its last pattern clip).
    pub fn song_bars(&self) -> u32 {
        self.placements.iter().map(|p| p.bar + self.pattern(p.pattern).map_or(1, Pattern::bars)).max().unwrap_or(0)
    }

    /// Lanes in use, at least `min`.
    pub fn lanes(&self, min: u16) -> u16 {
        self.placements.iter().map(|p| p.lane + 1).max().unwrap_or(0).max(min)
    }
}

/// `current_mut` makes the pattern it then looks up, so this is only reached if the vector is
/// somehow empty after a push: fall back to a fresh pattern rather than panic.
fn unreachable_pattern(patterns: &mut Vec<Pattern>) -> &mut Pattern {
    if patterns.is_empty() {
        patterns.push(Pattern {
            id: 1,
            name: "Pattern 1".into(),
            color: PATTERN_COLORS[0],
            steps: STEPS_PER_BAR,
            rows: BTreeMap::new(),
            notes: BTreeMap::new(),
            only: None,
        });
    }
    let last = patterns.len() - 1;
    &mut patterns[last]
}

fn store_track(s: &Session) -> Option<&soundcraft_model::Track> {
    s.tracks.iter().find(|t| t.name == STORE_TRACK && t.hidden)
}

/// The session's Beat data, if it has any.
pub fn load(s: &Session) -> Option<Beat> {
    let t = store_track(s)?;
    let b: Beat = serde_json::from_str(&t.comments).ok()?;
    (b.version <= VERSION).then_some(b)
}

/// Put back the beat a session file holds after [`Session::from_json`] read it. The file format
/// cuts track comments to [`soundcraft_model::MAX_COMMENT_CHARS`] when it reads them, and the beat
/// lives in one, so any beat bigger than that came back cut off and unreadable. `text` is the file
/// that was read; the store track's comments are taken from it whole.
pub fn restore_from_file(s: &mut Session, text: &str) {
    let Some(id) = store_track(s).map(|t| t.id) else { return };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else { return };
    let Some(full) = v.get("tracks").and_then(serde_json::Value::as_array).and_then(|tracks| {
        tracks
            .iter()
            .find(|t| {
                t.get("name").and_then(serde_json::Value::as_str) == Some(STORE_TRACK)
                    && t.get("hidden").and_then(serde_json::Value::as_bool) == Some(true)
            })
            .and_then(|t| t.get("comments").and_then(serde_json::Value::as_str))
    }) else {
        return;
    };
    // Only a beat that reads back whole is put in.
    if serde_json::from_str::<Beat>(full).is_ok()
        && let Some(t) = s.track_mut(id)
    {
        t.comments = full.to_string();
    }
}

/// Write `b` into the session (making the hidden store track the first time).
pub fn store(s: &mut Session, b: &Beat) {
    let json = serde_json::to_string(b).unwrap_or_default();
    let id = match store_track(s) {
        Some(t) => t.id,
        None => {
            let id = s.add_track(TrackKind::Midi, ChannelFormat::Mono, Some(STORE_TRACK));
            if let Some(t) = s.track_mut(id) {
                t.hidden = true;
                t.inactive = true;
            }
            id
        }
    };
    if let Some(t) = s.track_mut(id) {
        t.comments = json;
    }
}

/// A built-in instrument insert with every parameter at its default.
fn instrument(plugin: &str) -> Insert {
    let mut i = Insert::new(plugin);
    if let Some(info) = soundcraft_dsp::plugin_info(plugin) {
        for p in info.params {
            i.params.insert(p.id.to_string(), p.default);
        }
    }
    if plugin == "sampler" {
        // One-shot: a drum sample plays to its end however short the step.
        i.params.insert("play_mode".into(), 1.0);
    }
    i
}

/// Point a Lyfe Keys insert at the channel's instrument model.
fn set_model(insert: Option<&mut Insert>, sound: &Sound) {
    if let (Some(i), Sound::Keys { model }) = (insert, sound) {
        i.params.insert("model".into(), f32::from(*model));
    }
}

/// The track for channel `c`, made (or remade, if it was deleted) as needed.
fn channel_track(s: &mut Session, c: &mut Channel, color: [u8; 3]) -> TrackId {
    if let Some(id) = c.track.map(TrackId)
        && s.track(id).is_some()
    {
        if let Some(t) = s.track_mut(id) {
            t.name.clone_from(&c.name);
            if t.instrument.as_ref().is_none_or(|i| i.plugin != c.sound.plugin()) {
                t.instrument = Some(instrument(c.sound.plugin()));
            }
            set_model(t.instrument.as_mut(), &c.sound);
        }
        return id;
    }
    let id = s.add_track(TrackKind::Instrument, ChannelFormat::Stereo, Some(&c.name));
    if let Some(t) = s.track_mut(id) {
        t.instrument = Some(instrument(c.sound.plugin()));
        set_model(t.instrument.as_mut(), &c.sound);
        t.color = color;
    }
    c.track = Some(id.0);
    id
}

/// A channel's notes for one pass of `p`, in ticks from the pattern's start.
fn channel_notes(p: &Pattern, c: &Channel, swing: f32) -> Vec<Note> {
    let end = i64::from(p.length_ticks());
    let mut out: Vec<Note> = p
        .notes
        .get(&c.id)
        .map(|v| {
            v.iter()
                .filter(|n| i64::from(n.start) < end)
                .map(|n| Note {
                    pitch: n.key,
                    velocity: n.vel.clamp(1, 127),
                    release_velocity: 64,
                    channel: 0,
                    start: i64::from(n.start),
                    length: i64::from(n.len).clamp(1, end - i64::from(n.start)),
                })
                .collect()
        })
        .unwrap_or_default();
    let row = p.rows.get(&c.id).map(Vec::as_slice).unwrap_or_default();
    let mut slides: Vec<i64> =
        p.notes.get(&c.id).into_iter().flatten().filter(|n| n.slide && i64::from(n.start) < end).map(|n| i64::from(n.start)).collect();
    let push = (f64::from(swing.clamp(0.0, 1.0)) * STEP_TICKS as f64 / 3.0).round() as i64;
    out.extend(row.iter().take(usize::from(p.steps)).enumerate().filter(|(_, s)| s.on).map(|(i, s)| {
        let start = i as i64 * STEP_TICKS + if i % 2 == 1 { push } else { 0 };
        if s.slide {
            slides.push(start);
        }
        let gate = if s.length == 0 { STEP_TICKS - 10 } else { i64::from(s.length) };
        Note {
            pitch: c.sound.note(s.pitch),
            velocity: s.vel.clamp(1, 127),
            release_velocity: 64,
            channel: 0,
            start,
            length: gate.min(end - start).max(1),
        }
    }));
    if matches!(c.sound, Sound::Bass808) {
        out.sort_by_key(|n| n.start);
        for start in slides {
            let index = out.partition_point(|n| n.start < start);
            if let Some(prev) = index.checked_sub(1).and_then(|i| out.get_mut(i)) {
                // A short overlap leaves both keys held when the destination starts.
                prev.length = start - prev.start + 1;
            }
        }
    }
    out
}

fn bar_start(s: &Session, bar: u32) -> Samples {
    s.tempo.samples_at_bar_beat(BarBeat { bar: i64::from(bar) + 1, beat: 1, tick: 0 }, s.sample_rate)
}

/// Where song tick `tick` (in [`STEP_TICKS`] units, from the start of bar 1) falls on the timeline.
pub fn tick_position(s: &Session, tick: i64) -> Samples {
    let tick = tick.max(0);
    let bar = tick / i64::from(BAR_TICKS);
    let in_bar = tick % i64::from(BAR_TICKS);
    s.tempo.samples_at_bar_beat(BarBeat { bar: bar + 1, beat: in_bar / TICKS_PER_QUARTER + 1, tick: in_bar % TICKS_PER_QUARTER }, s.sample_rate)
}

/// The timeline range of `bars` bars from `bar`.
pub fn bar_range(s: &Session, bar: u32, bars: u32) -> Range {
    Range::new(bar_start(s, bar), bar_start(s, bar + bars))
}

/// Make the channel tracks match `b` and rewrite the managed clips: the song in Song mode, the
/// current pattern on bar 1 (looped) in Pattern mode. Updates `b` with any tracks it made.
pub fn compile(s: &mut Session, b: &mut Beat) {
    // Tracks for every channel, in rack order, coloured like the rack.
    let mut tracks = Vec::with_capacity(b.channels.len());
    for (i, c) in b.channels.iter_mut().enumerate() {
        let color = soundcraft_model::TRACK_COLORS[i % soundcraft_model::TRACK_COLORS.len()];
        tracks.push(channel_track(s, c, color));
    }
    // Drop the clips the last compile wrote, on every track (a deleted channel's track keeps its
    // mix but no longer plays the patterns).
    for t in &mut s.tracks {
        for pl in &mut t.playlists {
            pl.clips.retain(|c| !c.name.starts_with(CLIP_MARK));
        }
    }
    let swing = b.swing;
    let runs: Vec<(u64, u32)> = if b.song_mode { b.placements.iter().map(|p| (p.pattern, p.bar)).collect() } else { vec![(b.current, 0)] };
    for (pattern, bar) in runs {
        let Some(p) = b.pattern(pattern) else { continue };
        let range = bar_range(s, bar, p.bars());
        for (c, &t) in b.channels.iter().zip(&tracks) {
            let notes = channel_notes(p, c, swing);
            if notes.is_empty() {
                continue;
            }
            let mut seq = Sequence { notes, ..Sequence::default() };
            seq.sort();
            let cid = s.new_clip_id();
            let mut clip = Clip::midi(cid, format!("{CLIP_MARK}{}", p.name), range.start, range.len(), seq);
            clip.color = Some(p.color);
            clip.edit_locked = true;
            crate::edit::place_clip(s, t, clip);
        }
    }
    // Pattern mode loops the pattern; Song mode plays from the playlist start.
    if b.song_mode {
        s.edit.loop_playback = false;
        let end = bar_start(s, b.song_bars());
        let at = if s.edit.selection.start < end { s.edit.selection.start } else { 0 };
        s.edit.selection = Range::point(at);
    } else if let Some(p) = b.pattern(b.current) {
        s.edit.loop_playback = true;
        s.edit.selection = bar_range(s, 0, p.bars());
    }
}

/// Starter channels: a kit on the Drum Synth and a bass on the synth.
pub fn starter_channels(b: &mut Beat) {
    for (name, sound) in [
        ("Kick", Sound::Drum { note: 36 }),
        ("Clap", Sound::Drum { note: 39 }),
        ("Snare", Sound::Drum { note: 38 }),
        ("Hat", Sound::Drum { note: 42 }),
        ("Open Hat", Sound::Drum { note: 46 }),
        ("Bass", Sound::Synth { root: 36 }),
    ] {
        let id = b.new_id();
        b.channels.push(Channel { id, name: name.into(), sound, track: None });
    }
}

/// A playable first beat: the starter kit, one pattern with a groove, placed in the playlist.
pub fn starter() -> Beat {
    let mut b = Beat::default();
    starter_channels(&mut b);
    let ids: Vec<u64> = b.channels.iter().map(|c| c.id).collect();
    let p = b.add_pattern(None);
    b.current = p;
    let on = |pat: &mut Pattern, ch: u64, steps: &[usize], vel: u8| {
        for &i in steps {
            pat.row_mut(ch)[i] = Step { on: true, vel, pitch: 0, ..Step::default() };
        }
    };
    if let Some(pat) = b.pattern_mut(p) {
        on(pat, ids[0], &[0, 7, 10], 115);
        on(pat, ids[1], &[4, 12], 105);
        on(pat, ids[3], &[0, 2, 4, 6, 8, 10, 12, 14], 80);
        on(pat, ids[4], &[14], 70);
        // Bass follows the kick: root, then up a fifth, then the octave.
        for (i, pitch) in [(0usize, 0i8), (7, 0), (10, 7), (14, 12)] {
            pat.row_mut(ids[5])[i] = Step { on: true, vel: 100, pitch, ..Step::default() };
        }
    }
    b.place(p, 0, 0);
    b.place(p, 0, 1);
    b
}

/// Genre starters: (name, tempo, description).
pub const TEMPLATES: &[(&str, f64, &str)] = &[
    ("Trap", 140.0, "Half-time snare, rolling hats, a sliding 808-style bass"),
    ("House", 124.0, "Four-on-the-floor kick, off-beat open hats, a pumping bass"),
    ("Boom Bap", 90.0, "Swung kick and snare with a dusty hat groove"),
    ("Lo-fi", 78.0, "Lazy swung drums and a soft bassline"),
    ("Afrobeats", 104.0, "Syncopated kick, rim-style claps and shakers"),
];

/// A ready-to-play beat in the style of `name` (one of [`TEMPLATES`]), and its tempo. Two
/// patterns (a main groove and a variation) placed as an 8-bar loop.
pub fn template(name: &str) -> Option<(Beat, f64)> {
    let &(_, bpm, _) = TEMPLATES.iter().find(|t| t.0 == name)?;
    let mut b = Beat::default();
    starter_channels(&mut b);
    let ids: Vec<u64> = b.channels.iter().map(|c| c.id).collect();
    if name == "Trap" {
        b.channels[5].sound = Sound::Bass808;
        b.channels[5].name = "808 Bass".into();
    }
    let (kick, clap, snare, hat, open, bass) = (ids[0], ids[1], ids[2], ids[3], ids[4], ids[5]);
    // (channel, steps, velocity) for the main groove; the variation adds a fill.
    type Hits = Vec<(u64, Vec<usize>, u8)>;
    let (main, bass_line, swing): (Hits, Vec<(usize, i8)>, f32) = match name {
        "Trap" => (
            vec![(kick, vec![0, 7, 10], 120), (snare, vec![8], 110), (clap, vec![8], 90), (hat, (0..16).collect(), 70), (open, vec![14], 60)],
            vec![(0, 0), (7, 0), (10, 3), (14, -2)],
            0.0,
        ),
        "House" => (
            vec![(kick, vec![0, 4, 8, 12], 120), (clap, vec![4, 12], 100), (hat, vec![0, 4, 8, 12], 55), (open, vec![2, 6, 10, 14], 85)],
            vec![(2, 0), (6, 0), (10, 0), (14, 12)],
            0.1,
        ),
        "Boom Bap" => (
            vec![(kick, vec![0, 3, 10], 118), (snare, vec![4, 12], 110), (hat, vec![0, 2, 4, 6, 8, 10, 12, 14], 75)],
            vec![(0, 0), (3, 0), (10, 5)],
            0.55,
        ),
        "Lo-fi" => (
            vec![(kick, vec![0, 9], 105), (snare, vec![4, 12], 90), (hat, vec![0, 2, 4, 6, 8, 10, 12, 14], 60)],
            vec![(0, 0), (6, 3), (9, 5), (12, 7)],
            0.65,
        ),
        _ => (
            vec![(kick, vec![0, 3, 8, 11], 115), (clap, vec![4, 12], 95), (snare, vec![7, 15], 70), (hat, vec![0, 2, 3, 6, 8, 10, 11, 14], 70)],
            vec![(0, 0), (3, 0), (8, 5), (11, 7)],
            0.25,
        ),
    };
    let a = b.add_pattern(None);
    if let Some(p) = b.pattern_mut(a) {
        p.name = "Main".into();
        for (ch, steps, vel) in &main {
            for &i in steps {
                p.row_mut(*ch)[i] = Step { on: true, vel: *vel, pitch: 0, ..Step::default() };
            }
        }
        for &(i, pitch) in &bass_line {
            p.row_mut(bass)[i] = Step { on: true, vel: 100, pitch, slide: name == "Trap" && i == 10, ..Step::default() };
        }
    }
    let v = b.add_pattern(Some(a));
    if let Some(p) = b.pattern_mut(v) {
        p.name = "Fill".into();
        // A snare/clap roll over the last beat.
        for i in [12, 13, 14, 15] {
            p.row_mut(snare)[i] = Step { on: true, vel: 70 + (i as u8 - 12) * 15, pitch: 0, ..Step::default() };
        }
    }
    for bar in 0..8 {
        b.place(if bar % 4 == 3 { v } else { a }, 0, bar);
    }
    b.current = a;
    b.swing = swing;
    Some((b, bpm))
}

/// Apply `f` to the session's Beat (starting one if needed), store it and recompile.
pub fn edit(s: &mut Session, f: impl FnOnce(&mut Beat)) {
    let mut b = load(s).unwrap_or_else(starter);
    f(&mut b);
    compile(s, &mut b);
    store(s, &b);
}

/// Whether a session already holds a beat.
pub fn has_beat(s: &Session) -> bool {
    store_track(s).is_some()
}

/// Whether a session is empty enough for a starter beat (no tracks besides master).
pub fn is_blank(s: &Session) -> bool {
    s.tracks.iter().all(|t| t.kind == TrackKind::Master)
}

/// Clips [`compile`] manages on `track`.
pub fn managed_clips(s: &Session, track: TrackId) -> Vec<&Clip> {
    s.track(track).map(|t| t.playlists.iter().flat_map(|p| p.clips.iter()).filter(|c| c.name.starts_with(CLIP_MARK)).collect()).unwrap_or_default()
}

/// The MIDI notes a managed clip carries (for tests and the inspector).
pub fn clip_notes(c: &Clip) -> &[Note] {
    match &c.content {
        ClipContent::Midi { sequence } => &sequence.notes,
        _ => &[],
    }
}

#[cfg(test)]
#[path = "beat_tests.rs"]
mod tests;
