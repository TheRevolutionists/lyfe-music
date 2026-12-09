//! The recorded instruments: multi-sampled sounds read from `sounds/<id>/` (an `instrument.json`
//! map plus Ogg Vorbis files, built by `tools/build_sounds.py`).
//!
//! Loading happens off the audio thread: [`request`] starts a background load, [`ready`] is a
//! lock-free-in-practice check the audio thread may call (`try_lock`, no allocation), and [`wait`]
//! blocks for offline renders. This crate has no audio decoders of its own, so the host installs
//! one with [`set_decoder`] before instruments load.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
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
    /// Planar audio, one or two channels of equal length.
    pub channels: Vec<Vec<f32>>,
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
    pub zones: Vec<Zone>,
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
}

#[derive(serde::Deserialize)]
struct Manifest {
    name: String,
    #[serde(default = "default_release")]
    release_ms: f32,
    #[serde(default)]
    one_shot: bool,
    zones: Vec<ManifestZone>,
}

fn default_release() -> f32 {
    250.0
}

enum Slot {
    Loading,
    Ready(Arc<Instrument>),
    Missing,
}

fn cache() -> &'static Mutex<HashMap<String, Slot>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Slot>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Whether the instrument's files are installed.
pub fn available(id: &str) -> bool {
    sounds_dir().is_some_and(|d| d.join(id).join("instrument.json").is_file())
}

/// Starts loading `id` in the background unless it is loaded or loading. Not for the audio thread.
pub fn request(id: &str) {
    let Ok(mut c) = cache().lock() else { return };
    if c.contains_key(id) {
        return;
    }
    c.insert(id.to_string(), Slot::Loading);
    drop(c);
    let id = id.to_string();
    let spawned = std::thread::Builder::new().name(format!("load {id}")).spawn({
        let id = id.clone();
        move || {
            let slot = match load(&id) {
                Some(inst) => Slot::Ready(Arc::new(inst)),
                None => Slot::Missing,
            };
            // Only fill the slot this load was for: a host or test may have put an instrument there meanwhile.
            if let Ok(mut c) = cache().lock()
                && matches!(c.get(&id), Some(Slot::Loading))
            {
                c.insert(id, slot);
            }
        }
    });
    if spawned.is_err()
        && let Ok(mut c) = cache().lock()
    {
        c.insert(id, Slot::Missing);
    }
}

/// The instrument when it has finished loading. Safe on the audio thread: it never waits for the
/// lock and does not allocate.
pub fn ready(id: &str) -> Option<Arc<Instrument>> {
    match cache().try_lock().ok()?.get(id)? {
        Slot::Ready(i) => Some(Arc::clone(i)),
        _ => None,
    }
}

/// Waits up to `timeout` for `id` to load (offline renders, tests). `None` if it is not installed.
pub fn wait(id: &str, timeout: Duration) -> Option<Arc<Instrument>> {
    request(id);
    let until = Instant::now() + timeout;
    loop {
        if let Ok(c) = cache().lock() {
            match c.get(id) {
                Some(Slot::Ready(i)) => return Some(Arc::clone(i)),
                Some(Slot::Missing) | None => return None,
                Some(Slot::Loading) => {}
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
        c.insert(id.to_string(), Slot::Ready(Arc::new(inst)));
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
    let mut zones = Vec::with_capacity(manifest.zones.len());
    for z in manifest.zones {
        // Only plain file names: a manifest can't read outside its folder.
        if z.file.contains(['/', '\\']) || z.file.contains("..") {
            continue;
        }
        let Some((rate, mut channels)) = std::fs::read(dir.join(&z.file)).ok().and_then(|b| decode(&b)) else {
            log::warn!("{id}: couldn't read {}", z.file);
            continue;
        };
        channels.truncate(2);
        let frames = channels.iter().map(Vec::len).min().unwrap_or(0);
        if frames < 4 || !(1000.0..=384_000.0).contains(&rate) {
            continue;
        }
        for c in &mut channels {
            c.truncate(frames);
        }
        let looped = z.loop_end > z.loop_start + 64 && z.loop_end <= frames;
        zones.push(Zone {
            root: z.root.min(127),
            lo: z.lo.min(127),
            hi: z.hi.min(127),
            vlo: z.vlo.clamp(1, 127),
            vhi: z.vhi.clamp(1, 127),
            loop_start: if looped { z.loop_start } else { 0 },
            loop_end: if looped { z.loop_end } else { 0 },
            tune: if z.tune.is_finite() { z.tune.clamp(-100.0, 100.0) } else { 0.0 },
            rate,
            channels,
        });
    }
    (!zones.is_empty()).then(|| Instrument {
        name: manifest.name,
        release_ms: manifest.release_ms.clamp(5.0, 10_000.0),
        one_shot: manifest.one_shot,
        zones,
    })
}
