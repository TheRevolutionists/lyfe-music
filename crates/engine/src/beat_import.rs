//! Bringing other music into a [`Beat`]: Standard MIDI files and FL Studio projects (`.flp`).
//!
//! Nothing here plays the original plugins: each instrument becomes the channel-rack sound that
//! comes closest (by its name and its plugin's), samples load when their files can be found, and
//! the notes, patterns and playlist come across as they are.

use crate::beat::{self, Beat, Channel, PNote, Sound, Step};
use std::collections::BTreeMap;

/// Most FL Studio events read from one project; real projects have tens of thousands.
const MAX_FLP_EVENTS: usize = 2_000_000;

/// What an import made.
#[derive(Debug, Default)]
pub struct Imported {
    pub beat: Beat,
    /// The project's tempo, when it has one.
    pub bpm: Option<f64>,
    /// Audio files to load into channels' samplers: (channel id, absolute path).
    pub samples: Vec<(u64, String)>,
    /// Sample files the project names that couldn't be found.
    pub missing: Vec<String>,
}

fn inst(id: &str) -> Sound {
    Sound::Instrument { id: format!("{}{id}", soundcraft_dsp::plugins::sampled::PREFIX), note: None }
}

fn kit(note: u8) -> Sound {
    Sound::Instrument { id: format!("{}drum_kit", soundcraft_dsp::plugins::sampled::PREFIX), note: Some(note) }
}

/// The channel-rack sound closest to an instrument called `name` (made with plugin `plugin`).
pub fn guess_sound(name: &str, plugin: &str) -> Sound {
    let t = format!(" {name} {plugin} ").to_lowercase().replace(['_', '-', '.'], " ");
    let has = |words: &[&str]| words.iter().any(|w| t.contains(w));
    // Drums first: "Kick" in a sample name means a kick whatever the plugin.
    if has(&["808"]) {
        return Sound::Bass808;
    }
    if has(&["kick", " bd ", " kck", "bassdrum", "bass drum"]) {
        return Sound::Drum { note: 36 };
    }
    if has(&["snare", " snr", " sd "]) {
        return Sound::Drum { note: 38 };
    }
    if has(&["clap", " clp", "snap"]) {
        return Sound::Drum { note: 39 };
    }
    if has(&["open hat", "openhat", " oh ", "ohat", "open hh"]) {
        return Sound::Drum { note: 46 };
    }
    if has(&["hat", " hh", "hihat"]) {
        return Sound::Drum { note: 42 };
    }
    if has(&["crash", "cymbal", "splash"]) {
        return Sound::Drum { note: 49 };
    }
    if has(&["ride"]) {
        return Sound::Drum { note: 51 };
    }
    if has(&["tom"]) && !has(&["tomb"]) {
        return Sound::Drum { note: 45 };
    }
    for (words, note) in [
        (&["rim"][..], 37),
        (&["shaker", "shake"][..], 70),
        (&["tamb"][..], 54),
        (&["cowbell"][..], 56),
        (&["conga"][..], 62),
        (&["bongo"][..], 60),
        (&["clave", "perc", "wood"][..], 75),
    ] {
        if has(words) {
            return kit(note);
        }
    }
    for (words, id) in [
        (&["rhodes", "epiano", "e piano", "electric piano", "wurli", "keys"][..], "electric_piano"),
        (&["piano", "pno"][..], "grand_piano"),
        (&["organ"][..], "pipe_organ"),
        (&["harpsi"][..], "harpsichord"),
        (&["clav"][..], "clavinet"),
        (&["pizz"][..], "pizzicato"),
        (&["violin"][..], "violins"),
        (&["viola"][..], "viola"),
        (&["cello"][..], "cello"),
        (&["string", "orch"][..], "violins"),
        (&["harp"][..], "harp"),
        (&["trumpet"][..], "trumpet"),
        (&["trombone"][..], "trombone"),
        (&["tuba"][..], "tuba"),
        (&["horn", "brass"][..], "french_horn"),
        (&["flute"][..], "flute"),
        (&["clarinet"][..], "clarinet"),
        (&["oboe"][..], "oboe"),
        (&["bassoon"][..], "bassoon"),
        (&["sax"][..], "tenor_sax"),
        (&["harmonica"][..], "harmonica"),
        (&["marimba"][..], "marimba"),
        (&["vibra"][..], "vibraphone"),
        (&["xylo"][..], "xylophone"),
        (&["glock"][..], "glockenspiel"),
        (&["bell"][..], "tubular_bells"),
        (&["kalimba"][..], "kalimba"),
    ] {
        if has(words) {
            return inst(id);
        }
    }
    if has(&["guitar", "gtr"]) {
        return Sound::Keys { model: 3 };
    }
    if has(&["bass", " sub"]) {
        return Sound::Synth { root: 36 };
    }
    Sound::Synth { root: 48 }
}

/// A note to bring in, in Beat ticks.
#[derive(Clone, Copy, Debug)]
struct InNote {
    start: u32,
    len: u32,
    key: u8,
    vel: u8,
}

/// Write `notes` for channel `cid` (playing `sound`) into pattern `pid`: as steps when they fit
/// the step sequencer (one key on the 1/16 grid, within its longest length), otherwise as
/// piano-roll notes.
fn fill(b: &mut Beat, pid: u64, cid: u64, sound: &Sound, notes: &[InNote]) {
    if notes.is_empty() {
        return;
    }
    let step = beat::STEP_TICKS as u32;
    let base = sound.note(0);
    let one_key = notes.iter().all(|n| n.key == notes[0].key);
    let on_grid = notes.iter().all(|n| n.start % step == 0);
    let last_step = notes.iter().map(|n| n.start / step).max().unwrap_or(0);
    let fits = last_step < u32::from(beat::MAX_STEPS);
    if (one_key || !sound.pitched()) && on_grid && fits {
        let needed = (last_step / 16 + 1) * 16;
        let steps = b.pattern(pid).map_or(16, |p| p.steps);
        if u32::from(steps) < needed {
            b.set_steps(pid, u16::try_from(needed).unwrap_or(beat::MAX_STEPS));
        }
        for n in notes {
            let pitch = if sound.pitched() { (i16::from(n.key) - i16::from(base)).clamp(-48, 48) as i8 } else { 0 };
            b.set_step(pid, cid, (n.start / step) as usize, Step { on: true, vel: n.vel, pitch, ..Default::default() });
        }
    } else {
        let Some(p) = b.pattern_mut(pid) else { return };
        let v = p.notes.entry(cid).or_default();
        for n in notes {
            let key = if sound.pitched() { n.key } else { base };
            v.push(PNote { start: n.start, len: n.len.max(1), key, vel: n.vel.clamp(1, 127), slide: false });
        }
        v.sort_by_key(|n| (n.start, n.key));
    }
}

fn add_channel(b: &mut Beat, name: &str, sound: Sound) -> u64 {
    let id = b.new_id();
    let taken = b.channels.iter().filter(|c| c.name == name || c.name.starts_with(&format!("{name} "))).count();
    let name = if taken == 0 { name.to_string() } else { format!("{name} {}", taken + 1) };
    b.channels.push(Channel { id, name, sound, track: None });
    id
}

// ---------------------------------------------------------------------------------------------
// MIDI

/// General MIDI drum names for the keys of a drum track.
fn gm_drum(key: u8) -> (&'static str, Sound) {
    match key {
        35 | 36 => ("Kick", Sound::Drum { note: 36 }),
        38 | 40 => ("Snare", Sound::Drum { note: 38 }),
        39 => ("Clap", Sound::Drum { note: 39 }),
        42 | 44 => ("Closed Hat", Sound::Drum { note: 42 }),
        46 => ("Open Hat", Sound::Drum { note: 46 }),
        49 | 52 | 55 | 57 => ("Crash", Sound::Drum { note: 49 }),
        51 | 53 | 59 => ("Ride", Sound::Drum { note: 51 }),
        41 | 43 => ("Low Tom", Sound::Drum { note: 41 }),
        45 | 47 => ("Mid Tom", Sound::Drum { note: 45 }),
        48 | 50 => ("High Tom", Sound::Drum { note: 48 }),
        37 => ("Rimshot", kit(37)),
        54 => ("Tambourine", kit(54)),
        56 => ("Cowbell", kit(56)),
        60 | 61 => ("Bongo", kit(key)),
        62..=64 => ("Conga", kit(key)),
        69 | 70 => ("Shaker", kit(70)),
        _ => ("Percussion", kit(75)),
    }
}

/// Add a MIDI file to `b` as one new pattern named `name`, with a channel per instrument (and
/// one per drum on channel 10). Returns the pattern and the file's first tempo.
pub fn midi_into(b: &mut Beat, bytes: &[u8], name: &str) -> Result<(u64, Option<f64>), String> {
    let smf = match soundcraft_midi::read_smf(bytes) {
        Ok(smf) => smf,
        Err(_) => soundcraft_midi::read_smf_lenient(bytes).map_err(|e| format!("Not a MIDI file Lyfe Music can read: {e}"))?.smf,
    };
    let scale = |t: i64| u32::try_from(t.max(0) * soundcraft_time::TICKS_PER_QUARTER / i64::from(soundcraft_midi::PPQ)).unwrap_or(u32::MAX);
    let pid = b.add_pattern(None);
    if let Some(p) = b.pattern_mut(pid) {
        p.name = name.to_string();
    }
    let mut any = false;
    for (ti, tr) in smf.tracks.iter().enumerate() {
        // Melodic notes by MIDI channel; drums (channel 10) by key.
        let mut melodic: BTreeMap<u8, Vec<InNote>> = BTreeMap::new();
        let mut drums: BTreeMap<&'static str, (Sound, Vec<InNote>)> = BTreeMap::new();
        for n in &tr.sequence.notes {
            let note = InNote { start: scale(n.start).min(beat::MAX_NOTE_TICKS - 1), len: scale(n.length).max(1), key: n.pitch, vel: n.velocity };
            if n.channel == 9 {
                let (dname, sound) = gm_drum(n.pitch);
                drums.entry(dname).or_insert_with(|| (sound, Vec::new())).1.push(note);
            } else {
                melodic.entry(n.channel).or_default().push(note);
            }
        }
        let base = if tr.name.trim().is_empty() { format!("MIDI {}", ti + 1) } else { tr.name.trim().to_string() };
        let many = melodic.len() > 1;
        for (ch, notes) in melodic {
            let cname = if many { format!("{base} {}", ch + 1) } else { base.clone() };
            let sound = match guess_sound(&cname, "") {
                // A melodic part named like a drum still needs to play its notes.
                s if !s.pitched() => Sound::Synth { root: 48 },
                s => s,
            };
            let cid = add_channel(b, &cname, sound.clone());
            fill(b, pid, cid, &sound, &notes);
            any = true;
        }
        for (dname, (sound, notes)) in drums {
            let cid = add_channel(b, dname, sound.clone());
            fill(b, pid, cid, &sound, &notes);
            any = true;
        }
    }
    if !any {
        b.remove_pattern(pid);
        return Err("That MIDI file has no notes".to_string());
    }
    b.current = pid;
    Ok((pid, smf.tempos.first().map(|t| t.1)))
}

// ---------------------------------------------------------------------------------------------
// FL Studio

#[derive(Default, Debug)]
struct FlChannel {
    kind: u8,
    name: String,
    plugin: String,
    sample: Option<String>,
}

#[derive(Default, Debug)]
struct FlPattern {
    name: String,
    /// (FL channel index, note).
    notes: Vec<(u16, InNote)>,
}

#[derive(Debug, Clone, Copy)]
struct FlItem {
    position: u32,
    /// Pattern (1-based) or, for audio clips, channel index.
    pattern: Option<u16>,
    channel: Option<u16>,
    length: u32,
    track: u16,
}

/// One FL Studio event: its id and either a number or a block of bytes.
enum Ev<'a> {
    Num(u32),
    Data(&'a [u8]),
}

fn flp_events(data: &[u8]) -> Result<Vec<(u8, Ev<'_>)>, String> {
    let mut out = Vec::new();
    let mut i = 0usize;
    let cut = || "The FL Studio project is cut short".to_string();
    while i < data.len() {
        if out.len() >= MAX_FLP_EVENTS {
            return Err("The FL Studio project is too large".to_string());
        }
        let id = data[i];
        i += 1;
        let ev = match id {
            0..=63 => {
                let v = *data.get(i).ok_or_else(cut)?;
                i += 1;
                Ev::Num(u32::from(v))
            }
            64..=127 => {
                let v = data.get(i..i + 2).ok_or_else(cut)?;
                i += 2;
                Ev::Num(u32::from(u16::from_le_bytes([v[0], v[1]])))
            }
            128..=191 => {
                let v = data.get(i..i + 4).ok_or_else(cut)?;
                i += 4;
                Ev::Num(u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
            }
            _ => {
                let mut len = 0usize;
                let mut shift = 0;
                loop {
                    let byte = *data.get(i).ok_or_else(cut)?;
                    i += 1;
                    len |= usize::from(byte & 0x7f) << shift;
                    shift += 7;
                    if byte < 0x80 || shift > 28 {
                        break;
                    }
                }
                let v = data.get(i..i.checked_add(len).ok_or_else(cut)?).ok_or_else(cut)?;
                i += len;
                Ev::Data(v)
            }
        };
        out.push((id, ev));
    }
    Ok(out)
}

fn flp_text(v: &[u8], utf16: bool) -> String {
    let s = if utf16 && v.len() >= 2 {
        let units: Vec<u16> = v.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(v).into_owned()
    };
    s.trim_end_matches('\0').trim().to_string()
}

fn u16_at(v: &[u8], at: usize) -> u16 {
    v.get(at..at + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(v: &[u8], at: usize) -> u32 {
    v.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// An FL Studio project as read, before it becomes a Beat.
#[derive(Default)]
struct FlProject {
    utf16: bool,
    major: u32,
    ppq: u32,
    bpm: Option<f64>,
    channels: BTreeMap<u16, FlChannel>,
    patterns: BTreeMap<u16, FlPattern>,
    items: Vec<FlItem>,
    cur_chan: Option<u16>,
    cur_pat: Option<u16>,
    arrangements: u32,
}

impl FlProject {
    fn chan(&mut self) -> Option<&mut FlChannel> {
        self.cur_chan.and_then(|c| self.channels.get_mut(&c))
    }

    fn version(&mut self, v: &[u8]) {
        let version = String::from_utf8_lossy(v).trim_end_matches('\0').to_string();
        let mut parts = version.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
        self.major = parts.next().unwrap_or(0);
        let minor = parts.next().unwrap_or(0);
        self.utf16 = self.major > 11 || (self.major == 11 && minor >= 5);
    }

    fn event(&mut self, id: u8, ev: &Ev<'_>) {
        let utf16 = self.utf16;
        match (id, ev) {
            (199, Ev::Data(v)) => self.version(v),
            (156, Ev::Num(v)) => self.bpm = Some(f64::from(*v) / 1000.0),
            (66, Ev::Num(v)) if self.bpm.is_none() => self.bpm = Some(f64::from(*v)),
            (64, Ev::Num(v)) => {
                let idx = *v as u16;
                self.channels.entry(idx).or_default();
                self.cur_chan = Some(idx);
            }
            (65, Ev::Num(v)) => {
                let idx = *v as u16;
                self.patterns.entry(idx).or_default();
                self.cur_pat = Some(idx);
            }
            (99, _) => {
                self.arrangements += 1;
                // Channel names after this belong to the mixer, not the rack.
                self.cur_chan = None;
            }
            (236 | 238, _) => self.cur_chan = None,
            (21, Ev::Num(v)) => {
                if let Some(c) = self.chan() {
                    c.kind = *v as u8;
                }
            }
            (201, Ev::Data(v)) => {
                if let Some(c) = self.chan() {
                    c.plugin = flp_text(v, utf16);
                }
            }
            (203, Ev::Data(v)) => {
                if let Some(c) = self.chan() {
                    c.name = flp_text(v, utf16);
                }
            }
            (196, Ev::Data(v)) => {
                let path = flp_text(v, utf16);
                if let Some(c) = self.chan().filter(|c| c.sample.is_none() && !path.is_empty()) {
                    c.sample = Some(path);
                }
            }
            (193, Ev::Data(v)) => {
                if let Some(p) = self.cur_pat.and_then(|p| self.patterns.get_mut(&p)) {
                    p.name = flp_text(v, utf16);
                }
            }
            (224, Ev::Data(v)) => self.notes(v),
            (233, Ev::Data(v)) if self.arrangements <= 1 => self.playlist(v),
            _ => {}
        }
    }

    fn notes(&mut self, v: &[u8]) {
        let ppq = u64::from(self.ppq.max(1));
        let Some(p) = self.cur_pat.and_then(|p| self.patterns.get_mut(&p)) else { return };
        let scale = |t: u32| u32::try_from(u64::from(t) * soundcraft_time::TICKS_PER_QUARTER as u64 / ppq).unwrap_or(u32::MAX);
        for n in v.as_chunks::<24>().0 {
            let note = InNote {
                start: scale(u32_at(n, 0)).min(beat::MAX_NOTE_TICKS - 1),
                len: scale(u32_at(n, 8)),
                key: (u16_at(n, 12).min(127)) as u8,
                vel: n[21].clamp(1, 127),
            };
            p.notes.push((u16_at(n, 6), note));
        }
    }

    fn playlist(&mut self, v: &[u8]) {
        // Items are 32 bytes before FL 21 and 60 after; every item of a project shares one
        // pattern base, which tells the sizes apart when the length fits both.
        let same_base = |size: usize| v.len().is_multiple_of(size) && v.chunks(size).all(|it| u16_at(it, 4) == u16_at(v, 4));
        let size = if same_base(60) && (self.major >= 21 || !same_base(32)) { 60 } else { 32 };
        // Playlist tracks are counted back from the last: 199 of them before FL 20, 500 since.
        let last = if self.major >= 20 || v.chunks(size).any(|it| u16_at(it, 12) > 198) { 499u16 } else { 198 };
        for it in v.chunks(size).filter(|it| it.len() == size) {
            let base = u16_at(it, 4);
            let index = u16_at(it, 6);
            let (pattern, channel) = if index > base { (Some(index - base), None) } else { (None, Some(index)) };
            self.items.push(FlItem { position: u32_at(it, 0), pattern, channel, length: u32_at(it, 8), track: last.saturating_sub(u16_at(it, 12)) });
        }
    }
}

/// Read an FL Studio project into a Beat. `resolve` turns a sample path as FL saved it (with
/// `%FLStudioFactoryData%` and the like) into a file that exists, if it can.
pub fn read_flp(bytes: &[u8], resolve: &dyn Fn(&str) -> Option<String>) -> Result<Imported, String> {
    let not_flp = || "Not an FL Studio project".to_string();
    if bytes.get(0..4) != Some(b"FLhd") {
        return Err(not_flp());
    }
    let head_len = u32_at(bytes, 4) as usize;
    let data_at = 8 + head_len;
    if bytes.get(data_at..data_at + 4) != Some(b"FLdt") {
        return Err(not_flp());
    }
    let data_len = u32_at(bytes, data_at + 4) as usize;
    let data = bytes.get(data_at + 8..).ok_or_else(not_flp)?;
    let data = &data[..data_len.min(data.len())];
    let mut fl = FlProject { utf16: true, major: 20, ppq: u32::from(u16_at(bytes, 12)).max(1), ..Default::default() };
    for (id, ev) in &flp_events(data)? {
        fl.event(*id, ev);
    }
    build_flp(fl, resolve)
}

fn build_flp(fl: FlProject, resolve: &dyn Fn(&str) -> Option<String>) -> Result<Imported, String> {
    let FlProject { ppq, bpm, channels, patterns, items, .. } = fl;
    // Build the beat: only channels something plays.
    let mut out = Imported { bpm, ..Default::default() };
    let b = &mut out.beat;
    let used: std::collections::BTreeSet<u16> =
        patterns.values().flat_map(|p| p.notes.iter().map(|(c, _)| *c)).chain(items.iter().filter_map(|i| i.channel)).collect();
    let mut chan_ids: BTreeMap<u16, (u64, Sound)> = BTreeMap::new();
    for (idx, c) in &channels {
        // Automation clips and layers play nothing themselves.
        if !used.contains(idx) || c.kind == 5 {
            continue;
        }
        let file = c.sample.as_deref().map(|s| s.rsplit(['\\', '/']).next().unwrap_or(s).to_string());
        let name = if !c.name.is_empty() {
            c.name.clone()
        } else if let Some(f) = &file {
            f.rsplit_once('.').map_or(f.clone(), |(stem, _)| stem.to_string())
        } else if !c.plugin.is_empty() {
            c.plugin.clone()
        } else {
            format!("Channel {}", idx + 1)
        };
        let found = c.sample.as_deref().and_then(resolve);
        let sound = if found.is_some() {
            Sound::Sample
        } else {
            if let Some(s) = &c.sample {
                out.missing.push(s.clone());
            }
            guess_sound(&name, &format!("{} {}", c.plugin, file.unwrap_or_default()))
        };
        let id = add_channel(b, &name, sound.clone());
        if let Some(path) = found {
            out.samples.push((id, path));
        }
        chan_ids.insert(*idx, (id, sound));
    }
    // Patterns.
    let mut pat_ids: BTreeMap<u16, u64> = BTreeMap::new();
    for (idx, fp) in &patterns {
        if fp.notes.iter().all(|(c, _)| !chan_ids.contains_key(c)) {
            continue;
        }
        let pid = b.add_pattern(None);
        if let Some(p) = b.pattern_mut(pid) {
            if !fp.name.is_empty() {
                p.name.clone_from(&fp.name);
            }
            p.rows.clear();
        }
        let mut by_chan: BTreeMap<u16, Vec<InNote>> = BTreeMap::new();
        for (c, n) in &fp.notes {
            // FL saves step-sequencer hits with no length.
            let n = InNote { len: if n.len == 0 { beat::STEP_TICKS as u32 } else { n.len }, ..*n };
            by_chan.entry(*c).or_default().push(n);
        }
        for (c, notes) in by_chan {
            if let Some((cid, sound)) = chan_ids.get(&c) {
                fill(b, pid, *cid, sound, &notes);
            }
        }
        pat_ids.insert(*idx, pid);
    }
    // Audio clips in the playlist: a pattern each that plays the sound once.
    let mut audio_pats: BTreeMap<u16, u64> = BTreeMap::new();
    let bar = u64::from(ppq) * 4;
    for it in &items {
        let pid = match (it.pattern, it.channel) {
            (Some(p), _) => pat_ids.get(&p).copied(),
            (None, Some(c)) => match (audio_pats.get(&c), chan_ids.get(&c)) {
                (Some(pid), _) => Some(*pid),
                (None, Some((cid, sound))) => {
                    let pid = b.add_pattern(None);
                    let name = b.channel(*cid).map(|ch| ch.name.clone()).unwrap_or_default();
                    if let Some(p) = b.pattern_mut(pid) {
                        p.name = name;
                    }
                    let bars = (u64::from(it.length).div_ceil(bar)).clamp(1, 8) as u32;
                    b.set_steps(pid, (bars * 16) as u16);
                    let base = sound.note(0);
                    fill(b, pid, *cid, sound, &[InNote { start: 0, len: beat::STEP_TICKS as u32, key: base, vel: 100 }]);
                    audio_pats.insert(c, pid);
                    Some(pid)
                }
                _ => None,
            },
            _ => None,
        };
        if let Some(pid) = pid {
            let lane = it.track.min(beat::MAX_LANES - 1);
            b.place(pid, lane, (u64::from(it.position) / bar) as u32);
        }
    }
    if b.patterns.is_empty() {
        return Err("That FL Studio project has no notes Lyfe Music can bring in".to_string());
    }
    b.current = b.patterns[0].id;
    b.song_mode = !b.placements.is_empty();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_are_guessed_from_names() {
        assert_eq!(guess_sound("HIP_Kick_3", ""), Sound::Drum { note: 36 });
        assert_eq!(guess_sound("Open Hat", ""), Sound::Drum { note: 46 });
        assert_eq!(guess_sound("Big 808", "FLEX"), Sound::Bass808);
        assert_eq!(guess_sound("Chords", "FLEX Grand Piano"), inst("grand_piano"));
        assert_eq!(guess_sound("Lead", "Sytrus"), Sound::Synth { root: 48 });
        assert_eq!(guess_sound("Rhodes", ""), inst("electric_piano"));
    }

    #[test]
    fn steps_on_one_key_become_steps_and_melodies_become_notes() {
        let mut b = Beat::default();
        let pid = b.add_pattern(None);
        let drum = add_channel(&mut b, "Kick", Sound::Drum { note: 36 });
        let s = beat::STEP_TICKS as u32;
        fill(
            &mut b,
            pid,
            drum,
            &Sound::Drum { note: 36 },
            &[InNote { start: 0, len: s, key: 60, vel: 110 }, InNote { start: 4 * s, len: s, key: 60, vel: 100 }],
        );
        let p = b.pattern(pid).unwrap();
        assert!(p.step(drum, 0).on && p.step(drum, 4).on && !p.step(drum, 1).on);
        let synth = add_channel(&mut b, "Lead", Sound::Synth { root: 48 });
        fill(
            &mut b,
            pid,
            synth,
            &Sound::Synth { root: 48 },
            &[InNote { start: 0, len: s, key: 60, vel: 100 }, InNote { start: s, len: s, key: 64, vel: 100 }],
        );
        assert_eq!(b.pattern(pid).unwrap().notes[&synth].len(), 2);
    }

    #[test]
    fn something_that_is_not_a_project_is_refused() {
        assert!(read_flp(b"MThd....", &|_| None).is_err());
        assert!(read_flp(b"FLhd\x06\0\0\0\0\0\x01\0\x60\0FLdt\x05\0\0\0\x40", &|_| None).is_err(), "cut short");
    }

    /// A tiny FL Studio 20 project: a kick on beats 1 and 3, a two-note lead, both placed.
    fn tiny_flp() -> Vec<u8> {
        fn data(out: &mut Vec<u8>, id: u8, v: &[u8]) {
            out.push(id);
            let mut n = v.len();
            loop {
                let b = (n & 0x7f) as u8;
                n >>= 7;
                out.push(if n > 0 { b | 0x80 } else { b });
                if n == 0 {
                    break;
                }
            }
            out.extend_from_slice(v);
        }
        fn utf16(t: &str) -> Vec<u8> {
            t.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
        }
        fn note(chan: u16, pos: u32, len: u32, key: u16, vel: u8) -> Vec<u8> {
            let mut n = vec![0u8; 24];
            n[0..4].copy_from_slice(&pos.to_le_bytes());
            n[6..8].copy_from_slice(&chan.to_le_bytes());
            n[8..12].copy_from_slice(&len.to_le_bytes());
            n[12..14].copy_from_slice(&key.to_le_bytes());
            n[21] = vel;
            n
        }
        let mut ev = Vec::new();
        data(&mut ev, 199, b"20.8.0.0\0");
        ev.push(156);
        ev.extend_from_slice(&140_000u32.to_le_bytes());
        for (i, name, plugin) in [(0u16, "HIP_Kick_3", ""), (1, "Lead", "3x Osc")] {
            ev.extend_from_slice(&[64, i as u8, 0, 21, 2]);
            data(&mut ev, 201, &utf16(plugin));
            data(&mut ev, 203, &utf16(name));
        }
        ev.extend_from_slice(&[65, 1, 0]);
        data(&mut ev, 193, &utf16("Intro"));
        let mut notes = Vec::new();
        for pos in [0, 192] {
            notes.extend(note(0, pos, 0, 60, 100));
        }
        notes.extend(note(1, 0, 48, 72, 90));
        notes.extend(note(1, 48, 96, 76, 90));
        data(&mut ev, 224, &notes);
        // The pattern twice in the playlist: bar 1 on track 1, bar 3 on track 2.
        let mut items = Vec::new();
        for (pos, track) in [(0u32, 0u16), (768, 1)] {
            let mut it = vec![0u8; 32];
            it[0..4].copy_from_slice(&pos.to_le_bytes());
            it[4..6].copy_from_slice(&20480u16.to_le_bytes());
            it[6..8].copy_from_slice(&20481u16.to_le_bytes());
            it[8..12].copy_from_slice(&384u32.to_le_bytes());
            it[12..14].copy_from_slice(&(499 - track).to_le_bytes());
            items.extend(it);
        }
        data(&mut ev, 233, &items);
        let mut out = b"FLhd".to_vec();
        out.extend_from_slice(&6u32.to_le_bytes());
        out.extend_from_slice(&[0, 0, 2, 0, 96, 0]);
        out.extend_from_slice(b"FLdt");
        out.extend_from_slice(&(ev.len() as u32).to_le_bytes());
        out.extend(ev);
        out
    }

    #[test]
    fn an_fl_studio_project_comes_across() {
        let i = read_flp(&tiny_flp(), &|_| None).unwrap();
        assert_eq!(i.bpm, Some(140.0));
        let b = &i.beat;
        assert_eq!(b.channels.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["HIP_Kick_3", "Lead"]);
        assert_eq!(b.channels[0].sound, Sound::Drum { note: 36 });
        let p = &b.patterns[0];
        assert_eq!(p.name, "Intro");
        let kick = b.channels[0].id;
        assert!(p.step(kick, 0).on && p.step(kick, 8).on && !p.step(kick, 4).on, "kicks on beats 1 and 3");
        let lead = &p.notes[&b.channels[1].id];
        assert_eq!(lead.iter().map(|n| (n.start, n.len, n.key)).collect::<Vec<_>>(), [(0, 480, 72), (480, 960, 76)]);
        assert_eq!(b.placements.iter().map(|pl| (pl.lane, pl.bar)).collect::<Vec<_>>(), [(0, 0), (1, 2)]);
        assert!(b.song_mode);
    }

    /// Reads every FL Studio demo song on this machine (set `LYFE_FLP_DIR`).
    #[test]
    #[ignore]
    fn reads_the_fl_studio_demo_songs() {
        let dir = std::env::var("LYFE_FLP_DIR").expect("LYFE_FLP_DIR");
        let mut n = 0;
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.extension().is_none_or(|x| x != "flp") {
                continue;
            }
            let bytes = std::fs::read(&p).unwrap();
            match read_flp(&bytes, &|s| Some(s.to_string())) {
                Ok(i) => {
                    let notes: usize = i
                        .beat
                        .patterns
                        .iter()
                        .map(|p| {
                            p.notes.values().map(Vec::len).sum::<usize>() + p.rows.values().map(|r| r.iter().filter(|s| s.on).count()).sum::<usize>()
                        })
                        .sum();
                    eprintln!(
                        "{:60} bpm {:?} channels {} patterns {} clips {} notes {} lanes {}",
                        p.file_name().unwrap().to_string_lossy(),
                        i.bpm,
                        i.beat.channels.len(),
                        i.beat.patterns.len(),
                        i.beat.placements.len(),
                        notes,
                        i.beat.lanes(0)
                    );
                    n += 1;
                }
                Err(e) => eprintln!("{}: {e}", p.display()),
            }
        }
        assert!(n > 0);
    }
}
