//! Folder-based sample library. Metadata is inferred from common pack filenames.
use super::SoundApp;
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Largest file the browser decodes to preview (a sample, not a song).
const MAX_PREVIEW_BYTES: u64 = 30 << 20;

thread_local! {
    /// The sound being previewed: (its path, the stream playing it). Dropping it stops it.
    static PREVIEW: RefCell<Option<(PathBuf, soundcraft_playback::preview::Preview)>> = const { RefCell::new(None) };
}

/// Play `path` once on the output device, replacing any preview already playing; a second
/// click on the same sound stops it.
fn toggle_preview(path: &Path) -> Result<(), String> {
    let same = PREVIEW.with(|p| p.borrow().as_ref().is_some_and(|(q, pr)| q == path && !pr.finished()));
    PREVIEW.with(|p| *p.borrow_mut() = None);
    if same {
        return Ok(());
    }
    if std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) > MAX_PREVIEW_BYTES {
        return Err("too long to preview".into());
    }
    let text = path.to_str().ok_or("the file name is not Unicode")?.to_string();
    let preview = soundcraft_playback::preview::Preview::play(&soundcraft_playback::devices::AudioConfig::default(), |rate| {
        soundcraft_engine::io::decode_import(&text, rate).map(|d| d.channels().to_vec()).map_err(|e| e.to_string())
    })?;
    PREVIEW.with(|p| *p.borrow_mut() = Some((path.to_owned(), preview)));
    Ok(())
}

/// Stop any preview (the browser closed).
pub(super) fn stop_preview() {
    PREVIEW.with(|p| *p.borrow_mut() = None);
}

/// Whether `path` is the sound playing now.
fn previewing(path: &Path) -> bool {
    PREVIEW.with(|p| p.borrow().as_ref().is_some_and(|(q, pr)| q == path && !pr.finished()))
}

#[derive(Clone)]
struct Sample {
    path: PathBuf,
    name: String,
    kind: &'static str,
    key: String,
    bpm: Option<u16>,
}

impl Sample {
    fn new(path: PathBuf) -> Self {
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let lower = name.to_lowercase().replace('♯', "#");
        let words: Vec<_> = lower.split(|c: char| !c.is_ascii_alphanumeric() && c != '#').filter(|w| !w.is_empty()).collect();
        let kind =
            ["808", "kick", "snare", "clap", "hat", "perc", "bass", "loop", "vocal"].into_iter().find(|tag| lower.contains(tag)).unwrap_or("other");
        let key = words
            .iter()
            .find(|w| {
                let w = w.trim_end_matches("minor").trim_end_matches("major").trim_end_matches("min").trim_end_matches("maj").trim_end_matches('m');
                matches!(w.as_bytes().first(), Some(b'a'..=b'g')) && matches!(w.get(1..), Some("" | "#" | "b"))
            })
            .map(|w| w.to_string())
            .unwrap_or_default();
        let bpm = words.iter().enumerate().find_map(|(i, w)| {
            let digits = w
                .strip_suffix("bpm")
                .or_else(|| w.strip_prefix("bpm"))
                .or_else(|| (words.get(i + 1) == Some(&"bpm") || i.checked_sub(1).and_then(|j| words.get(j)) == Some(&"bpm")).then_some(*w))?;
            digits.parse::<u16>().ok().filter(|v| *v > 0)
        });
        Self { path, name, kind, key, bpm }
    }
}

#[derive(Clone, Default)]
pub(super) struct Browser {
    folder: PathBuf,
    entries: Arc<Vec<Sample>>,
    folders: Arc<Vec<PathBuf>>,
    sort: usize,
    query: String,
    error: String,
}

impl Browser {
    fn read(&mut self, path: PathBuf) {
        let listing = match std::fs::read_dir(&path) {
            Ok(rd) => rd,
            Err(e) => {
                self.error = e.to_string();
                return;
            }
        };
        self.error.clear();
        let mut entries = Vec::new();
        let mut folders = Vec::new();
        for file in listing.flatten() {
            let Ok(kind) = file.file_type() else { continue };
            if kind.is_dir() {
                folders.push(file.path());
            } else if kind.is_file() && crate::panels::sampler_window::is_audio_name(file.path()) {
                entries.push(Sample::new(file.path()));
            }
        }
        folders.sort();
        self.folder = path;
        self.entries = Arc::new(entries);
        self.folders = Arc::new(folders);
        self.sort_entries();
    }
    fn sort_entries(&mut self) {
        let sort = self.sort;
        Arc::make_mut(&mut self.entries).sort_by(|a, b| {
            match sort {
                1 => a.kind.cmp(b.kind),
                2 => a.key.cmp(&b.key),
                3 => a.bpm.cmp(&b.bpm),
                _ => std::cmp::Ordering::Equal,
            }
            .then_with(|| a.name.cmp(&b.name))
        });
    }
    /// The sample library, drawn inside the Beat window's browser panel. The folder is kept in
    /// the settings (`UiState::sample_folder`), so the library is there at the next start.
    pub(super) fn show_inline(&mut self, app: &mut SoundApp, ui: &mut egui::Ui) {
        let p = super::pal();
        if self.folder.as_os_str().is_empty() && !app.ui.sample_folder.is_empty() && self.error.is_empty() {
            self.read(PathBuf::from(&app.ui.sample_folder));
        }
        let mut next = None;
        ui.horizontal(|ui| {
            if ui.button("Choose folder…").on_hover_text("Pick the folder your sample packs are in").clicked()
                && let Some(pick) = &app.services.pick_folder
            {
                next = pick(if self.folder.as_os_str().is_empty() { Path::new(".") } else { &self.folder });
            }
            if ui.add_enabled(self.folder.parent().is_some(), egui::Button::new("Up")).on_hover_text("Parent folder").clicked() {
                next = self.folder.parent().map(Path::to_owned);
            }
        });
        if self.folder.as_os_str().is_empty() {
            ui.label(
                egui::RichText::new("Choose a folder of samples (WAV, MP3, FLAC…). Click ▶ to listen, click a name to add it.").color(p.dim).small(),
            );
        } else {
            let name = self.folder.file_name().map_or_else(|| self.folder.display().to_string(), |n| n.to_string_lossy().into_owned());
            ui.label(egui::RichText::new(name).color(p.text).strong()).on_hover_text(self.folder.display().to_string());
        }
        if !self.error.is_empty() {
            ui.label(egui::RichText::new(&self.error).color(p.rec).small());
        }
        if !self.folder.as_os_str().is_empty() {
            ui.add(egui::TextEdit::singleline(&mut self.query).hint_text("Search samples").desired_width(f32::INFINITY))
                .on_hover_text("Filter by filename, type, key or BPM");
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Sort").color(p.dim).small());
                for (i, title) in ["Name", "Type", "Key", "BPM"].iter().enumerate() {
                    if ui.selectable_label(self.sort == i, *title).clicked() {
                        self.sort = i;
                        self.sort_entries();
                    }
                }
            });
        }
        let query = self.query.trim().to_lowercase();
        for dir in self.folders.iter() {
            let name = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if super::browser_row(ui, &name, "folder", p.accent).on_hover_text("Open folder").clicked() {
                next = Some(dir.clone());
            }
        }
        for sample in self.entries.iter() {
            let tempo = sample.bpm.map(|v| format!("{v}")).unwrap_or_default();
            let label = format!("{}  {}  {}  {}", sample.name, sample.kind, sample.key, tempo);
            if !label.to_lowercase().contains(&query) {
                continue;
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let playing = previewing(&sample.path);
                let listen = ui.add(egui::Button::new(if playing { "■" } else { "▶" }).selected(playing).min_size(egui::vec2(24.0, 22.0)));
                if listen.on_hover_text(if playing { "Stop" } else { "Listen before adding" }).clicked()
                    && let Err(e) = toggle_preview(&sample.path)
                {
                    self.error = format!("Couldn't play {}: {e}", sample.name);
                }
                let tag = [sample.kind, &sample.key, &tempo].into_iter().filter(|t| !t.is_empty() && *t != "other").collect::<Vec<_>>().join(" · ");
                let row = super::browser_row(ui, &sample.name, &tag, p.accent2)
                    .on_hover_text("Click to hear it · drag it into the playlist or the channel rack");
                super::drag_out(&row, || super::BrowserItem::File(sample.path.to_string_lossy().into_owned()));
                if row.clicked()
                    && let Err(e) = toggle_preview(&sample.path)
                {
                    self.error = format!("Couldn't play {}: {e}", sample.name);
                }
            });
            if previewing(&sample.path) {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
            }
        }
        if let Some(path) = next {
            self.read(path);
            if self.error.is_empty() {
                app.ui.sample_folder = self.folder.to_string_lossy().into_owned();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_pack_names_without_guessing_tempo_from_track_numbers() {
        let s = Sample::new(PathBuf::from("Kick_F#min_145_BPM.wav"));
        assert_eq!((s.kind, s.key.as_str(), s.bpm), ("kick", "f#min", Some(145)));
        assert_eq!(Sample::new(PathBuf::from("808_02.wav")).bpm, None);
    }
}
