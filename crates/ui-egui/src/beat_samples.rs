//! Folder-based sample library. Metadata is inferred from common pack filenames.
use super::{Action, SoundApp};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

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
    pub open: bool,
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
    pub(super) fn show(&mut self, app: &SoundApp, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if !self.open {
            return;
        }
        let mut open = true;
        egui::Window::new("Sample browser").open(&mut open).default_width(500.0).show(ctx, |ui| {
            let mut next = None;
            ui.horizontal(|ui| {
                if ui.button("Choose folder…").clicked()
                    && let Some(pick) = &app.services.pick_folder
                {
                    next = pick(if self.folder.as_os_str().is_empty() { Path::new(".") } else { &self.folder });
                }
                if ui.add_enabled(self.folder.parent().is_some(), egui::Button::new("Up")).clicked() {
                    next = self.folder.parent().map(Path::to_owned);
                }
            });
            ui.label(self.folder.display().to_string());
            if !self.error.is_empty() {
                ui.label(&self.error);
            }
            ui.text_edit_singleline(&mut self.query).on_hover_text("Filter by filename, type, key or BPM");
            ui.horizontal(|ui| {
                ui.label("Sort by");
                for (i, title) in ["Name", "Type", "Key", "BPM"].iter().enumerate() {
                    if ui.selectable_label(self.sort == i, *title).clicked() {
                        self.sort = i;
                        self.sort_entries();
                    }
                }
            });
            let query = self.query.trim().to_lowercase();
            egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                for dir in self.folders.iter() {
                    if ui.button(format!("Folder · {}", dir.file_name().unwrap_or_default().to_string_lossy())).clicked() {
                        next = Some(dir.clone());
                    }
                }
                for sample in self.entries.iter() {
                    let tempo = sample.bpm.map(|v| format!("{v} BPM")).unwrap_or_default();
                    let label = format!("{}  ·  {}  {}  {}", sample.name, sample.kind, sample.key, tempo);
                    if label.to_lowercase().contains(&query) && ui.button(label).on_hover_text("Add to channel rack").clicked() {
                        actions.push(Action::SampleChannels(vec![sample.path.to_string_lossy().into_owned()]));
                    }
                }
            });
            if let Some(path) = next {
                self.read(path);
            }
        });
        self.open = open;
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
