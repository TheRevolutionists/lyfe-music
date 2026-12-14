//! The recorded instruments: multi-sampled sounds read from `sounds/<id>/` (an `instrument.json`
//! map plus Ogg Vorbis files, built by `tools/build_sounds.py`).
//!
//! Loading happens off the audio thread: [`request`] starts a background load, [`ready`] is a
//! lock-free-in-practice check the audio thread may call (`try_lock`, no allocation), and [`wait`]
//! blocks for offline renders. This crate has no audio decoders of its own, so the host installs
//! one with [`set_decoder`] before instruments load.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Decodes a compressed audio file: its sample rate and planar channels.
pub type Decoder = fn(&[u8]) -> Option<(f32, Vec<Vec<f32>>)>;

static DECODER: OnceLock<Decoder> = OnceLock::new();
static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Installs the decoder used for instrument files (first call wins).
pub fn set_decoder(decoder: Decoder) {
    let _ = DECODER.set(decoder);
}

/// Uses `dir` as the sounds folder instead of the one next to the program.
pub fn set_sounds_dir(dir: PathBuf) {
    if let Ok(mut d) = DIR.lock() {
        *d = Some(dir);
    }
}

/// Where the instruments live: a folder set with [`set_sounds_dir`], `LYFE_SOUNDS`, `sounds/`
/// next to the program, or (development builds) the workspace's `assets/sounds/`.
pub fn sounds_dir() -> Option<PathBuf> {
    if let Some(d) = DIR.lock().ok().and_then(|d| d.clone()) {
        return Some(d);
    }
    if let Some(d) = std::env::var_os("LYFE_SOUNDS").map(PathBuf::from).filter(|d| d.is_dir()) {
        return Some(d);
    }
    if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("sounds"))).filter(|d| d.is_dir()) {
        return Some(d);
    }
    let dev = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/sounds");
    dev.is_dir().then_some(dev)
}

/// When a recording sounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Plays {
    /// When its key is struck.
    #[default]
    Note,
    /// When its key comes up: the mechanism's noise.
    Key,
    /// When its key comes up: the strings still ringing as the damper lands on them.
    Ring,
}

/// One recording and the keys and velocities it covers.
pub struct Zone {
    pub root: u8,
    pub lo: u8,
    pub hi: u8,
    pub vlo: u8,
    pub vhi: u8,
    /// Sustain loop in frames; `loop_end == 0` means no loop.
    pub loop_start: usize,
    pub loop_end: usize,
    /// Fine tuning in cents that brings the recording onto its note.
    pub tune: f32,
    pub rate: f32,
    /// What levels this recording with its neighbours (linear).
    pub gain: f32,
    pub plays: Plays,
    /// Planar audio, one or two channels of equal length, 16 bits a sample (half the memory of
    /// floats; the files are stored at full scale, so nothing audible is lost).
    pub channels: Vec<Vec<i16>>,
}

/// Samples in -1..1 as a [`Zone`] stores them.
pub fn pcm(samples: &[f32]) -> Vec<i16> {
    samples.iter().map(|v| (v.clamp(-1.0, 1.0) * 32767.0).round() as i16).collect()
}

impl Zone {
    pub fn frames(&self) -> usize {
        self.channels.iter().map(Vec::len).min().unwrap_or(0)
    }
}

/// A loaded instrument.
pub struct Instrument {
    pub name: String,
    pub release_ms: f32,
    /// Notes ring out on their own; note-offs are ignored (drums, bells, plucked strings).
    pub one_shot: bool,
    /// The lowest key without a damper: from here up, notes ring on after their key comes up
    /// (the top of a piano).
    pub undamped_from: Option<u8>,
    pub zones: Vec<Zone>,
}

impl Instrument {
    fn bytes(&self) -> usize {
        self.zones.iter().flat_map(|z| &z.channels).map(|c| c.len() * 2).sum()
    }
}

#[derive(serde::Deserialize)]
struct ManifestZone {
    file: String,
    root: u8,
    lo: u8,
    hi: u8,
    vlo: u8,
    vhi: u8,
    #[serde(default)]
    loop_start: usize,
    #[serde(default)]
    loop_end: usize,
    #[serde(default)]
    tune: f32,
    /// In dB.
    #[serde(default)]
    gain: f32,
    #[serde(default, rename = "release")]
    plays: Plays,
}

#[derive(serde::Deserialize)]
struct Manifest {
    name: String,
    #[serde(default = "default_release")]
    release_ms: f32,
    #[serde(default)]
    one_shot: bool,
    #[serde(default)]
    undamped_from: Option<u8>,
    zones: Vec<ManifestZone>,
}

fn default_release() -> f32 {
    250.0
}

enum State {
    Loading,
    Ready(Arc<Instrument>),
    Missing,
}

struct Slot {
    state: State,
    /// Held by everything that plays this instrument; a slot nobody holds may be dropped.
    users: Arc<()>,
    /// When it was last asked for, to drop the longest unused first.
    asked: Instant,
}

/// Keeps an instrument in memory while something plays it.
pub struct Lease(#[allow(dead_code, reason = "held for its reference count")] Arc<()>);

/// How far along an instrument's recordings are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Loading,
    Ready,
    /// Not installed, or unreadable.
    Missing,
}

/// Unused instruments stay in memory (so going back to one is instant) up to this much.
const KEEP_BYTES: usize = 700 << 20;

fn cache() -> &'static Mutex<HashMap<String, Slot>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Slot>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Forgets the longest unused instruments that nothing plays until the rest fit in
/// [`KEEP_BYTES`]. Returns them, so that they are freed after the lock is gone.
fn trim(c: &mut HashMap<String, Slot>) -> Vec<Slot> {
    let mut gone = Vec::new();
    loop {
        let idle = |s: &Slot| matches!(s.state, State::Ready(_)) && Arc::strong_count(&s.users) == 1;
        let size = |s: &Slot| if let State::Ready(i) = &s.state { i.bytes() } else { 0 };
        if c.values().filter(|s| idle(s)).map(size).sum::<usize>() <= KEEP_BYTES {
            return gone;
        }
        let Some(id) = c.iter().filter(|(_, s)| idle(s)).min_by_key(|(_, s)| s.asked).map(|(id, _)| id.clone()) else { return gone };
        gone.extend(c.remove(&id));
    }
}

/// Whether the instrument's files are installed.
pub fn available(id: &str) -> bool {
    sounds_dir().is_some_and(|d| d.join(id).join("instrument.json").is_file())
}

/// Starts loading `id` in the background unless it is loaded or loading, and keeps it in memory
/// until the returned lease is dropped. Not for the audio thread.
pub fn request(id: &str) -> Option<Lease> {
    let mut c = cache().lock().ok()?;
    if let Some(slot) = c.get_mut(id) {
        slot.asked = Instant::now();
        return Some(Lease(Arc::clone(&slot.users)));
    }
    let users = Arc::new(());
    c.insert(id.to_string(), Slot { state: State::Loading, users: Arc::clone(&users), asked: Instant::now() });
    drop(c);
    let name = id.to_string();
    let spawned = std::thread::Builder::new().name(format!("load {id}")).spawn(move || {
        let state = load(&name).map_or(State::Missing, |i| State::Ready(Arc::new(i)));
        let mut gone = Vec::new();
        if let Ok(mut c) = cache().lock() {
            // Only fill the slot this load was for: a host or test may have put an instrument there meanwhile.
            if let Some(slot) = c.get_mut(&name).filter(|s| matches!(s.state, State::Loading)) {
                slot.state = state;
            }
            gone = trim(&mut c);
        }
        drop(gone);
    });
    if spawned.is_err()
        && let Ok(mut c) = cache().lock()
        && let Some(slot) = c.get_mut(id)
    {
        slot.state = State::Missing;
    }
    Some(Lease(users))
}

/// How far along `id` is; `None` before anything asked for it.
pub fn status(id: &str) -> Option<Status> {
    Some(match cache().lock().ok()?.get(id)?.state {
        State::Loading => Status::Loading,
        State::Ready(_) => Status::Ready,
        State::Missing => Status::Missing,
    })
}

/// The instrument when it has finished loading. Safe on the audio thread: it never waits for the
/// lock and does not allocate.
pub fn ready(id: &str) -> Option<Arc<Instrument>> {
    match &cache().try_lock().ok()?.get(id)?.state {
        State::Ready(i) => Some(Arc::clone(i)),
        _ => None,
    }
}

/// Waits up to `timeout` for `id` to load (offline renders, tests). `None` if it is not installed.
pub fn wait(id: &str, timeout: Duration) -> Option<Arc<Instrument>> {
    let _lease = request(id);
    let until = Instant::now() + timeout;
    loop {
        if let Ok(c) = cache().lock() {
            match c.get(id).map(|s| &s.state) {
                Some(State::Ready(i)) => return Some(Arc::clone(i)),
                Some(State::Missing) | None => return None,
                Some(State::Loading) => {}
            }
        }
        if Instant::now() >= until {
            return None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Makes `inst` the instrument for `id` (tests, or a host that loads instruments itself).
pub fn insert(id: &str, inst: Instrument) {
    if let Ok(mut c) = cache().lock() {
        let users = c.get(id).map_or_else(Default::default, |s| Arc::clone(&s.users));
        c.insert(id.to_string(), Slot { state: State::Ready(Arc::new(inst)), users, asked: Instant::now() });
    }
}

fn load(id: &str) -> Option<Instrument> {
    let dir = sounds_dir()?.join(id);
    let text = std::fs::read_to_string(dir.join("instrument.json")).ok()?;
    let manifest: Manifest = serde_json::from_str(&text).map_err(|e| log::warn!("{id}: bad instrument.json: {e}")).ok()?;
    // The host installs its decoder at start-up; give it a moment when an instrument is asked for first.
    let until = Instant::now() + Duration::from_secs(10);
    let decode = loop {
        if let Some(d) = DECODER.get() {
            break *d;
        }
        if Instant::now() >= until {
            log::warn!("{id}: no audio decoder installed");
            return None;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    // Decode on several threads: a grand piano is hundreds of files.
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().saturating_sub(2)).clamp(1, 12);
    let next = AtomicUsize::new(0);
    let mut zones: Vec<(usize, Zone)> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut out = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(z) = manifest.zones.get(i) else { return out };
                        out.extend(load_zone(id, &dir, z, decode).map(|z| (i, z)));
                    }
                })
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().unwrap_or_default()).collect()
    });
    // In the manifest's order, whichever thread finished first: takes alternate in that order.
    zones.sort_by_key(|(i, _)| *i);
    (zones.iter().any(|(_, z)| z.plays == Plays::Note)).then(|| Instrument {
        name: manifest.name,
        release_ms: manifest.release_ms.clamp(5.0, 10_000.0),
        one_shot: manifest.one_shot,
        undamped_from: manifest.undamped_from,
        zones: zones.into_iter().map(|(_, z)| z).collect(),
    })
}

fn load_zone(id: &str, dir: &Path, z: &ManifestZone, decode: Decoder) -> Option<Zone> {
    // Only plain file names: a manifest can't read outside its folder.
    if z.file.contains(['/', '\\', ':']) || z.file.contains("..") {
        return None;
    }
    let Some((rate, mut channels)) = std::fs::read(dir.join(&z.file)).ok().and_then(|b| decode(&b)) else {
        log::warn!("{id}: couldn't read {}", z.file);
        return None;
    };
    channels.truncate(2);
    let frames = channels.iter().map(Vec::len).min().unwrap_or(0);
    if frames < 4 || !(1000.0..=384_000.0).contains(&rate) {
        return None;
    }
    let looped = z.loop_end > z.loop_start + 64 && z.loop_end <= frames;
    if looped {
        for c in &mut channels {
            seal_loop(c, z.loop_start, z.loop_end);
        }
    }
    Some(Zone {
        root: z.root.min(127),
        lo: z.lo.min(127),
        hi: z.hi.min(127),
        vlo: z.vlo.clamp(1, 127),
        vhi: z.vhi.clamp(1, 127),
        loop_start: if looped { z.loop_start } else { 0 },
        loop_end: if looped { z.loop_end } else { 0 },
        tune: if z.tune.is_finite() { z.tune.clamp(-100.0, 100.0) } else { 0.0 },
        rate,
        gain: if z.gain.is_finite() { crate::db_to_gain(z.gain.clamp(-90.0, 24.0)) } else { 1.0 },
        plays: z.plays,
        channels: channels.iter().map(|c| pcm(&c[..frames])).collect(),
    })
}

/// Makes the jump from a loop's end to its start seamless to the sample. The two were alike when
/// the file was made, but compression leaves them a little different, which clicks on smooth tones.
fn seal_loop(c: &mut [f32], start: usize, end: usize) {
    let n = 192.min(start).min(end - start);
    for k in 0..n {
        let t = (k + 1) as f32 / n as f32;
        let fade = t * t * (3.0 - 2.0 * t);
        c[end - n + k] += (c[start - n + k] - c[end - n + k]) * fade;
    }
    // Past the end is what follows the start, for interpolating across the jump.
    for k in 0..8 {
        if end + k < c.len() {
            c[end + k] = c[start + k];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sealed_loop_continues_exactly_where_it_jumps_to() {
        let mut c: Vec<f32> = (0..4000).map(|i| (i as f32 * 0.05).sin()).collect();
        seal_loop(&mut c, 1000, 3000);
        assert_eq!(c[2999], c[999]);
        assert_eq!(c[3003], c[1003]);
        let step = c[..3004].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(step < 0.06, "no jump inside the fade: {step}");
    }

    #[test]
    fn instruments_nothing_plays_are_dropped_once_they_take_too_much_memory() {
        let mut c = HashMap::new();
        let slot = |mb: usize| Slot {
            state: State::Ready(Arc::new(Instrument {
                name: "t".into(),
                release_ms: 1.0,
                one_shot: false,
                undamped_from: None,
                zones: vec![Zone {
                    root: 60,
                    lo: 0,
                    hi: 127,
                    vlo: 1,
                    vhi: 127,
                    loop_start: 0,
                    loop_end: 0,
                    tune: 0.0,
                    rate: 48_000.0,
                    gain: 1.0,
                    plays: Plays::Note,
                    channels: vec![vec![0; mb << 19]],
                }],
            })),
            users: Arc::new(()),
            asked: Instant::now(),
        };
        c.insert("old".to_string(), slot(400));
        c.insert("new".to_string(), slot(400));
        c.insert("played".to_string(), slot(400));
        let _lease = Lease(Arc::clone(&c["played"].users));
        trim(&mut c);
        assert!(!c.contains_key("old") && c.contains_key("new") && c.contains_key("played"));
    }
}
