//! The Beat window: Lyfe Music's pattern-first workspace, laid out like the classic pattern DAWs.
//!
//! Top: mode (Pattern / Song), transport, tempo, swing, the pattern picker and the panel toggles.
//! Left: the browser (instruments, your sample packs, starter beats), then the channel rack with
//! its step sequencer. Middle: the pattern list and the playlist of pattern clips. Bottom: a mixer
//! strip per channel. All data is [`soundcraft_engine::beat`]; this file only draws it and turns
//! clicks into edits (each one undoable). Colours follow the Lyfe, Light or Dark palette.

#[path = "beat_fx.rs"]
mod fx;
#[path = "beat_keys.rs"]
mod keys;
#[path = "beat_samples.rs"]
mod samples;
use fx::FxChange;

use crate::SoundApp;
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::json;
use soundcraft_engine::TransportRequest;
use soundcraft_engine::beat::{self, Beat, Channel, PNote, Pattern, Sound, Step};
use soundcraft_model::{Session, TrackId};
use std::cell::RefCell;
use std::sync::Arc;

/// The Beat window's colours, one set per palette (Settings › Theme, or the palette button).
#[derive(Clone, Copy)]
struct Pal {
    bg: Color32,
    panel: Color32,
    card: Color32,
    card_hi: Color32,
    line: Color32,
    text: Color32,
    dim: Color32,
    accent: Color32,
    /// The second Lyfe colour: pink.
    accent2: Color32,
    /// Text on an `accent` fill.
    on_accent: Color32,
    play: Color32,
    rec: Color32,
    step_a: Color32,
    step_b: Color32,
    lane_alt: Color32,
    /// Recessed wells: counters and meters.
    well: Color32,
    counter: Color32,
    solo: Color32,
    mute: Color32,
    key_white: Color32,
    key_black: Color32,
    roll_white: Color32,
    roll_black: Color32,
    roll_line: Color32,
}

const fn c(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// Lyfe Synch Dark: deep navy with Lyfe's pastel blue and pink.
const LYFE_DARK: Pal = Pal {
    bg: c(15, 17, 26),
    panel: c(21, 24, 36),
    card: c(30, 34, 50),
    card_hi: c(41, 46, 68),
    line: c(50, 56, 80),
    text: c(234, 238, 250),
    dim: c(146, 154, 184),
    accent: c(122, 170, 250),
    accent2: c(246, 140, 190),
    on_accent: c(14, 18, 32),
    play: c(98, 214, 160),
    rec: c(246, 96, 126),
    step_a: c(38, 43, 62),
    step_b: c(54, 42, 62),
    lane_alt: c(19, 21, 32),
    well: c(9, 11, 18),
    counter: c(130, 190, 255),
    solo: c(246, 206, 96),
    mute: c(240, 160, 80),
    key_white: c(226, 230, 244),
    key_black: c(26, 29, 42),
    roll_white: c(27, 30, 44),
    roll_black: c(20, 23, 34),
    roll_line: c(12, 14, 22),
};

/// Dark: cool slate grey with soft green notes and steps, easy on the eyes for long sessions.
const DARK: Pal = Pal {
    bg: c(38, 47, 54),
    panel: c(47, 57, 65),
    card: c(56, 67, 76),
    card_hi: c(66, 79, 89),
    line: c(28, 35, 41),
    text: c(236, 240, 243),
    dim: c(160, 174, 184),
    accent: c(132, 204, 158),
    accent2: c(242, 172, 96),
    on_accent: c(18, 30, 24),
    play: c(132, 204, 158),
    rec: c(236, 98, 98),
    step_a: c(70, 83, 93),
    step_b: c(86, 74, 78),
    lane_alt: c(45, 55, 63),
    well: c(24, 30, 35),
    counter: c(214, 226, 232),
    solo: c(246, 206, 96),
    mute: c(240, 160, 80),
    key_white: c(232, 236, 240),
    key_black: c(30, 36, 42),
    roll_white: c(54, 66, 75),
    roll_black: c(46, 56, 64),
    roll_line: c(36, 44, 51),
};

const LIGHT: Pal = Pal {
    bg: c(240, 242, 247),
    panel: c(255, 255, 255),
    card: c(234, 237, 244),
    card_hi: c(222, 227, 239),
    line: c(210, 215, 228),
    text: c(26, 30, 44),
    dim: c(96, 104, 128),
    accent: c(70, 110, 230),
    accent2: c(226, 70, 140),
    on_accent: c(255, 255, 255),
    play: c(30, 164, 106),
    rec: c(220, 60, 90),
    step_a: c(224, 228, 238),
    step_b: c(238, 224, 233),
    lane_alt: c(244, 246, 250),
    well: c(232, 235, 243),
    counter: c(50, 90, 210),
    solo: c(214, 160, 20),
    mute: c(226, 128, 40),
    key_white: c(255, 255, 255),
    key_black: c(40, 44, 58),
    roll_white: c(250, 251, 254),
    roll_black: c(236, 239, 246),
    roll_line: c(220, 224, 234),
};

const LYFE: Pal = Pal {
    bg: c(234, 241, 253),
    panel: c(250, 251, 255),
    card: c(226, 236, 252),
    card_hi: c(210, 226, 251),
    line: c(200, 214, 240),
    text: c(40, 46, 74),
    dim: c(100, 112, 150),
    accent: c(92, 152, 230),
    accent2: c(236, 124, 174),
    on_accent: c(255, 255, 255),
    play: c(72, 186, 140),
    rec: c(236, 98, 136),
    step_a: c(216, 230, 251),
    step_b: c(251, 222, 236),
    lane_alt: c(243, 247, 254),
    well: c(255, 255, 255),
    counter: c(76, 132, 218),
    solo: c(236, 176, 50),
    mute: c(240, 146, 86),
    key_white: c(255, 255, 255),
    key_black: c(64, 72, 108),
    roll_white: c(250, 252, 255),
    roll_black: c(236, 242, 252),
    roll_line: c(218, 228, 246),
};

fn pal() -> Pal {
    match crate::theme::palette() {
        crate::theme::Palette::Dark => DARK,
        crate::theme::Palette::Light => LIGHT,
        crate::theme::Palette::Lyfe => LYFE,
        crate::theme::Palette::LyfeDark => LYFE_DARK,
    }
}

const STEP_W: f32 = 22.0;
const STEP_H: f32 = 28.0;
const STEP_GAP: f32 = 3.0;
const GROUP_GAP: f32 = 7.0;
const ROW_GAP: f32 = 6.0;
const NAME_W: f32 = 112.0;
const LANE_H: f32 = 40.0;
const LANE_HEAD_W: f32 = 84.0;
const RULER_H: f32 = 24.0;
/// These views handle drags themselves (painting steps, moving clips and notes): never scroll on drag,
/// even on a touch screen.
const NO_DRAG_SCROLL: egui::containers::scroll_area::ScrollSource = egui::containers::scroll_area::ScrollSource {
    drag: egui::containers::scroll_area::DragScroll::Never,
    ..egui::containers::scroll_area::ScrollSource::ALL
};

/// Drum Synth voices offered when adding or changing a channel.
const DRUM_VOICES: &[(&str, u8)] = &[
    ("Kick", 36),
    ("Snare", 38),
    ("Clap", 39),
    ("Closed Hat", 42),
    ("Open Hat", 46),
    ("Low Tom", 45),
    ("Mid Tom", 48),
    ("High Tom", 50),
    ("Crash", 49),
    ("Ride", 51),
];

/// Per-window view state, kept in egui's memory.
#[derive(Clone, Default)]
struct View {
    /// Playlist pixels per bar.
    bar_px: f32,
    /// What a step drag paints: `Some(true)` turns steps on, `Some(false)` off.
    paint: Option<bool>,
    /// The playlist clip being dragged: (placement, grab offset in bars, lane offset).
    drag: Option<(u64, f32, f32)>,
    /// The channel being renamed, and the text so far.
    rename_channel: Option<(u64, String)>,
    /// The pattern being renamed, and the text so far.
    rename_pattern: Option<(u64, String)>,
    /// The channel selected in the rack.
    selected: Option<u64>,
    /// The channel whose piano roll is open.
    piano: Option<u64>,
    /// Piano roll: length of new notes, in ticks (0 = one step).
    note_len: u32,
    /// Piano roll: the note being dragged (index, resizing?, grab offset in ticks, grab offset in keys).
    note_drag: Option<(usize, bool, i64, i32)>,
    /// Piano roll: scale highlight (root 0..=11, 0 none / 1 major / 2 minor).
    scale: (u8, u8),
    /// Piano roll: chord stamp (0 single note, 1 major, 2 minor, 3 seventh).
    chord: u8,
    slide: bool,
    /// Piano roll zoom: row height and step width in points (0 = default).
    pr_key_h: f32,
    pr_step_w: f32,
    /// Piano roll tool: draw, paint or delete.
    pr_tool: u8,
    /// The key under the pointer in the piano roll last frame (for the chord hint).
    pr_hover_key: Option<u8>,
    /// Selected piano-roll notes (indices), for the channel and note count they were picked in.
    pr_sel: Vec<usize>,
    pr_sel_for: (u64, usize),
    /// The channel whose settings window is open (clicking a channel in the rack opens it).
    settings: Option<u64>,
    /// The mixer track whose effect slots show beside the mixer, and the slot showing its knobs.
    mix_sel: Option<u64>,
    fx_open: Option<(u64, usize)>,
    /// Piano roll: drawn notes land on the scale.
    snap_scale: bool,
    /// Piano roll: where a Ctrl+drag selection box started.
    pr_box: Option<Pos2>,
    browser: samples::Browser,
    /// Notes being tried out.
    keys: keys::Keys,
    /// Panels the user closed with the top-bar toggles.
    hide_browser: bool,
    /// The channel rack window (open at start, like a pattern DAW's).
    hide_rack: bool,
    /// The mixer window.
    show_mixer: bool,
    /// Set once the first frame has chosen the panels for the window size.
    laid_out: bool,
}

impl View {
    /// Whether drawn notes are being kept in the scale.
    fn snaps(&self) -> bool {
        self.snap_scale && self.scale.1 != 0
    }

    /// The key a note drawn at `key` gets.
    fn lands_on(&self, key: u8) -> u8 {
        if self.snaps() { snap_to_scale(key, self.scale) } else { key }
    }
}

/// The cached Beat and the session revision it was read at.
#[derive(Clone, Default)]
struct Cache {
    revision: u64,
    beat: Option<Beat>,
}

thread_local! {
    /// The session before a multi-frame gesture (painting steps, dragging tempo) began: the whole
    /// gesture becomes one Undo step.
    static STROKE: RefCell<Option<(String, Arc<Session>)>> = const { RefCell::new(None) };
}

/// Something the user asked for this frame, applied after drawing.
enum Action {
    Edit(&'static str, Box<dyn FnOnce(&mut Beat)>),
    /// Like `Edit`, but part of a gesture: the Undo step is recorded when the gesture ends.
    Stroke(&'static str, Box<dyn FnOnce(&mut Beat)>),
    EndStroke,
    Transport(TransportRequest),
    Tempo(f64),
    Mixer(TrackId, MixerChange),
    LoadSample(u64),
    /// Start over from a genre template.
    Template(&'static str),
    /// New Sampler channels from dropped audio files (absolute paths).
    SampleChannels(Vec<String>),
    /// Something dragged from the browser and dropped on the playlist at (lane, bar): it gets a
    /// channel and a new pattern of its own, placed there.
    DropOnPlaylist(BrowserItem, u16, u32),
    /// Something dragged from the browser and dropped in the pattern list: a new pattern with just it.
    DropOnPatterns(BrowserItem),
    /// Something dragged from the browser and dropped on a pattern (in the list, or its clip in the
    /// playlist): the instrument joins that pattern.
    AddToPattern(u64, BrowserItem),
    /// Something dragged from the browser and dropped on a channel in the rack: the channel takes
    /// the new sound and keeps its steps and notes.
    SwapSound(u64, BrowserItem),
    /// Move the playhead to a song tick (Song mode) or a tick of the looping pattern.
    LocateTick(i64),
    /// A MIDI file as a new pattern, placed at (lane, bar) when dropped on the playlist.
    ImportMidi(String, Option<(u16, u32)>),
    /// An FL Studio project, rebuilt as this beat.
    ImportFlp(String),
    /// Ask for a file of this kind and bring it in.
    PickImport(DropKind),
    /// Render the song to an audio file (opens the Bounce dialog over the whole song).
    Export,
    /// A change to a track's instrument settings or effect slots.
    Fx(TrackId, FxChange),
    /// Give the project a Master track (the mixer's first strip) if it has none.
    EnsureMaster,
    /// Piano roll full screen on or off (remembered for next time).
    PianoFull(bool),
    /// Switch the palette (Lyfe, Light, Dark, System).
    Theme(crate::theme::ThemeMode),
}

#[derive(Clone, Copy)]
enum MixerChange {
    Volume(f32),
    Pan(f32),
    Mute(bool),
    Solo(bool),
}

/// Where the playlist grid was drawn last frame (for tests and tools).
pub(crate) fn playlist_rect_id() -> egui::Id {
    egui::Id::unique("lyfe-beat-playlist-rect")
}

fn view_id() -> egui::Id {
    egui::Id::unique("lyfe-beat-view")
}

thread_local! {
    /// An F-key pressed for a panel (F5 playlist, F6 rack, F7 piano roll, F8 browser, F9 mixer).
    static PANEL_KEY: std::cell::Cell<Option<egui::Key>> = const { std::cell::Cell::new(None) };
    /// A channel whose piano roll should open next frame (an instrument just dropped on the playlist).
    static OPEN_PIANO: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    /// A browser sound is over a swap target this frame (the rack then doesn't light up whole).
    static SWAP_HOVER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// What letting go of the dragged browser sound will do, shown beside the pointer.
    static DROP_SAYS: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Where the playlist was last drawn: its whole grid, the part on screen, and pixels per bar.
    static PLAYLIST_AT: std::cell::Cell<Option<(Rect, Rect, f32)>> = const { std::cell::Cell::new(None) };
}

/// Something being dragged out of the browser.
#[derive(Clone, Debug)]
enum BrowserItem {
    /// A built-in sound: (channel name, sound).
    Sound(String, Sound),
    /// An audio file from the sample library (absolute path).
    File(String),
}

impl BrowserItem {
    fn name(&self) -> String {
        match self {
            BrowserItem::Sound(name, _) => name.clone(),
            BrowserItem::File(path) => std::path::Path::new(path).file_stem().and_then(|x| x.to_str()).unwrap_or("Sample").to_string(),
        }
    }

    /// The sound a channel made from it has, and the file to load into it.
    fn into_sound(self) -> (Sound, Option<String>) {
        match self {
            BrowserItem::Sound(_, sound) => (sound, None),
            BrowserItem::File(path) => (Sound::Sample, Some(path)),
        }
    }
}

/// Lets a browser row be dragged out: into the playlist (a new pattern with it) or the rack.
fn drag_out(resp: &egui::Response, item: impl FnOnce() -> BrowserItem) {
    if resp.drag_started() {
        egui::DragAndDrop::set_payload(&resp.ctx, item());
    }
    if resp.hovered() && !resp.dragged() {
        resp.ctx.set_cursor_icon(egui::CursorIcon::Grab);
    }
}

/// A place a browser sound can be dropped. While one is dragged over `r` it pulses and shows
/// `says` (what letting go will do); let go and `drop` makes it happen. Returns whether one is
/// dragged over `r`.
fn drop_target(ui: &Ui, r: Rect, says: impl FnOnce(&str) -> String, drop: impl FnOnce(BrowserItem) -> Action, actions: &mut Vec<Action>) -> bool {
    let ctx = ui.ctx();
    let Some(item) = egui::DragAndDrop::payload::<BrowserItem>(ctx) else { return false };
    let Some(pos) = ctx.pointer_latest_pos() else { return false };
    if !r.contains(pos) || !ui.clip_rect().contains(pos) || ctx.layer_id_at(pos) != Some(ui.layer_id()) {
        return false;
    }
    let pulse = 0.5 + 0.5 * (ctx.input(|i| i.time) as f32 * 6.0).sin();
    let painter = ui.painter().with_clip_rect(ui.clip_rect());
    painter.rect_filled(r, CornerRadius::same(6), pal().accent.gamma_multiply(0.15 + 0.2 * pulse));
    painter.rect_stroke(r.expand(pulse * 2.0), CornerRadius::same(6), Stroke::new(2.0, pal().accent), StrokeKind::Outside);
    DROP_SAYS.with(|s| *s.borrow_mut() = Some(says(&item.name())));
    ctx.request_repaint();
    SWAP_HOVER.with(|h| h.set(true));
    if ctx.input(|i| i.pointer.any_released())
        && let Some(item) = egui::DragAndDrop::take_payload::<BrowserItem>(ctx)
    {
        actions.push(drop((*item).clone()));
    }
    true
}

/// Dropping a browser sound on pattern `p` (its row in the list, or its clip) adds it there.
fn pattern_drop(ui: &Ui, r: Rect, p: &Pattern, actions: &mut Vec<Action>) -> bool {
    let pid = p.id;
    drop_target(ui, r, |name| format!("Add {name} to {}", p.name), |item| Action::AddToPattern(pid, item), actions)
}

/// Pressing the mouse wheel and dragging moves around a scroll area.
fn middle_pan(ui: &Ui) {
    let (down, delta, pos) = ui.input(|i| (i.pointer.middle_down(), i.pointer.delta(), i.pointer.latest_pos()));
    if down && pos.is_some_and(|p| ui.clip_rect().contains(p)) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        if delta != egui::Vec2::ZERO {
            ui.scroll_with_delta(delta);
        }
    }
}

/// Ctrl+mouse wheel over this part of the window: how much to zoom (1.0 for none).
fn wheel_zoom(ui: &Ui) -> f32 {
    if !ui.rect_contains_pointer(ui.max_rect()) {
        return 1.0;
    }
    ui.ctx().input(|i| {
        let wheel = if i.modifiers.command { 1.0 + (i.smooth_scroll_delta.y + i.smooth_scroll_delta.x) / 400.0 } else { 1.0 };
        i.zoom_delta() * wheel
    })
}

/// A name being edited in place: focused when it opens, kept on Enter or a click elsewhere,
/// dropped on Escape. Returns `Some(keep)` when the edit is over.
fn rename_done(ui: &Ui, r: &egui::Response, key: egui::Id) -> Option<bool> {
    if !ui.ctx().data(|d| d.get_temp::<bool>(key)).unwrap_or(false) {
        r.request_focus();
        ui.ctx().data_mut(|d| d.insert_temp(key, true));
        return None;
    }
    if r.has_focus() && !r.clicked_elsewhere() {
        return None;
    }
    ui.ctx().data_mut(|d| d.remove::<bool>(key));
    Some(!ui.input(|i| i.key_pressed(egui::Key::Escape)))
}

/// While something from the browser is being dragged: its name follows the pointer.
fn drag_ghost(ctx: &egui::Context) {
    let Some(item) = egui::DragAndDrop::payload::<BrowserItem>(ctx) else { return };
    let Some(pos) = ctx.pointer_latest_pos() else { return };
    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("beat_drag_ghost")));
    let text = DROP_SAYS.with(|s| s.borrow_mut().take()).unwrap_or_else(|| item.name());
    let galley = painter.layout_no_wrap(text, FontId::proportional(13.0), pal().on_accent);
    let r = Rect::from_min_size(pos + vec2(14.0, 8.0), galley.size() + vec2(20.0, 10.0));
    painter.rect_filled(r, CornerRadius::same(6), pal().accent.gamma_multiply(0.92));
    painter.galley(r.min + vec2(10.0, 5.0), galley, pal().on_accent);
}

/// Called by the shortcut handler for F5–F9 while this window is showing.
pub(crate) fn panel_key(key: egui::Key) {
    PANEL_KEY.with(|k| k.set(Some(key)));
}

/// Opens the piano roll on the selected instrument (or the first one that plays notes), or closes it.
fn toggle_piano(b: &Beat, view: &mut View) {
    view.piano = match view.piano {
        Some(_) => None,
        None => view
            .selected
            .and_then(|id| b.channel(id))
            .filter(|c| c.sound.pitched())
            .or_else(|| b.channels.iter().find(|c| c.sound.pitched()))
            .map(|c| c.id),
    };
}

pub fn show(app: &mut SoundApp, ui: &mut Ui) {
    // A new, empty project starts with a playable beat.
    if !beat::has_beat(app.engine.session()) && beat::is_blank(app.engine.session()) {
        beat::edit(app.engine.session_mut(), |_| {});
        app.engine.mark_clean();
    }
    let ctx = ui.ctx().clone();
    SWAP_HOVER.with(|h| h.set(false));
    DROP_SAYS.with(|s| *s.borrow_mut() = None);
    let mut view: View = ctx.data_mut(|d| d.get_temp::<View>(view_id())).unwrap_or_default();
    if view.bar_px <= 0.0 {
        view.bar_px = 96.0;
    }
    let beat = cached_beat(app, &ctx);
    let mut actions = Vec::new();

    // The browser opens by itself only when the window has room for it next to the playlist.
    if !view.laid_out {
        view.laid_out = true;
        view.hide_browser = ui.available_width() < 1700.0;
    }
    let p = pal();
    egui::Panel::top("beat_top")
        .exact_size(56.0)
        .frame(egui::Frame::NONE.fill(p.panel).stroke(Stroke::new(1.0, p.line)).inner_margin(egui::Margin::symmetric(12, 8)))
        .show(ui, |ui| {
            top_bar(app, ui, beat.as_ref(), &mut view, &mut actions);
        });
    match beat {
        None => {
            egui::CentralPanel::default().frame(egui::Frame::NONE.fill(p.bg)).show(ui, |ui| {
                no_beat(ui, beat::has_beat(app.engine.session()), &mut actions);
            });
        }
        Some(b) => {
            if let Some(cid) = OPEN_PIANO.with(std::cell::Cell::take)
                && b.channel(cid).is_some_and(|c| c.sound.pitched())
            {
                view.piano = Some(cid);
            }
            if let Some(key) = PANEL_KEY.with(std::cell::Cell::take) {
                match key {
                    egui::Key::F5 => {
                        view.hide_rack = true;
                        view.piano = None;
                        view.show_mixer = false;
                    }
                    egui::Key::F6 => view.hide_rack = !view.hide_rack,
                    egui::Key::F7 => toggle_piano(&b, &mut view),
                    egui::Key::F8 => view.hide_browser = !view.hide_browser,
                    _ => view.show_mixer = !view.show_mixer,
                }
            }
            if view.hide_browser {
                samples::stop_preview();
            } else {
                egui::Panel::left("beat_browser").resizable(true).default_size(250.0).size_range(190.0..=520.0).frame(outer()).show(ui, |ui| {
                    card(ui, |ui| browser(app, ui, &mut view, &mut actions));
                });
            }
            egui::Panel::left("beat_patterns").exact_size(170.0).frame(outer()).show(ui, |ui| {
                card(ui, |ui| pattern_list(ui, &b, &mut view, &mut actions));
            });
            // The playlist fills the window; the channel rack, piano roll and mixer open over it.
            let area = egui::CentralPanel::default()
                .frame(outer())
                .show(ui, |ui| {
                    card(ui, |ui| playlist(app, ui, &b, &mut view, &mut actions));
                })
                .response
                .rect;
            panel_windows(app, &ctx, area, &b, &mut view, &mut actions);
            drag_ghost(&ctx);
            claim_file_drops(app, &ctx, &mut actions);
        }
    }
    // A gesture ends when no button is held.
    if ctx.input(|i| !i.pointer.any_down()) {
        view.paint = None;
        if STROKE.with(|s| s.borrow().is_some()) {
            actions.push(Action::EndStroke);
        }
    }
    // A sound just picked is heard once, so you can tell what you got.
    // A drum dropped on a pattern is written in the rack, so it opens (instruments open the piano roll).
    if actions
        .iter()
        .any(|a| matches!(a, Action::DropOnPatterns(BrowserItem::Sound(_, s)) | Action::AddToPattern(_, BrowserItem::Sound(_, s)) if !s.pitched()))
    {
        view.hide_rack = false;
    }
    let before = actions.iter().any(keys::picks_sound).then(|| cached_beat(app, &ctx)).flatten();
    apply(app, actions);
    let now = cached_beat(app, &ctx);
    if let (Some(before), Some(after)) = (before, &now) {
        let before: Vec<(u64, Sound)> = before.channels.into_iter().map(|c| (c.id, c.sound)).collect();
        if let Some(id) = keys::changed(&before, after) {
            view.keys.hear(id, ctx.input(|i| i.time));
        }
    }
    view.keys.send(app, &ctx, now.as_ref());
    ctx.data_mut(|d| d.insert_temp(view_id(), view));
}

/// The channel rack, piano roll and mixer: windows over the playlist that open when you click
/// into a pattern or a channel (or with F6, F7 and F9), move and resize freely, and close with ×.
fn panel_windows(app: &mut SoundApp, ctx: &egui::Context, area: Rect, b: &Beat, view: &mut View, actions: &mut Vec<Action>) {
    let p = pal();
    let frame = egui::Frame::window(&ctx.global_style())
        .fill(p.panel)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::same(10));
    let area = area.shrink(4.0);
    if !view.hide_rack {
        let name = b.pattern(b.current).map_or_else(String::new, |p| p.name.clone());
        let rows = b.channels.len() as f32 * (STEP_H + ROW_GAP) + 120.0;
        let size = vec2(rack_width(b).min(area.width() - 60.0), rows.min(area.height() - 70.0));
        let mut open = true;
        let shown = egui::Window::new(format!("Channel rack  \u{00B7}  {name}"))
            .id(egui::Id::unique("beat_rack_window"))
            .open(&mut open)
            .frame(frame)
            .constrain_to(area)
            // Lower right, clear of the song's first bars where you click clips to open them.
            .default_pos((area.max - size - vec2(28.0, 28.0)).max(area.min + vec2(28.0, 40.0)))
            .default_size(size)
            .collapsible(false)
            .resizable(true)
            .show(ctx, |ui| channel_rack(app, ui, b, view, actions));
        if let Some(w) = shown {
            claim_sample_drops(app, ctx, w.response.rect, actions);
            rack_drop(ctx, &w.response, actions);
        }
        if !open {
            view.hide_rack = true;
        }
    }
    if let Some((c, pat)) = piano_target(b, view) {
        let mut open = true;
        let full = app.ui.piano_full;
        // Full screen is a window of its own, so the floating one keeps its place and size.
        let window = egui::Window::new(format!("Piano roll  \u{00B7}  {}  \u{00B7}  {}", c.name, pat.name))
            .id(egui::Id::unique(if full { "beat_piano_full" } else { "beat_piano_window" }))
            .open(&mut open)
            .frame(frame)
            .constrain_to(area)
            .collapsible(false);
        let window = if full {
            window.fixed_rect(area).resizable(false)
        } else {
            window
                .default_pos(area.min + vec2(70.0, 70.0))
                .default_size(vec2((area.width() * 0.84).min(1400.0), (area.height() * 0.74).max(320.0)))
                .resizable(true)
        };
        window.show(ctx, |ui| piano_roll(app, ui, b, view, actions));
        if !open {
            view.piano = None;
        }
    }
    if let Some(c) = view.settings.and_then(|id| b.channel(id)).cloned() {
        let mut open = true;
        let sound = sound_title(&c.sound);
        let title = if c.name == sound { sound } else { format!("{}  \u{00B7}  {sound}", c.name) };
        egui::Window::new(title)
            .id(egui::Id::unique("beat_channel_settings"))
            .open(&mut open)
            .frame(frame)
            .constrain_to(area)
            .default_pos(area.min + vec2(90.0, 30.0))
            .default_size(vec2((area.width() * 0.78).clamp(520.0, 1240.0).min(area.width() - 40.0), (area.height() * 0.84).clamp(380.0, 860.0)))
            .max_width(area.width() - 20.0)
            .collapsible(false)
            .resizable(true)
            .show(ctx, |ui| fx::channel_settings(app, ui, &c, view, actions));
        if !open {
            view.settings = None;
        }
    } else {
        view.settings = None;
    }
    if view.show_mixer {
        let mut open = true;
        let width = (b.channels.len() as f32 + 1.0) * 88.0 + 60.0 + 330.0;
        egui::Window::new("Mixer")
            .id(egui::Id::unique("beat_mixer_window"))
            .open(&mut open)
            .frame(frame)
            .constrain_to(area)
            .default_pos(pos2(area.left() + 40.0, area.bottom() - 270.0))
            .default_size(vec2(width.min(area.width() - 80.0), 330.0))
            .collapsible(false)
            .resizable(true)
            .show(ctx, |ui| mixer_strip(app, ui, b, view, actions));
        if !open {
            view.show_mixer = false;
        }
    }
}

/// The Beat window's menu bar, laid out like a pattern DAW's (File, Edit, Add, Patterns, View,
/// Options, Help) instead of the Studio window's long recording-studio menus.
pub(crate) fn menu_bar(app: &mut SoundApp, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    let mut view: View = ctx.data_mut(|d| d.get_temp::<View>(view_id())).unwrap_or_default();
    let beat = cached_beat(app, &ctx);
    let mut actions = Vec::new();
    let t = crate::theme::Tokens::current();
    let enabled = !app.ui.show_preferences;
    egui::Panel::top("menu_bar").exact_size(24.0).frame(egui::Frame::NONE.fill(t.menu_bar).inner_margin(egui::Margin::symmetric(8, 2))).show(
        ui,
        |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.add_enabled_ui(enabled, |ui| {
                    ui.menu_button("File", |ui| {
                        menu_path(app, ui, "File > New...", "New project…");
                        menu_path(app, ui, "File > Open > Session...", "Open…");
                        crate::recent::menu(app, ui);
                        menu_path(app, ui, "File > Save Session", "Save");
                        menu_path(app, ui, "File > Save Session As...", "Save as…");
                        ui.separator();
                        for (label, kind) in [
                            ("Import audio as channels…", DropKind::Audio),
                            ("Import MIDI as a pattern…", DropKind::Midi),
                            ("Import FL Studio project…", DropKind::FlStudio),
                        ] {
                            if ui.add_enabled(beat.is_some(), egui::Button::new(label)).clicked() {
                                actions.push(Action::PickImport(kind));
                                ui.close();
                            }
                        }
                        ui.menu_button("Export", |ui| {
                            if ui.add_enabled(beat.is_some(), egui::Button::new("Song as audio (WAV, MP3, …)")).clicked() {
                                actions.push(Action::Export);
                                ui.close();
                            }
                            menu_path(app, ui, "File > Export > MIDI...", "MIDI file…");
                        });
                        ui.separator();
                        if ui.button("Quit").clicked() {
                            let _ = crate::dialogs::run_or_ask(app, "app.quit", serde_json::json!({}));
                        }
                    });
                    ui.menu_button("Edit", |ui| {
                        for (id, fallback) in [("edit.undo", "Undo"), ("edit.redo", "Redo")] {
                            let label = crate::menus::live_label(app, Some(id)).unwrap_or_else(|| fallback.to_string());
                            let shortcut = crate::menus::shortcut_for(id).unwrap_or("");
                            let btn = egui::Button::new(label).shortcut_text(crate::shortcuts::display_shortcut(shortcut, ui.ctx().os().is_mac()));
                            let can = if id == "edit.undo" { app.engine.undo_label().is_some() } else { app.engine.redo_label().is_some() };
                            if ui.add_enabled(can, btn).clicked() {
                                crate::menus::invoke_menu(app, id, if id == "edit.undo" { "Edit > Undo" } else { "Edit > Redo" });
                                ui.close();
                            }
                        }
                    });
                    if let Some(b) = &beat {
                        ui.menu_button("Add", |ui| {
                            ui.label(egui::RichText::new("Instruments").color(pal().dim));
                            if let Some((name, sound)) = instrument_menus(ui) {
                                actions.push(Action::Edit("Add Channel", Box::new(move |b| add_channel(b, name, sound))));
                            }
                            if ui.button("808 Bass").clicked() {
                                actions.push(Action::Edit("Add Channel", Box::new(|b| add_channel(b, "808 Bass", Sound::Bass808))));
                                ui.close();
                            }
                            if ui.button("Synth").clicked() {
                                actions.push(Action::Edit("Add Channel", Box::new(|b| add_channel(b, "Synth", Sound::Synth { root: 48 }))));
                                ui.close();
                            }
                            if ui.button("Sampler (your own sound)").clicked() {
                                actions.push(Action::Edit("Add Channel", Box::new(|b| add_channel(b, "Sample", Sound::Sample))));
                                ui.close();
                            }
                            ui.menu_button("Drums", |ui| {
                                for &(name, note) in DRUM_VOICES {
                                    if ui.button(name).clicked() {
                                        actions.push(Action::Edit("Add Channel", Box::new(move |b| add_channel(b, name, Sound::Drum { note }))));
                                        ui.close();
                                    }
                                }
                            });
                        });
                        ui.menu_button("Patterns", |ui| {
                            if ui.button("New pattern").clicked() {
                                actions.push(Action::Edit(
                                    "New Pattern",
                                    Box::new(|b| {
                                        let id = b.add_pattern(None);
                                        b.current = id;
                                    }),
                                ));
                                ui.close();
                            }
                            let from = b.current;
                            if ui.button("Clone pattern").clicked() {
                                actions.push(Action::Edit(
                                    "Clone Pattern",
                                    Box::new(move |b| {
                                        let id = b.add_pattern(Some(from));
                                        b.current = id;
                                    }),
                                ));
                                ui.close();
                            }
                            ui.separator();
                            for p in &b.patterns {
                                let id = p.id;
                                if ui.selectable_label(p.id == b.current, &p.name).clicked() {
                                    actions.push(Action::Edit("Select Pattern", Box::new(move |b| b.current = id)));
                                    ui.close();
                                }
                            }
                            ui.separator();
                            if ui.selectable_label(!b.song_mode, "Play the pattern (loop)").clicked() && b.song_mode {
                                actions.push(Action::Edit("Pattern Mode", Box::new(|b| b.song_mode = false)));
                            }
                            if ui.selectable_label(b.song_mode, "Play the song (playlist)").clicked() && !b.song_mode {
                                actions.push(Action::Edit("Song Mode", Box::new(|b| b.song_mode = true)));
                            }
                        });
                    }
                    ui.menu_button("View", |ui| {
                        ui.label(egui::RichText::new("F5 playlist · F6 rack · F7 piano roll · F8 browser · F9 mixer").color(pal().dim).small());
                        let mut shown = !view.hide_browser;
                        if tick_box(ui, &mut shown, "Browser").changed() {
                            view.hide_browser = !shown;
                        }
                        let mut shown = !view.hide_rack;
                        if tick_box(ui, &mut shown, "Channel rack").changed() {
                            view.hide_rack = !shown;
                        }
                        let mut shown = view.piano.is_some();
                        if tick_box(ui, &mut shown, "Piano roll").changed()
                            && let Some(b) = &beat
                        {
                            toggle_piano(b, &mut view);
                        }
                        let mut shown = view.show_mixer;
                        if tick_box(ui, &mut shown, "Mixer").changed() {
                            view.show_mixer = shown;
                        }
                    });
                    ui.menu_button("Options", |ui| {
                        ui.menu_button("Theme", |ui| {
                            let now = app.ui.theme;
                            for mode in crate::theme::ThemeMode::ALL {
                                if ui.selectable_label(now == mode, mode.label()).clicked() {
                                    actions.push(Action::Theme(mode));
                                    ui.close();
                                }
                            }
                        });
                        menu_path(app, ui, "Setup > Playback Engine...", "Audio settings…");
                        menu_path(app, ui, "Setup > MIDI > MIDI Input Devices...", "MIDI settings…");
                        ui.separator();
                        if ui.button("Preferences…").clicked() {
                            let _ = app.run("setup.preferences", serde_json::json!({"value": true}));
                            ui.close();
                        }
                    });
                    ui.menu_button("Help", |ui| {
                        if ui.button("About Lyfe Music").clicked() {
                            app.ui.show_about = true;
                            ui.close();
                        }
                        if app.update_services_allowed() && ui.button("Check for updates…").clicked() {
                            let _ = app.run("app.checkForUpdates", serde_json::json!({}));
                            ui.close();
                        }
                        if ui.button("Project info").clicked() {
                            app.ui.show_session_info = true;
                            ui.close();
                        }
                    });
                });
                let title = format!("{}{}", app.engine.session().name, if app.engine.is_dirty() { " *" } else { "" });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(title).color(t.text_dim));
                });
            });
        },
    );
    ctx.data_mut(|d| d.insert_temp(view_id(), view));
    apply(app, actions);
}

/// A menu item that runs the command behind a Studio-menu path, under a friendlier name.
fn menu_path(app: &mut SoundApp, ui: &mut Ui, path: &str, label: &str) {
    let extra = crate::menus::ui_aliases();
    let id = crate::menus::command_for_path(path, &extra);
    let (enabled, _) = crate::menus::item_state(app, path, id.as_deref());
    let shortcut = id.as_deref().and_then(crate::menus::shortcut_for).unwrap_or("");
    let btn = egui::Button::new(label).shortcut_text(crate::shortcuts::display_shortcut(shortcut, ui.ctx().os().is_mac()));
    if ui.add_enabled(enabled && id.is_some(), btn).clicked()
        && let Some(id) = id
    {
        crate::menus::invoke_menu(app, &id, path);
        ui.close();
    }
}

fn cached_beat(app: &SoundApp, ctx: &egui::Context) -> Option<Beat> {
    let id = egui::Id::unique("lyfe-beat-cache");
    let rev = app.engine.revision;
    let cache: Cache = ctx.data_mut(|d| d.get_temp::<Cache>(id)).unwrap_or_default();
    if cache.revision == rev && cache.beat.is_some() {
        return cache.beat;
    }
    let beat = beat::load(app.engine.session());
    ctx.data_mut(|d| d.insert_temp(id, Cache { revision: rev, beat: beat.clone() }));
    beat
}

fn apply(app: &mut SoundApp, actions: Vec<Action>) {
    for a in actions {
        match a {
            Action::Edit(label, f) => {
                let before = app.engine.session_arc();
                beat::edit(app.engine.session_mut(), f);
                app.engine.push_undo(label, before);
            }
            Action::Stroke(label, f) => {
                STROKE.with(|s| {
                    let mut s = s.borrow_mut();
                    if s.is_none() {
                        *s = Some((label.to_string(), app.engine.session_arc()));
                    }
                });
                beat::edit(app.engine.session_mut(), f);
            }
            Action::EndStroke => {
                if let Some((label, before)) = STROKE.with(|s| s.borrow_mut().take()) {
                    app.engine.push_undo(&label, before);
                }
            }
            Action::Transport(r) => app.engine.transport_requests.push(r),
            Action::Theme(mode) => {
                let _ = app.run("ui.theme", json!({"mode": mode.id()}));
            }
            Action::Tempo(bpm) => {
                STROKE.with(|s| {
                    let mut s = s.borrow_mut();
                    if s.is_none() {
                        *s = Some(("Tempo".to_string(), app.engine.session_arc()));
                    }
                });
                let s = app.engine.session_mut();
                let _ = s.tempo.set_tempo(0, bpm.clamp(20.0, 400.0));
                // Bars moved in time: put the pattern clips back on them.
                beat::edit(s, |_| {});
            }
            Action::Mixer(t, change) => {
                let label = match change {
                    MixerChange::Volume(_) => "Channel Volume",
                    MixerChange::Pan(_) => "Channel Pan",
                    MixerChange::Mute(_) => "Mute",
                    MixerChange::Solo(_) => "Solo",
                };
                // Part of a gesture: a knob drag is one Undo step, recorded on release.
                STROKE.with(|s| {
                    let mut s = s.borrow_mut();
                    if s.is_none() {
                        *s = Some((label.to_string(), app.engine.session_arc()));
                    }
                });
                if let Some(tr) = app.engine.session_mut().track_mut(t) {
                    match change {
                        MixerChange::Volume(db) => tr.mixer.volume_db = db,
                        MixerChange::Pan(p) => set_pan(&mut tr.mixer.pan, p),
                        MixerChange::Mute(m) => tr.mixer.mute = m,
                        MixerChange::Solo(s) => tr.mixer.solo = s,
                    }
                }
            }
            Action::LoadSample(channel) => load_sample(app, channel),
            Action::Template(name) => {
                let Some((mut fresh, bpm)) = beat::template(name) else { continue };
                let before = app.engine.session_arc();
                let s = app.engine.session_mut();
                // The old beat's channel tracks go: a template is a fresh start.
                if let Some(old) = beat::load(s) {
                    let gone: Vec<u64> = old.channels.iter().filter_map(|c| c.track).collect();
                    s.tracks.retain(|t| !gone.contains(&t.id.0));
                }
                let _ = s.tempo.set_tempo(0, bpm);
                beat::compile(s, &mut fresh);
                beat::store(s, &fresh);
                app.engine.push_undo("New Beat from Template", before);
            }
            Action::Export => {
                // The song plays every pattern clip; select it all, plus a bar for tails to ring out.
                let before = app.engine.session_arc();
                let mut bars = 0;
                beat::edit(app.engine.session_mut(), |b| {
                    b.song_mode = true;
                    bars = b.song_bars();
                });
                if bars == 0 {
                    app.ui.status = "Place a pattern in the playlist first".to_string();
                    continue;
                }
                let s = app.engine.session_mut();
                let range = beat::bar_range(s, 0, bars + 1);
                s.edit.selection = range;
                app.engine.push_undo("Select Song for Export", before);
                let _ = app.dialogs.open_for_command(&app.engine, "file.bounce_mix");
            }
            Action::DropOnPlaylist(item, lane, bar) => add_dropped(app, item, "Add to Playlist", |b, cid| {
                if let Some(pid) = pattern_for_drop(b, cid) {
                    b.place(pid, lane, bar);
                    b.song_mode = true;
                }
            }),
            Action::DropOnPatterns(item) => add_dropped(app, item, "New Pattern", |b, cid| {
                pattern_for_drop(b, cid);
                // It isn't in the song yet, so Play plays the pattern itself.
                b.song_mode = false;
            }),
            Action::AddToPattern(pid, item) => add_dropped(app, item, "Add to Pattern", |b, cid| {
                if let Some(p) = b.pattern_mut(pid) {
                    p.include(cid);
                    b.current = pid;
                }
            }),
            Action::SwapSound(cid, item) => {
                let name = item.name();
                let (sound, path) = item.into_sound();
                let before = app.engine.session_arc();
                beat::edit(app.engine.session_mut(), |b| {
                    let taken = b.channels.iter().filter(|c| c.id != cid && c.name.starts_with(&name)).count();
                    let new_name = if taken == 0 { name.clone() } else { format!("{name} {}", taken + 1) };
                    set_sound(b, cid, sound);
                    if let Some(ch) = b.channels.iter_mut().find(|ch| ch.id == cid) {
                        ch.name = new_name;
                    }
                });
                app.engine.push_undo("Swap Sound", before);
                if let Some(path) = path
                    && let Some(t) = beat::load(app.engine.session()).and_then(|b| b.channel(cid).and_then(|c| c.track))
                {
                    let _ = app.run("mix.sampler_load", json!({"track": t, "path": path}));
                }
            }
            Action::LocateTick(tick) => {
                let at = beat::tick_position(app.engine.session(), tick);
                app.engine.transport_requests.push(TransportRequest::Locate(at));
                // Play starts from the edit cursor, so it goes there too: the next Play starts here.
                app.engine.session_mut().edit.selection = soundcraft_time::Range::point(at);
            }
            Action::ImportMidi(path, at) => import_midi(app, &path, at),
            Action::ImportFlp(path) => import_flp(app, &path),
            Action::Fx(t, change) => fx::apply_fx(app, t, change),
            Action::EnsureMaster => {
                if !app.engine.session().tracks.iter().any(|t| t.kind == soundcraft_model::TrackKind::Master) {
                    // Opening the mixer isn't a change to save.
                    let clean = !app.engine.is_dirty();
                    let _ = app.run("track.new", json!({"kind": "master", "name": "Master"}));
                    if clean {
                        app.engine.mark_clean();
                    }
                }
            }
            Action::PianoFull(on) => {
                app.ui.piano_full = on;
                // Saved with the settings right away, like the recent list.
                app.recent_changed = true;
            }
            Action::PickImport(kind) => pick_import(app, kind),
            Action::SampleChannels(paths) => {
                for path in paths {
                    let name = std::path::Path::new(&path).file_stem().and_then(|x| x.to_str()).unwrap_or("Sample").to_string();
                    let before = app.engine.session_arc();
                    let mut new_id = 0;
                    beat::edit(app.engine.session_mut(), |b| {
                        new_id = b.new_id();
                        b.channels.push(Channel { id: new_id, name: name.clone(), sound: Sound::Sample, track: None });
                        b.current_mut().include(new_id);
                    });
                    app.engine.push_undo("Add Sample Channel", before);
                    let track = beat::load(app.engine.session()).and_then(|b| b.channel(new_id).and_then(|c| c.track));
                    if let Some(t) = track {
                        let _ = app.run("mix.sampler_load", json!({"track": t, "path": path}));
                    }
                }
            }
        }
    }
}

/// Where a track sits between left (-1) and right (1). A stereo track has a panner for each side,
/// fully apart in the middle.
fn pan_of(pan: &[f32]) -> f32 {
    if pan.is_empty() { 0.0 } else { pan.iter().sum::<f32>() / pan.len() as f32 }
}

/// Moves a track to `p`. A stereo sound keeps its width: the far side comes over to the near one,
/// instead of both folding into one spot.
fn set_pan(pan: &mut [f32], p: f32) {
    match pan {
        [left, right] => (*left, *right) = ((2.0 * p - 1.0).max(-1.0), (2.0 * p + 1.0).min(1.0)),
        _ => pan.iter_mut().for_each(|x| *x = p),
    }
}

/// Ask for an audio file and put it on the channel's Sampler.
fn load_sample(app: &mut SoundApp, channel: u64) {
    let Some(b) = beat::load(app.engine.session()) else { return };
    let Some(track) = b.channel(channel).and_then(|c| c.track) else { return };
    let Some(pick) = &app.services.pick_open else {
        app.ui.status = "Drop an audio file on the channel to load it".to_string();
        return;
    };
    let Some(path) = pick("mix.sampler_load", craft_audio::DECODE_EXTENSIONS) else { return };
    match crate::dialogs::unicode(&path) {
        Ok(path) => {
            let _ = app.run("mix.sampler_load", json!({"track": track, "path": path}));
        }
        Err(e) => app.ui.status = crate::localization::error_text(&e.to_string()),
    }
}

// ---------------------------------------------------------------------------------------------
// Top bar

/// The window background around the cards.
fn outer() -> egui::Frame {
    egui::Frame::NONE.fill(pal().bg).inner_margin(egui::Margin::same(5))
}

/// A rounded card filling its panel: the frame each part of the Beat window sits in.
fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let p = pal();
    egui::Frame::NONE
        .fill(p.panel)
        .corner_radius(CornerRadius::same(12))
        .stroke(Stroke::new(1.0, p.line))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            add(ui)
        })
        .inner
}

/// A card's title: bold text and, after it, an optional dim hint.
fn heading(ui: &mut Ui, title: &str) {
    ui.label(egui::RichText::new(title).color(pal().text).font(FontId::proportional(15.0)).strong());
}

fn pill(ui: &mut Ui, text: &str, on: bool, color: Color32) -> egui::Response {
    let p = pal();
    let font = FontId::proportional(13.0);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font.clone(), p.text);
    let size = vec2(galley.size().x + 22.0, 30.0);
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let hover = resp.hovered();
    let fill = if on {
        if hover { color.gamma_multiply(0.9) } else { color }
    } else if hover {
        p.card_hi
    } else {
        p.card
    };
    ui.painter().rect_filled(r, CornerRadius::same(15), fill);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, text, font, if on { p.on_accent } else { p.text });
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, text));
    resp
}

/// A checkbox with an outline, so it shows when it is off too.
fn tick_box(ui: &mut Ui, on: &mut bool, text: &str) -> egui::Response {
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        for s in [&mut w.inactive, &mut w.hovered, &mut w.active] {
            s.bg_stroke = Stroke::new(1.0, pal().dim);
        }
        ui.checkbox(on, text)
    })
    .inner
}

fn icon_button(ui: &mut Ui, glyph: &str, on: bool, color: Color32, tip: &str) -> egui::Response {
    let p = pal();
    let (r, resp) = ui.allocate_exact_size(vec2(36.0, 32.0), Sense::click());
    let fill = if on {
        color
    } else if resp.hovered() {
        p.card_hi
    } else {
        p.card
    };
    ui.painter().rect_filled(r, CornerRadius::same(10), fill);
    let glyph_color = if on {
        Color32::WHITE
    } else if color == p.play || color == p.rec {
        color
    } else {
        p.text
    };
    ui.painter().text(r.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(15.0), glyph_color);
    resp.on_hover_text(tip)
}

/// Two or more joined buttons, one of them on. Returns the one clicked.
fn segmented(ui: &mut Ui, labels: &[&str], on: usize, tips: &[&str]) -> Option<usize> {
    let p = pal();
    let font = FontId::proportional(13.0);
    let widths: Vec<f32> = labels.iter().map(|l| ui.painter().layout_no_wrap(l.to_string(), font.clone(), p.text).size().x + 24.0).collect();
    let (r, _) = ui.allocate_exact_size(vec2(widths.iter().sum::<f32>() + 6.0, 32.0), Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::same(16), p.card);
    let mut x = r.left() + 3.0;
    let mut clicked = None;
    for (i, (label, w)) in labels.iter().zip(&widths).enumerate() {
        let cell = Rect::from_min_size(pos2(x, r.top() + 3.0), vec2(*w, r.height() - 6.0));
        let resp = ui.interact(cell, ui.scope_id().with(("segment", label)), Sense::click());
        if i == on {
            ui.painter().rect_filled(cell, CornerRadius::same(13), p.accent);
        } else if resp.hovered() {
            ui.painter().rect_filled(cell, CornerRadius::same(13), p.card_hi);
        }
        ui.painter().text(cell.center(), Align2::CENTER_CENTER, *label, font.clone(), if i == on { p.on_accent } else { p.text });
        let resp = match tips.get(i) {
            Some(tip) => resp.on_hover_text(*tip),
            None => resp,
        };
        if resp.clicked() {
            clicked = Some(i);
        }
        x += w;
    }
    clicked
}

/// The app's mark: a pastel blue-and-pink badge (the name is in the title bar and menu).
fn logo(ui: &mut Ui) {
    let p = pal();
    let (r, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(r, CornerRadius::same(9), p.accent);
    painter.add(egui::Shape::convex_polygon(
        vec![r.right_top() + vec2(-9.0, 0.0), r.right_top(), r.right_bottom() + vec2(0.0, -9.0)],
        p.accent2,
        Stroke::NONE,
    ));
    painter.rect_filled(
        Rect::from_min_size(r.right_top() + vec2(-9.0, 0.0), vec2(9.0, 9.0)),
        CornerRadius { ne: 9, ..CornerRadius::ZERO },
        p.accent2,
    );
    // Three bars of a beat.
    for (i, h) in [10.0f32, 16.0, 7.0].into_iter().enumerate() {
        let x = r.left() + 8.0 + i as f32 * 5.5;
        painter.rect_filled(
            Rect::from_min_max(pos2(x, r.center().y + 7.0 - h), pos2(x + 3.5, r.center().y + 7.0)),
            CornerRadius::same(2),
            Color32::WHITE,
        );
    }
    let _ = ui.interact(r, ui.scope_id().with("logo"), Sense::hover()).on_hover_text("Lyfe Music");
}

/// A thin vertical rule between top-bar groups.
fn divider(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(9.0, 28.0), Sense::hover());
    ui.painter().line_segment([r.center_top(), r.center_bottom()], Stroke::new(1.0, pal().line));
}

fn top_bar(app: &SoundApp, ui: &mut Ui, b: Option<&Beat>, view: &mut View, actions: &mut Vec<Action>) {
    let p = pal();
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        logo(ui);
        ui.add_space(6.0);
        if let Some(b) = b {
            match segmented(
                ui,
                &["Pattern", "Song"],
                usize::from(b.song_mode),
                &["Loop the pattern you're editing", "Play the playlist from the start"],
            ) {
                Some(0) if b.song_mode => actions.push(Action::Edit("Pattern Mode", Box::new(|b| b.song_mode = false))),
                Some(1) if !b.song_mode => actions.push(Action::Edit("Song Mode", Box::new(|b| b.song_mode = true))),
                _ => {}
            }
        }
        divider(ui);
        let playing = app.is_playing();
        if icon_button(ui, if playing { "\u{23F8}" } else { "\u{25B6}" }, playing, p.play, "Play / Pause (Space)").clicked() {
            actions.push(Action::Transport(TransportRequest::TogglePlay));
        }
        if icon_button(ui, "\u{25A0}", false, p.card, "Stop").clicked() {
            actions.push(Action::Transport(TransportRequest::Stop));
        }
        if icon_button(ui, "\u{25CF}", app.engine.transport.recording, p.rec, "Record").clicked() {
            actions.push(Action::Transport(TransportRequest::Record));
        }
        divider(ui);
        // Position: bar.beat.
        let s = app.engine.session();
        let bb = s.tempo.bar_beat_at(app.position(), s.sample_rate);
        counter(ui, &format!("{:>3}.{}", bb.bar, bb.beat), "BAR");
        // Tempo, in a counter of its own.
        let mut bpm = s.tempo.tempo_at_tick(0);
        egui::Frame::NONE
            .fill(p.well)
            .corner_radius(CornerRadius::same(10))
            .stroke(Stroke::new(1.0, p.line))
            .inner_margin(egui::Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.label(egui::RichText::new("BPM").color(p.dim).font(FontId::proportional(10.0)));
                let r = ui
                    .add(egui::DragValue::new(&mut bpm).range(20.0..=400.0).speed(0.25).fixed_decimals(1).custom_formatter(|v, _| format!("{v:.1}")));
                if r.changed() {
                    actions.push(Action::Tempo(bpm));
                }
                r.on_hover_text("Tempo: drag or type");
            });
        if let Some(b) = b {
            ui.label(egui::RichText::new("Swing").color(p.dim).small());
            if let Some(v) = knob(ui, b.swing, 0.0, 1.0, 0.0, "Swing", |v| format!("Swing {:.0}%", v * 100.0)) {
                actions.push(Action::Stroke("Swing", Box::new(move |b| b.swing = v)));
            }
            divider(ui);
            pattern_picker(ui, b, actions);
            divider(ui);
            // Panel toggles, as in the classic pattern DAWs' toolbar.
            if pill(ui, "Browser", !view.hide_browser, p.accent).on_hover_text("Instruments, your samples and starter beats (F8)").clicked() {
                view.hide_browser = !view.hide_browser;
            }
            if pill(ui, "Rack", !view.hide_rack, p.accent).on_hover_text("Channel rack: the step sequencer (F6)").clicked() {
                view.hide_rack = !view.hide_rack;
            }
            if pill(ui, "Piano", view.piano.is_some(), p.accent2).on_hover_text("Piano roll of the selected instrument (F7)").clicked() {
                toggle_piano(b, view);
            }
            if pill(ui, "Mixer", view.show_mixer, p.accent).on_hover_text("Volume, pan, mute and solo per channel (F9)").clicked() {
                view.show_mixer = !view.show_mixer;
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if b.is_some() && pill(ui, "Export", true, p.accent2).on_hover_text("Save the whole song as an audio file (WAV, MP3, …)").clicked() {
                actions.push(Action::Export);
            }
            let now = app.ui.theme;
            egui::ComboBox::from_id_salt("beat_theme")
                .selected_text(now.label())
                .width(128.0)
                .show_ui(ui, |ui| {
                    for mode in crate::theme::ThemeMode::ALL {
                        if ui.selectable_label(now == mode, mode.label()).on_hover_text(mode.about()).clicked() && now != mode {
                            actions.push(Action::Theme(mode));
                        }
                    }
                })
                .response
                .on_hover_text("Theme: Dark, Light, Lyfe Synch Dark or Lyfe Synch Light");
            if b.is_some() {
                egui::ComboBox::from_id_salt("beat_new")
                    .selected_text("New beat")
                    .width(96.0)
                    .show_ui(ui, |ui| {
                        ui.label(egui::RichText::new("Start from a style (you can undo this)").color(p.dim).small());
                        for &(name, bpm, about) in beat::TEMPLATES {
                            if ui.selectable_label(false, format!("{name}  ·  {bpm:.0} BPM")).on_hover_text(about).clicked() {
                                actions.push(Action::Template(name));
                            }
                        }
                    })
                    .response
                    .on_hover_text("Start a new beat from a style");
            }
        });
    });
}

fn counter(ui: &mut Ui, text: &str, label: &str) {
    let p = pal();
    let (r, _) = ui.allocate_exact_size(vec2(92.0, 34.0), Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::same(10), p.well);
    ui.painter().rect_stroke(r, CornerRadius::same(10), Stroke::new(1.0, p.line), StrokeKind::Inside);
    ui.painter().text(pos2(r.left() + 9.0, r.center().y), Align2::LEFT_CENTER, label, FontId::proportional(10.0), p.dim);
    ui.painter().text(pos2(r.right() - 9.0, r.center().y), Align2::RIGHT_CENTER, text, FontId::monospace(16.0), p.counter);
}

fn pattern_picker(ui: &mut Ui, b: &Beat, actions: &mut Vec<Action>) {
    let current = b.pattern(b.current);
    let name = current.map_or_else(|| "Pattern".to_string(), |p| p.name.clone());
    if let Some(p) = current {
        let (sw, _) = ui.allocate_exact_size(vec2(10.0, 22.0), Sense::hover());
        ui.painter().rect_filled(Rect::from_center_size(sw.center(), vec2(10.0, 10.0)), CornerRadius::same(3), crate::theme::rgb(p.color));
    }
    let label = ui.label(egui::RichText::new("Pattern").color(pal().dim));
    egui::ComboBox::from_id_salt("beat_pattern_pick")
        .selected_text(name)
        .width(120.0)
        .show_ui(ui, |ui| {
            for p in &b.patterns {
                let id = p.id;
                if ui.selectable_label(p.id == b.current, &p.name).clicked() {
                    actions.push(Action::Edit("Select Pattern", Box::new(move |b| b.current = id)));
                }
            }
        })
        .response
        .labelled_by(label.id);
    if icon_button(ui, "+", false, pal().card, "New pattern").clicked() {
        actions.push(Action::Edit(
            "New Pattern",
            Box::new(|b| {
                let id = b.add_pattern(None);
                b.current = id;
            }),
        ));
    }
}

// ---------------------------------------------------------------------------------------------
// Browser

/// One clickable row in the browser: a colour dot, the name and a dim tag on the right.
fn browser_row(ui: &mut Ui, name: &str, tag: &str, dot: Color32) -> egui::Response {
    let p = pal();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name));
    if resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(6), p.card_hi);
    }
    ui.painter().circle_filled(pos2(r.left() + 9.0, r.center().y), 3.5, dot);
    let galley = ui.painter().layout_no_wrap(tag.to_string(), FontId::proportional(10.0), p.dim);
    let tag_w = galley.size().x;
    let name_r = Rect::from_min_max(pos2(r.left() + 19.0, r.top()), pos2(r.right() - tag_w - 10.0, r.bottom()));
    ui.painter().with_clip_rect(name_r).text(pos2(name_r.left(), r.center().y), Align2::LEFT_CENTER, name, FontId::proportional(13.0), p.text);
    ui.painter().galley(pos2(r.right() - tag_w - 6.0, r.center().y - galley.size().y / 2.0), galley, p.dim);
    resp
}

/// The recorded acoustic drum kit's plugin and its pieces: (channel name, General MIDI note).
const KIT: &str = "lyfe_inst_drum_kit";
const KIT_PIECES: &[(&str, u8)] = &[
    ("Acoustic Kick", 36),
    ("Acoustic Snare", 38),
    ("Rimshot", 37),
    ("Hand Clap", 39),
    ("Closed Hat", 42),
    ("Pedal Hat", 44),
    ("Open Hat", 46),
    ("Low Tom", 41),
    ("Mid Tom", 45),
    ("High Tom", 48),
    ("Crash", 49),
    ("Ride", 51),
    ("Ride Bell", 53),
    ("Tambourine", 54),
    ("Cowbell", 56),
    ("Bongo High", 60),
    ("Bongo Low", 61),
    ("Conga", 62),
    ("Quinto", 63),
    ("Tumba", 64),
    ("Shaker", 70),
    ("Claves", 75),
    ("Woodblock", 76),
];

/// The recorded instruments by family, in menu order: (family, [(name, plugin id)]).
fn instrument_families() -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    let mut out: Vec<(&'static str, Vec<(&'static str, &'static str)>)> = Vec::new();
    let infos = soundcraft_dsp::plugins::sampled::INFOS;
    for (info, &family) in infos.iter().zip(soundcraft_dsp::plugins::sampled::GROUPS) {
        if info.id == KIT {
            continue;
        }
        match out.iter_mut().find(|(f, _)| *f == family) {
            Some((_, items)) => items.push((info.name, info.id)),
            None => out.push((family, vec![(info.name, info.id)])),
        }
    }
    out
}

/// Submenus of every recorded instrument and the acoustic drum kit. Returns
/// the channel name and sound picked.
fn instrument_menus(ui: &mut Ui) -> Option<(&'static str, Sound)> {
    let mut picked = None;
    for (family, items) in instrument_families() {
        ui.menu_button(family, |ui| {
            for (name, id) in items {
                if ui.button(name).clicked() {
                    picked = Some((name, Sound::Instrument { id: id.to_string(), note: None }));
                    ui.close();
                }
            }
        });
    }
    ui.menu_button("Acoustic Drums", |ui| {
        for &(name, note) in KIT_PIECES {
            if ui.button(name).clicked() {
                picked = Some((name, Sound::Instrument { id: KIT.to_string(), note: Some(note) }));
                ui.close();
            }
        }
    });
    picked
}

/// What a channel's sound is called, for its settings window's title.
fn sound_title(sound: &Sound) -> String {
    match sound {
        Sound::Drum { .. } => "Drum Machine".to_string(),
        Sound::Sample => "Sampler".to_string(),
        Sound::Bass808 => "808 Bass".to_string(),
        Sound::Synth { .. } => "Synth".to_string(),
        // Only in projects from before the recorded instruments.
        Sound::Keys { model: 3 } => "Synth Guitar".to_string(),
        Sound::Keys { .. } => "Lyfe Keys".to_string(),
        Sound::Instrument { id, .. } => soundcraft_dsp::plugin_info(id).map_or("Instrument", |i| i.name).to_string(),
    }
}

/// A short tag for a channel's sound in the rack.
fn sound_tag(sound: &Sound) -> &'static str {
    match sound {
        Sound::Drum { .. } => "",
        Sound::Sample => "SMP",
        Sound::Bass808 => "808",
        Sound::Synth { .. } => "SYN",
        Sound::Keys { model: 2 } => "VLN",
        Sound::Keys { model: 3 } => "GTR",
        Sound::Keys { .. } => "PNO",
        Sound::Instrument { note: Some(_), .. } => "KIT",
        Sound::Instrument { id, .. } => match soundcraft_dsp::plugins::sampled::group(id) {
            Some("Keys") => "KEY",
            Some("Strings") => "STR",
            Some("Brass") => "BRS",
            Some("Woodwinds") => "WND",
            Some("Plucked") => "PLK",
            Some("Guitars & Bass") => "GTR",
            _ => "MAL",
        },
    }
}

/// The browser panel: instruments to add, the sample library and starter beats.
fn browser(app: &mut SoundApp, ui: &mut Ui, view: &mut View, actions: &mut Vec<Action>) {
    let p = pal();
    ui.horizontal(|ui| {
        heading(ui, "Browser");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button("Hide").on_hover_text("Hide the browser").clicked() {
                view.hide_browser = true;
            }
        });
    });
    ui.label(egui::RichText::new("Drag a sound onto a pattern to add it there, or onto Patterns or the playlist to start a new one. Click adds it to the rack; click a sample to hear it.").color(p.dim).small());
    ui.add_space(4.0);
    egui::ScrollArea::vertical().id_salt("beat_browser_scroll").auto_shrink([false, false]).scroll_source(NO_DRAG_SCROLL).show(ui, |ui| {
        egui::CollapsingHeader::new(egui::RichText::new("Instruments").color(p.text).strong()).id_salt("browse_instruments").default_open(true).show(
            ui,
            |ui| {
                for &(name, note) in DRUM_VOICES {
                    let row = browser_row(ui, name, "drum", p.accent);
                    drag_out(&row, || BrowserItem::Sound(name.to_string(), Sound::Drum { note }));
                    if row.clicked() {
                        actions.push(Action::Edit("Add Channel", Box::new(move |b| add_channel(b, name, Sound::Drum { note }))));
                    }
                }
                for (family, items) in instrument_families() {
                    ui.label(egui::RichText::new(family).color(p.dim).small());
                    for (name, id) in items {
                        let row = browser_row(ui, name, "real", p.accent2).on_hover_text("A recorded instrument");
                        drag_out(&row, || BrowserItem::Sound(name.to_string(), Sound::Instrument { id: id.to_string(), note: None }));
                        if row.clicked() {
                            actions.push(Action::Edit(
                                "Add Channel",
                                Box::new(move |b| add_channel(b, name, Sound::Instrument { id: id.to_string(), note: None })),
                            ));
                        }
                    }
                }
                ui.label(egui::RichText::new("Acoustic Drums").color(p.dim).small());
                for &(name, note) in KIT_PIECES {
                    let row = browser_row(ui, name, "kit", p.accent).on_hover_text("From a recorded drum kit");
                    drag_out(&row, || BrowserItem::Sound(name.to_string(), Sound::Instrument { id: KIT.to_string(), note: Some(note) }));
                    if row.clicked() {
                        actions.push(Action::Edit(
                            "Add Channel",
                            Box::new(move |b| add_channel(b, name, Sound::Instrument { id: KIT.to_string(), note: Some(note) })),
                        ));
                    }
                }
                let row = browser_row(ui, "808 Bass", "808", p.accent2).on_hover_text("Deep sub bass with slides");
                drag_out(&row, || BrowserItem::Sound("808 Bass".to_string(), Sound::Bass808));
                if row.clicked() {
                    actions.push(Action::Edit("Add Channel", Box::new(|b| add_channel(b, "808 Bass", Sound::Bass808))));
                }
                let row = browser_row(ui, "Synth", "synth", p.accent2).on_hover_text("Keys, leads and pads");
                drag_out(&row, || BrowserItem::Sound("Synth".to_string(), Sound::Synth { root: 48 }));
                if row.clicked() {
                    actions.push(Action::Edit("Add Channel", Box::new(|b| add_channel(b, "Synth", Sound::Synth { root: 48 }))));
                }
                if browser_row(ui, "Sampler", "your sound", p.play).on_hover_text("An empty sampler: drop or load your own sound").clicked() {
                    actions.push(Action::Edit("Add Channel", Box::new(|b| add_channel(b, "Sample", Sound::Sample))));
                }
            },
        );
        egui::CollapsingHeader::new(egui::RichText::new("Samples").color(p.text).strong()).id_salt("browse_samples").default_open(true).show(
            ui,
            |ui| {
                view.browser.show_inline(app, ui);
            },
        );
        egui::CollapsingHeader::new(egui::RichText::new("Starter beats").color(p.text).strong())
            .id_salt("browse_templates")
            .default_open(false)
            .show(ui, |ui| {
                ui.label(egui::RichText::new("Replaces the beat (you can undo this)").color(p.dim).small());
                for &(name, bpm, about) in beat::TEMPLATES {
                    if browser_row(ui, name, &format!("{bpm:.0} BPM"), p.accent).on_hover_text(about).clicked() {
                        actions.push(Action::Template(name));
                    }
                }
            });
    });
}

/// `unreadable`: the project has beat data this version can't read (it is kept until a new beat
/// replaces it, and Undo brings it back).
fn no_beat(ui: &mut Ui, unreadable: bool, actions: &mut Vec<Action>) {
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() * 0.3);
        if unreadable {
            ui.label(egui::RichText::new("This project's beat couldn't be read").color(pal().text).font(FontId::proportional(20.0)));
            ui.label(
                egui::RichText::new("Your file hasn't been changed. Close it without saving and check for a Lyfe Music update; starting a new beat replaces the old one.")
                    .color(pal().dim),
            );
        } else {
            ui.label(egui::RichText::new("This project has no beat yet").color(pal().text).font(FontId::proportional(20.0)));
            ui.label(egui::RichText::new("Start one: a drum kit and a bass in a channel rack, with a pattern ready to play.").color(pal().dim));
        }
        ui.add_space(12.0);
        if pill(ui, if unreadable { "Start a new beat" } else { "Start a beat" }, true, pal().accent).clicked() {
            actions.push(Action::Edit("Start Beat", Box::new(|_| {})));
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Channel rack

fn rack_width(b: &Beat) -> f32 {
    let steps = b.pattern(b.current).map_or(16, |p| p.steps.min(32));
    let groups = f32::from(steps.div_ceil(4));
    20.0 + 30.0 + 14.0 + 2.0 * 30.0 + 26.0 + NAME_W + f32::from(steps) * (STEP_W + STEP_GAP) + groups * GROUP_GAP + 24.0
}

fn channel_rack(app: &mut SoundApp, ui: &mut Ui, b: &Beat, view: &mut View, actions: &mut Vec<Action>) {
    let Some(p) = b.pattern(b.current).cloned() else { return };
    // Header: pattern name, length, helpers.
    ui.horizontal(|ui| {
        let (sw, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
        ui.painter().rect_filled(sw, CornerRadius::same(3), crate::theme::rgb(p.color));
        ui.label(egui::RichText::new(&p.name).color(pal().text));
        ui.add_space(8.0);
        let pid = p.id;
        let label = ui.label(egui::RichText::new("Length").color(pal().dim));
        egui::ComboBox::from_id_salt("beat_steps")
            .selected_text(format!("{} steps", p.steps))
            .width(90.0)
            .show_ui(ui, |ui| {
                for n in [8u16, 12, 16, 24, 32, 48, 64, 128] {
                    if ui.selectable_label(p.steps == n, format!("{n} steps")).clicked() {
                        actions.push(Action::Edit("Pattern Length", Box::new(move |b| b.set_steps(pid, n))));
                    }
                }
            })
            .response
            .labelled_by(label.id);
        // A pattern started from one instrument shows just that one, until you ask for the rest.
        let hidden = b.channels.iter().filter(|c| !p.shows(c.id)).count();
        if hidden > 0
            && ui
                .button(format!("Show all ({hidden} more)"))
                .on_hover_text("This pattern shows only its own instruments. Show every channel in it")
                .clicked()
        {
            actions.push(Action::Edit(
                "Show All Channels",
                Box::new(move |b| {
                    if let Some(p) = b.pattern_mut(pid) {
                        p.only = None;
                    }
                }),
            ));
        }
    });
    ui.add_space(8.0);
    let playing_step = current_step(app, b, &p);
    egui::ScrollArea::both().id_salt("rack_scroll").auto_shrink([false, false]).scroll_source(NO_DRAG_SCROLL).show(ui, |ui| {
        for c in b.channels.iter().filter(|c| p.shows(c.id)) {
            channel_row(app, ui, b, &p, c, playing_step, view, actions);
            ui.add_space(ROW_GAP);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            add_channel_button(ui, actions);
            if ui.button("Browse samples…").on_hover_text("Open the browser: your sample packs, ready to listen to").clicked() {
                view.hide_browser = false;
            }
        });
    });
}

/// The step the playhead is on, while the current pattern is playing.
fn current_step(app: &SoundApp, b: &Beat, p: &Pattern) -> Option<usize> {
    let tick = pattern_tick(app, b, p)?;
    usize::try_from(tick / beat::STEP_TICKS).ok().filter(|&i| i < usize::from(p.steps))
}

/// Where the playhead is inside pattern `p`, in ticks, while it is playing.
fn pattern_tick(app: &SoundApp, b: &Beat, p: &Pattern) -> Option<i64> {
    if !app.is_playing() {
        return None;
    }
    playhead_tick(app, b, p)
}

/// Where the playhead is inside pattern `p`, in ticks, playing or not (`None` in Song mode when
/// no clip of `p` is under it).
fn playhead_tick(app: &SoundApp, b: &Beat, p: &Pattern) -> Option<i64> {
    let s = app.engine.session();
    let bb = s.tempo.bar_beat_at(app.position(), s.sample_rate);
    let in_song = ((bb.bar - 1) * 16 + (bb.beat - 1) * 4) * beat::STEP_TICKS + bb.tick;
    if b.song_mode {
        // Within whichever clip of this pattern is under the playhead.
        let bar = u32::try_from(bb.bar - 1).ok()?;
        let pl = b.placements.iter().find(|pl| pl.pattern == p.id && pl.bar <= bar && bar < pl.bar + p.bars())?;
        Some(in_song - i64::from(pl.bar) * i64::from(beat::BAR_TICKS))
    } else {
        Some(in_song.rem_euclid(i64::from(p.bars() * beat::BAR_TICKS)))
    }
}

#[allow(clippy::too_many_arguments)]
fn channel_row(
    app: &mut SoundApp,
    ui: &mut Ui,
    b: &Beat,
    p: &Pattern,
    c: &Channel,
    playing: Option<usize>,
    view: &mut View,
    actions: &mut Vec<Action>,
) {
    let row = channel_row_inner(app, ui, b, p, c, playing, view, actions);
    let cid = c.id;
    drop_target(ui, row, |name| format!("Swap to {name}"), |item| Action::SwapSound(cid, item), actions);
}

#[allow(clippy::too_many_arguments)]
fn channel_row_inner(
    app: &mut SoundApp,
    ui: &mut Ui,
    b: &Beat,
    p: &Pattern,
    c: &Channel,
    playing: Option<usize>,
    view: &mut View,
    actions: &mut Vec<Action>,
) -> Rect {
    let track = c.track.map(TrackId);
    let mixer = track.and_then(|t| app.engine.session().track(t)).map(|t| t.mixer.clone());
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        // Mute LED: click mutes, right-click solos.
        let muted = mixer.as_ref().is_some_and(|m| m.mute);
        let solo = mixer.as_ref().is_some_and(|m| m.solo);
        let (r, resp) = ui.allocate_exact_size(vec2(14.0, STEP_H), Sense::click());
        let led = if solo {
            pal().solo
        } else if muted {
            pal().line
        } else {
            pal().play
        };
        ui.painter().circle_filled(r.center(), 5.0, led);
        let resp = resp.on_hover_text("Click: mute · Right-click: solo");
        if let Some(t) = track {
            if resp.clicked() {
                actions.push(Action::Mixer(t, MixerChange::Mute(!muted)));
            }
            if resp.secondary_clicked() {
                actions.push(Action::Mixer(t, MixerChange::Solo(!solo)));
            }
        }
        // Pan and volume knobs.
        if let (Some(t), Some(m)) = (track, &mixer) {
            let pan = pan_of(&m.pan);
            if let Some(v) = knob(ui, pan, -1.0, 1.0, 0.0, "Pan", |v| format!("Pan {:+.0}", v * 100.0)) {
                actions.push(Action::Mixer(t, MixerChange::Pan(v)));
            }
            if let Some(v) = knob(ui, m.volume_db, -60.0, 12.0, 0.0, "Volume", |v| format!("Volume {v:+.1} dB")) {
                actions.push(Action::Mixer(t, MixerChange::Volume(v)));
            }
        }
        channel_name(app, ui, b, c, view, actions);
        piano_button(ui, p, c, view);
        steps(ui, b, p, c, playing, view, actions);
    })
    .response
    .rect
}

/// A small rotary knob; dragging up/down changes it, double-click resets. Returns the new value.
fn knob(ui: &mut Ui, value: f32, min: f32, max: f32, default: f32, name: &str, fmt: impl Fn(f32) -> String) -> Option<f32> {
    let (r, resp) = ui.allocate_exact_size(vec2(26.0, STEP_H), Sense::click_and_drag());
    let c = r.center();
    let rad = 10.0;
    let t = ((value - min) / (max - min)).clamp(0.0, 1.0);
    let a0 = std::f32::consts::PI * 0.75;
    let sweep = std::f32::consts::PI * 1.5;
    let painter = ui.painter();
    painter.circle_filled(c, rad, pal().card_hi);
    let n = 24;
    let pts: Vec<Pos2> = (0..=n).map(|i| a0 + sweep * t * i as f32 / n as f32).map(|a| c + vec2(a.cos(), a.sin()) * (rad - 1.5)).collect();
    painter.add(egui::Shape::line(pts, Stroke::new(2.5, pal().accent)));
    let a = a0 + sweep * t;
    painter.line_segment([c, c + vec2(a.cos(), a.sin()) * (rad - 3.0)], Stroke::new(1.5, pal().text));
    let resp = resp.on_hover_text(format!("{} (drag; double-click resets)", fmt(value)));
    let _ = name;
    if resp.double_clicked() {
        return Some(default);
    }
    if resp.dragged() {
        let dy = -resp.drag_delta().y;
        if dy != 0.0 {
            return Some((value + dy * (max - min) / 150.0).clamp(min, max));
        }
    }
    None
}

fn channel_name(app: &mut SoundApp, ui: &mut Ui, b: &Beat, c: &Channel, view: &mut View, actions: &mut Vec<Action>) {
    let id = c.id;
    if let Some((rid, text)) = &mut view.rename_channel
        && *rid == id
    {
        let r = ui.add_sized(vec2(NAME_W, STEP_H), egui::TextEdit::singleline(text));
        if let Some(keep) = rename_done(ui, &r, egui::Id::unique(("rename_channel", id))) {
            let name = text.trim().to_string();
            view.rename_channel = None;
            if keep && !name.is_empty() {
                actions.push(Action::Edit(
                    "Rename Channel",
                    Box::new(move |b| {
                        if let Some(ch) = b.channels.iter_mut().find(|ch| ch.id == id) {
                            ch.name = name;
                        }
                    }),
                ));
            }
        }
        return;
    }
    let idx = b.channels.iter().position(|x| x.id == id).unwrap_or(0);
    let color = crate::theme::rgb(soundcraft_model::TRACK_COLORS[idx % soundcraft_model::TRACK_COLORS.len()]);
    let (r, resp) = ui.allocate_exact_size(vec2(NAME_W, STEP_H), Sense::click());
    let selected = view.selected == Some(id);
    ui.painter().rect_filled(r, CornerRadius::same(6), if selected { pal().card_hi } else { pal().card });
    ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(4.0, r.height())), CornerRadius { nw: 6, sw: 6, ne: 0, se: 0 }, color);
    let tag = sound_tag(&c.sound);
    ui.painter().text(pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, &c.name, FontId::proportional(13.0), pal().text);
    if !tag.is_empty() {
        ui.painter().text(pos2(r.right() - 6.0, r.center().y), Align2::RIGHT_CENTER, tag, FontId::proportional(9.0), pal().dim);
    }
    if let (Sound::Sample, Some(t)) = (&c.sound, c.track) {
        crate::panels::sampler_window::drop_target(app, ui.ctx(), r, TrackId(t));
    }
    let resp = resp.on_hover_text("Click: instrument settings · Double-click: rename · Right-click: more");
    // A click opens (or closes) its settings, as in a pattern DAW; the second click of a
    // double-click (rename) leaves them as the first left them.
    if resp.clicked() {
        view.selected = Some(id);
        if !resp.double_clicked() {
            view.settings = if view.settings == Some(id) { None } else { Some(id) };
        }
    }
    if resp.double_clicked() {
        view.rename_channel = Some((id, c.name.clone()));
    }
    let pid = b.current;
    resp.context_menu(|ui| {
        if ui.button("Rename").clicked() {
            view.rename_channel = Some((id, c.name.clone()));
            ui.close();
        }
        ui.menu_button("Sound", |ui| {
            for &(name, note) in DRUM_VOICES {
                if ui.button(format!("Drum: {name}")).clicked() {
                    actions.push(Action::Edit("Channel Sound", Box::new(move |b| set_sound(b, id, Sound::Drum { note }))));
                    ui.close();
                }
            }
            ui.separator();
            if let Some((_, sound)) = instrument_menus(ui) {
                actions.push(Action::Edit("Channel Sound", Box::new(move |b| set_sound(b, id, sound))));
            }
            ui.separator();
            if ui.button("808 Bass").clicked() {
                actions.push(Action::Edit("Channel Sound", Box::new(move |b| set_sound(b, id, Sound::Bass808))));
                ui.close();
            }
            if ui.button("Synth").clicked() {
                actions.push(Action::Edit("Channel Sound", Box::new(move |b| set_sound(b, id, Sound::Synth { root: 48 }))));
                ui.close();
            }
            if ui.button("Sampler (your own sound)").clicked() {
                actions.push(Action::Edit("Channel Sound", Box::new(move |b| set_sound(b, id, Sound::Sample))));
                ui.close();
            }
        });
        if let Some(track) = c.track
            && !matches!(c.sound, Sound::Sample)
        {
            ui.menu_button("Sound presets", |ui| {
                let plugin = c.sound.plugin();
                let presets: &[(&str, &[(&str, f32)])] = match c.sound {
                    Sound::Bass808 => &[
                        ("Round sub", &[("punch", 12.0), ("drive", 8.0), ("decay", 2200.0)]),
                        ("Clipped bass", &[("punch", 85.0), ("drive", 82.0), ("decay", 900.0)]),
                        ("Long slide", &[("glide", 260.0), ("decay", 3500.0)]),
                    ],
                    Sound::Instrument { .. } => &[
                        ("Bright", &[("tone", 100.0), ("lofi", 0.0)]),
                        ("Warm", &[("tone", 45.0)]),
                        ("Short notes", &[("release", 35.0)]),
                        ("Long tails", &[("release", 260.0)]),
                        ("Lofi", &[("lofi", 70.0), ("tone", 80.0)]),
                    ],
                    Sound::Keys { .. } => &[
                        ("Bright", &[("tone", 85.0), ("release", 300.0)]),
                        ("Warm", &[("tone", 25.0), ("release", 400.0)]),
                        ("Short", &[("release", 60.0)]),
                    ],
                    Sound::Synth { .. } => &[
                        ("Soft keys", &[("cutoff", 1650.0), ("amp_sustain", 16.0), ("amp_release", 550.0)]),
                        ("Slow pad", &[("amp_attack", 650.0), ("amp_release", 1100.0), ("osc2_detune", 18.0)]),
                    ],
                    _ => &[
                        (
                            "Tight kit",
                            &[
                                ("kick_decay", 170.0),
                                ("snare_decay", 110.0),
                                ("hat_decay", 34.0),
                                ("open_hat_decay", 200.0),
                                ("tom_decay", 180.0),
                                ("cymbal_decay", 550.0),
                            ],
                        ),
                        (
                            "Roomy kit",
                            &[
                                ("kick_decay", 740.0),
                                ("snare_decay", 470.0),
                                ("hat_decay", 180.0),
                                ("open_hat_decay", 1100.0),
                                ("tom_decay", 880.0),
                                ("cymbal_decay", 3200.0),
                            ],
                        ),
                    ],
                };
                for &(name, values) in presets {
                    if ui.button(name).clicked() {
                        let params: serde_json::Map<_, _> = values.iter().map(|(k, v)| (k.to_string(), json!(v))).collect();
                        let _ = app.run("mix.instrument", json!({"track":track,"plugin":plugin,"params":params}));
                        ui.close();
                    }
                }
            });
        }
        if c.sound.pitched() && ui.button("Piano roll").clicked() {
            view.piano = Some(id);
            ui.close();
        }
        if matches!(c.sound, Sound::Sample) && ui.button("Load sample…").clicked() {
            actions.push(Action::LoadSample(id));
            ui.close();
        }
        ui.separator();
        for (label, every) in [("Fill every step", 1usize), ("Fill every 2 steps", 2), ("Fill every 4 steps", 4), ("Fill every 8 steps", 8)] {
            if ui.button(label).clicked() {
                actions.push(Action::Edit("Fill Steps", Box::new(move |b| b.fill(pid, id, every))));
                ui.close();
            }
        }
        if ui.button("Shift left").clicked() {
            actions.push(Action::Edit("Shift Steps", Box::new(move |b| b.shift_row(pid, id, -1))));
            ui.close();
        }
        if ui.button("Shift right").clicked() {
            actions.push(Action::Edit("Shift Steps", Box::new(move |b| b.shift_row(pid, id, 1))));
            ui.close();
        }
        if ui.button("Clear steps").clicked() {
            actions.push(Action::Edit("Clear Steps", Box::new(move |b| b.clear_row(pid, id))));
            ui.close();
        }
        ui.separator();
        if ui.button("Delete channel").clicked() {
            actions.push(Action::Edit("Delete Channel", Box::new(move |b| delete_channel(b, id))));
            ui.close();
        }
    });
}

fn set_sound(b: &mut Beat, id: u64, sound: Sound) {
    if let Some(ch) = b.channels.iter_mut().find(|ch| ch.id == id) {
        ch.sound = sound;
    }
}

/// Remove a channel from the rack and its steps from every pattern. Its track stays in the
/// session (with its clips cleared on the next compile) so nothing mixed on it is lost silently.
fn delete_channel(b: &mut Beat, id: u64) {
    b.channels.retain(|c| c.id != id);
    for p in &mut b.patterns {
        p.rows.remove(&id);
        p.notes.remove(&id);
        if let Some(only) = &mut p.only {
            only.retain(|c| *c != id);
            if only.is_empty() {
                p.only = None;
            }
        }
    }
}

fn steps(ui: &mut Ui, b: &Beat, p: &Pattern, c: &Channel, playing: Option<usize>, view: &mut View, actions: &mut Vec<Action>) {
    let n = usize::from(p.steps);
    let pid = p.id;
    let cid = c.id;
    let pitched = c.sound.pitched();
    let colors = pal();
    let _ = b;
    for i in 0..n {
        if i > 0 && i % 4 == 0 {
            ui.add_space(GROUP_GAP - ui.spacing().item_spacing.x + STEP_GAP);
        }
        let step = p.step(cid, i);
        let (r, resp) = ui.allocate_exact_size(vec2(STEP_W, STEP_H), Sense::click_and_drag());
        let group = (i / 4) % 2 == 0;
        // Lit steps follow the palette: blue in the blue groups of four, pink in the pink ones,
        // fainter for softer hits.
        let (off, lit) = if group { (colors.step_a, colors.accent) } else { (colors.step_b, colors.accent2) };
        let fill = if step.on { off.lerp_to_gamma(lit, 0.45 + 0.55 * f32::from(step.vel) / 127.0) } else { off };
        let painter = ui.painter();
        painter.rect_filled(r, CornerRadius::same(5), fill);
        if playing == Some(i) {
            painter.rect_stroke(r, CornerRadius::same(5), Stroke::new(2.0, pal().accent2), StrokeKind::Inside);
        } else if resp.hovered() {
            painter.rect_stroke(r, CornerRadius::same(5), Stroke::new(1.0, pal().text.gamma_multiply(0.5)), StrokeKind::Inside);
        }
        if step.on && pitched && step.pitch != 0 {
            painter.text(r.center(), Align2::CENTER_CENTER, format!("{:+}", step.pitch), FontId::proportional(9.5), Color32::WHITE);
        }
        if step.on && step.slide && matches!(c.sound, Sound::Bass808) {
            painter.line_segment([r.left_bottom(), r.right_top()], Stroke::new(1.0, pal().text));
        }
        // Painting: press decides on/off, dragging across other steps paints the same.
        let pointer_over = ui.ctx().input(|inp| inp.pointer.interact_pos()).is_some_and(|pos| r.contains(pos));
        if resp.drag_started() || (resp.clicked() && view.paint.is_none()) {
            let primary = ui.ctx().input(|inp| inp.pointer.primary_down() || inp.pointer.primary_released());
            let to = if primary { !step.on } else { false };
            view.paint = Some(to);
            if step.on != to {
                actions.push(Action::Stroke("Paint Steps", Box::new(move |b| b.set_step(pid, cid, i, Step { on: to, ..step }))));
            }
        } else if let Some(to) = view.paint
            && pointer_over
            && ui.ctx().input(|inp| inp.pointer.any_down())
            && step.on != to
        {
            actions.push(Action::Stroke("Paint Steps", Box::new(move |b| b.set_step(pid, cid, i, Step { on: to, ..step }))));
        }

        // Wheel: velocity; Shift+wheel: pitch.
        if resp.hovered() && step.on {
            let (dy, shift) = ui.ctx().input(|inp| (inp.smooth_scroll_delta.y + inp.smooth_scroll_delta.x, inp.modifiers.shift));
            if dy.abs() > 0.5 {
                let up = dy > 0.0;
                if shift && pitched {
                    let pitch = (i16::from(step.pitch) + if up { 1 } else { -1 }).clamp(-24, 24) as i8;
                    actions.push(Action::Stroke("Step Pitch", Box::new(move |b| b.set_step(pid, cid, i, Step { pitch, ..step }))));
                } else if !shift {
                    let vel = (i16::from(step.vel) + if up { 8 } else { -8 }).clamp(1, 127) as u8;
                    actions.push(Action::Stroke("Step Velocity", Box::new(move |b| b.set_step(pid, cid, i, Step { vel, ..step }))));
                }
            }
        }
        if step.on {
            resp.context_menu(|ui| {
                ui.label("Note length");
                for n in [1, 2, 4, 8, 16] {
                    let length = n * beat::STEP_TICKS as u32;
                    if ui.selectable_label(step.length == length, format!("{n} sixteenths")).clicked() {
                        actions.push(Action::Edit("Step Length", Box::new(move |b| b.set_step(pid, cid, i, Step { length, ..step }))));
                        ui.close();
                    }
                }
                let mut slide = step.slide;
                if matches!(c.sound, Sound::Bass808) && tick_box(ui, &mut slide, "Slide into this step").changed() {
                    actions.push(Action::Edit("Step Slide", Box::new(move |b| b.set_step(pid, cid, i, Step { slide, ..step }))));
                    ui.close();
                }
                if ui.button("Clear step").clicked() {
                    actions.push(Action::Edit("Clear Step", Box::new(move |b| b.set_step(pid, cid, i, Step { on: false, ..step }))));
                    ui.close();
                }
            });
        }
        let hint = if pitched {
            "Click: on/off · Drag: paint · Wheel: velocity · Shift+wheel: pitch"
        } else {
            "Click: on/off · Drag: paint · Wheel: velocity"
        };
        let _ = resp.on_hover_text(format!(
            "Step {} · velocity {}{}\n{hint}",
            i + 1,
            step.vel,
            if pitched { format!(" · pitch {:+}", step.pitch) } else { String::new() }
        ));
    }
}

fn add_channel_button(ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.menu_button(egui::RichText::new("+  Add channel").color(pal().text), |ui| {
        ui.label(egui::RichText::new("Drums").color(pal().dim));
        for &(name, note) in DRUM_VOICES {
            if ui.button(name).clicked() {
                actions.push(Action::Edit("Add Channel", Box::new(move |b| add_channel(b, name, Sound::Drum { note }))));
                ui.close();
            }
        }
        ui.separator();
        ui.label(egui::RichText::new("Instruments").color(pal().dim));
        if let Some((name, sound)) = instrument_menus(ui) {
            actions.push(Action::Edit("Add Channel", Box::new(move |b| add_channel(b, name, sound))));
        }
        if ui.button("808 Bass").clicked() {
            actions.push(Action::Edit("Add Channel", Box::new(|b| add_channel(b, "808 Bass", Sound::Bass808))));
            ui.close();
        }
        if ui.button("Synth").clicked() {
            actions.push(Action::Edit("Add Channel", Box::new(|b| add_channel(b, "Synth", Sound::Synth { root: 48 }))));
            ui.close();
        }
        if ui.button("Sampler (load your own sound)").clicked() {
            actions.push(Action::Edit("Add Channel", Box::new(|b| add_channel(b, "Sample", Sound::Sample))));
            ui.close();
        }
    });
}

fn add_channel(b: &mut Beat, name: &str, sound: Sound) {
    let id = new_channel(b, name, sound);
    b.current_mut().include(id);
}

/// Gives something dragged out of the browser a channel, lets `place` put it where it was
/// dropped (all one Undo step), and opens its piano roll if it plays notes.
fn add_dropped(app: &mut SoundApp, item: BrowserItem, label: &str, place: impl FnOnce(&mut Beat, u64)) {
    let before = app.engine.session_arc();
    let name = item.name();
    let (sound, path) = item.into_sound();
    let mut cid = 0;
    beat::edit(app.engine.session_mut(), |b| {
        cid = new_channel(b, &name, sound);
        place(b, cid);
    });
    app.engine.push_undo(label, before);
    if let Some(path) = path
        && let Some(t) = beat::load(app.engine.session()).and_then(|b| b.channel(cid).and_then(|c| c.track))
    {
        let _ = app.run("mix.sampler_load", json!({"track": t, "path": path}));
    }
    OPEN_PIANO.with(|o| o.set(Some(cid)));
}

/// Adds a channel to the rack and returns its id.
fn new_channel(b: &mut Beat, name: &str, sound: Sound) -> u64 {
    let id = b.new_id();
    let taken = b.channels.iter().filter(|c| c.name.starts_with(name)).count();
    let name = if taken == 0 { name.to_string() } else { format!("{name} {}", taken + 1) };
    b.channels.push(Channel { id, name, sound, track: None });
    id
}

/// A new pattern with just a channel dropped from the browser, named after it and open for
/// editing. A one-shot sound plays once at its start; an instrument's pattern is left empty for
/// the piano roll.
fn pattern_for_drop(b: &mut Beat, cid: u64) -> Option<u64> {
    let c = b.channel(cid).cloned()?;
    let pid = b.add_pattern(None);
    if let Some(p) = b.pattern_mut(pid) {
        p.name.clone_from(&c.name);
        p.only = Some(vec![cid]);
    }
    if !c.sound.pitched() {
        b.set_step(pid, cid, 0, beat::Step { on: true, ..Default::default() });
    }
    b.current = pid;
    Some(pid)
}

// ---------------------------------------------------------------------------------------------
// Pattern list

fn pattern_list(ui: &mut Ui, b: &Beat, view: &mut View, actions: &mut Vec<Action>) {
    let panel = ui.max_rect();
    let mut on_row = false;
    ui.horizontal(|ui| {
        heading(ui, "Patterns");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let from = b.current;
            if ui.small_button("Clone").on_hover_text("Copy this pattern into a new one").clicked() {
                actions.push(Action::Edit(
                    "Clone Pattern",
                    Box::new(move |b| {
                        let id = b.add_pattern(Some(from));
                        b.current = id;
                    }),
                ));
            }
            if ui.small_button("+").on_hover_text("New pattern").clicked() {
                actions.push(Action::Edit(
                    "New Pattern",
                    Box::new(|b| {
                        let id = b.add_pattern(None);
                        b.current = id;
                    }),
                ));
            }
        });
    });
    ui.label(
        egui::RichText::new("Click to open it · then click the playlist to place it · Drop a sound here for a new one").color(pal().dim).small(),
    );
    ui.add_space(6.0);
    egui::ScrollArea::vertical().id_salt("pattern_list").auto_shrink([false, false]).show(ui, |ui| {
        for p in &b.patterns {
            let id = p.id;
            if let Some((rid, text)) = &mut view.rename_pattern
                && *rid == id
            {
                let r = ui.add(egui::TextEdit::singleline(text).desired_width(f32::INFINITY));
                if let Some(keep) = rename_done(ui, &r, egui::Id::unique(("rename_pattern", id))) {
                    let name = text.trim().to_string();
                    view.rename_pattern = None;
                    if keep && !name.is_empty() {
                        actions.push(Action::Edit(
                            "Rename Pattern",
                            Box::new(move |b| {
                                if let Some(p) = b.pattern_mut(id) {
                                    p.name = name;
                                }
                            }),
                        ));
                    }
                }
                continue;
            }
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
            let on = p.id == b.current;
            ui.painter().rect_filled(
                r,
                CornerRadius::same(6),
                if on {
                    pal().card_hi
                } else if resp.hovered() {
                    pal().card
                } else {
                    pal().panel
                },
            );
            ui.painter().rect_filled(
                Rect::from_min_size(r.min + vec2(6.0, 9.0), vec2(12.0, 12.0)),
                CornerRadius::same(3),
                crate::theme::rgb(p.color),
            );
            ui.painter().text(pos2(r.left() + 26.0, r.center().y), Align2::LEFT_CENTER, &p.name, FontId::proportional(13.0), pal().text);
            ui.painter().text(
                pos2(r.right() - 6.0, r.center().y),
                Align2::RIGHT_CENTER,
                format!("{}b", p.bars()),
                FontId::proportional(10.0),
                pal().dim,
            );
            on_row |= pattern_drop(ui, resp.rect, p, actions);
            let resp = resp.on_hover_text("Click to edit · Double-click to rename · Right-click for more");
            if resp.clicked() && !on {
                actions.push(Action::Edit("Select Pattern", Box::new(move |b| b.current = id)));
            }
            if resp.double_clicked() {
                view.rename_pattern = Some((id, p.name.clone()));
            }
            resp.context_menu(|ui| {
                if ui.button("Rename").clicked() {
                    view.rename_pattern = Some((id, p.name.clone()));
                    ui.close();
                }
                if ui.button("Clone").clicked() {
                    actions.push(Action::Edit(
                        "Clone Pattern",
                        Box::new(move |b| {
                            let n = b.add_pattern(Some(id));
                            b.current = n;
                        }),
                    ));
                    ui.close();
                }
                ui.menu_button("Colour", |ui| {
                    for (i, c) in beat::PATTERN_COLORS.iter().enumerate() {
                        let c = *c;
                        let (r, resp) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
                        ui.painter().rect_filled(r, CornerRadius::same(4), crate::theme::rgb(c));
                        if resp.clicked() {
                            actions.push(Action::Edit(
                                "Pattern Colour",
                                Box::new(move |b| {
                                    if let Some(p) = b.pattern_mut(id) {
                                        p.color = c;
                                    }
                                }),
                            ));
                            ui.close();
                        }
                        if i % 6 == 5 {
                            ui.end_row();
                        }
                    }
                });
                if b.patterns.len() > 1 && ui.button("Delete").clicked() {
                    actions.push(Action::Edit("Delete Pattern", Box::new(move |b| b.remove_pattern(id))));
                    ui.close();
                }
            });
        }
        // Where to let go for a new pattern, while a sound is being dragged.
        if egui::DragAndDrop::has_payload_of_type::<BrowserItem>(ui.ctx()) {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
            ui.painter().rect_stroke(r.shrink(1.0), CornerRadius::same(6), Stroke::new(1.0, pal().accent), StrokeKind::Inside);
            ui.painter().text(r.center(), Align2::CENTER_CENTER, "+ New pattern", FontId::proportional(12.0), pal().text);
        }
    });
    if !on_row {
        drop_target(ui, panel, |name| format!("New pattern with {name}"), Action::DropOnPatterns, actions);
    }
}

// ---------------------------------------------------------------------------------------------
// Playlist

fn playlist(app: &SoundApp, ui: &mut Ui, b: &Beat, view: &mut View, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        heading(ui, "Playlist");
        ui.label(
            egui::RichText::new("Click empty space: place the pattern · Click a clip: open it · Double-click: piano roll · Drag: move · Right-click: remove · Ctrl+wheel: zoom")
                .color(pal().dim)
                .small(),
        );
    });
    // Enough tracks to fill the view, and always two spare below the last one used.
    let fill = ((ui.available_height() - RULER_H - 20.0) / LANE_H).ceil().max(0.0) as u16;
    let lanes = (b.lanes(12) + 2).max(fill);
    let bars = (b.song_bars() + 16).max(32);
    // Ctrl+wheel zooms.
    let zoom = wheel_zoom(ui);
    if zoom != 1.0 {
        view.bar_px = (view.bar_px * zoom).clamp(24.0, 400.0);
    }
    let width = LANE_HEAD_W + bars as f32 * view.bar_px;
    let height = RULER_H + f32::from(lanes) * LANE_H;
    egui::ScrollArea::both().id_salt("playlist_scroll").auto_shrink([false, false]).scroll_source(NO_DRAG_SCROLL).show(ui, |ui| {
        let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click_and_drag());
        middle_pan(ui);
        ui.ctx().data_mut(|d| d.insert_temp(playlist_rect_id(), rect));
        PLAYLIST_AT.with(|p| p.set(Some((rect, ui.clip_rect().intersect(rect), view.bar_px))));
        let painter = ui.painter_at(rect);
        let x_of = |bar: f32| rect.left() + LANE_HEAD_W + bar * view.bar_px;
        let lane_top = |lane: f32| rect.top() + RULER_H + lane * LANE_H;
        // Lanes: every other group of four bars a shade lighter, so long songs are easy to count.
        for l in 0..lanes {
            let r = Rect::from_min_size(pos2(rect.left(), lane_top(f32::from(l))), vec2(width, LANE_H));
            painter.rect_filled(r, 0.0, pal().bg);
            for group in (0..bars).step_by(4).filter(|g| g % 8 == 4) {
                let band = Rect::from_min_max(pos2(x_of(group as f32), r.top()), pos2(x_of((group + 4).min(bars) as f32), r.bottom()));
                painter.rect_filled(band, 0.0, pal().lane_alt);
            }
            painter.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, pal().line));
        }
        // Beat lines inside each bar, when there's room for them.
        if view.bar_px >= 48.0 {
            for bar in 0..bars {
                for beat_i in 1..4 {
                    let x = x_of(bar as f32 + beat_i as f32 / 4.0);
                    painter.line_segment([pos2(x, rect.top() + RULER_H), pos2(x, rect.bottom())], Stroke::new(1.0, pal().line.gamma_multiply(0.35)));
                }
            }
        }
        // Bar lines.
        for bar in 0..=bars {
            let x = x_of(bar as f32);
            let strong = bar % 4 == 0;
            painter.line_segment(
                [pos2(x, rect.top() + RULER_H), pos2(x, rect.bottom())],
                Stroke::new(1.0, if strong { pal().line } else { pal().line.gamma_multiply(0.5) }),
            );
        }
        // The track names and the bar ruler stay put while the song scrolls under them.
        let clip_r = ui.clip_rect();
        let head_x = rect.left().max(clip_r.left());
        let ruler_y = rect.top().max(clip_r.top());
        let over_chrome = |pos: Pos2| pos.x < head_x + LANE_HEAD_W || pos.y < ruler_y + RULER_H;
        // Song length.
        if b.song_bars() > 0 {
            let x = x_of(b.song_bars() as f32);
            painter.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(1.5, pal().accent.gamma_multiply(0.6)));
        }
        // Clips.
        let pointer = ui.ctx().input(|i| i.pointer.interact_pos());
        let mut hovered_clip = None;
        let origin = ui.ctx().input(|i| i.pointer.press_origin());
        let mut pressed_clip = None;
        for pl in &b.placements {
            let Some(p) = b.pattern(pl.pattern) else { continue };
            let (bar, lane) = match view.drag {
                Some((id, grab, lane_off)) if id == pl.id => {
                    let pos = pointer.unwrap_or(rect.min);
                    let bar = (((pos.x - rect.left() - LANE_HEAD_W) / view.bar_px) - grab).round().max(0.0);
                    let lane = (((pos.y - rect.top() - RULER_H) / LANE_H) - lane_off).floor().clamp(0.0, f32::from(lanes - 1));
                    (bar, lane)
                }
                _ => (pl.bar as f32, f32::from(pl.lane)),
            };
            let r = Rect::from_min_size(pos2(x_of(bar), lane_top(lane)), vec2(p.bars() as f32 * view.bar_px, LANE_H)).shrink2(vec2(1.0, 3.0));
            if pointer.is_some_and(|pos| r.contains(pos) && !over_chrome(pos)) {
                hovered_clip = Some((pl.id, r, pl.pattern));
            }
            if origin.is_some_and(|pos| r.contains(pos)) {
                pressed_clip = Some((pl.id, r));
            }
            clip_shape(&painter, r, p, b, pl.pattern == b.current);
        }
        // Playhead.
        if b.song_mode || app.is_playing() {
            let s = app.engine.session();
            let bb = s.tempo.bar_beat_at(app.position(), s.sample_rate);
            let bar_f = (bb.bar - 1) as f32 + ((bb.beat - 1) as f32 + bb.tick as f32 / soundcraft_time::TICKS_PER_QUARTER as f32) / 4.0;
            if b.song_mode {
                let x = x_of(bar_f.max(0.0));
                painter.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(2.0, pal().play));
                painter.add(egui::Shape::convex_polygon(
                    vec![pos2(x - 6.0, rect.top()), pos2(x + 6.0, rect.top()), pos2(x, rect.top() + 9.0)],
                    pal().play,
                    Stroke::NONE,
                ));
            }
        }
        playlist_chrome(app, &painter, b, (rect, width), (head_x, ruler_y), (bars, lanes), view.bar_px);
        // Interaction.
        let to_cell = |pos: Pos2| {
            let bar = ((pos.x - rect.left() - LANE_HEAD_W) / view.bar_px).floor();
            let lane = ((pos.y - rect.top() - RULER_H) / LANE_H).floor();
            (bar, lane)
        };
        let over_clip = hovered_clip.is_some_and(|(_, r, pattern)| b.pattern(pattern).is_some_and(|p| pattern_drop(ui, r, p, actions)));
        // Over a track's name: after the last clip on that track.
        let head = pointer.filter(|p| p.x < head_x + LANE_HEAD_W && p.x >= head_x && p.y > ruler_y + RULER_H && clip_r.contains(*p));
        if let Some(lane) = head.map(|p| to_cell(p).1).filter(|l| *l >= 0.0 && *l < f32::from(lanes)) {
            let r = Rect::from_min_size(pos2(head_x, lane_top(lane)), vec2(LANE_HEAD_W, LANE_H)).shrink(2.0);
            let lane = lane as u16;
            drop_target(
                ui,
                r,
                |name| format!("Add {name} to Track {}", lane + 1),
                |item| Action::DropOnPlaylist(item, lane, first_free_bar(b, lane)),
                actions,
            );
        } else if !over_clip {
            playlist_drop(&painter, &resp, pointer.filter(|p| !over_chrome(*p)), rect, view.bar_px, actions);
        }
        // Click or drag along the ruler: the playhead goes there.
        if (resp.clicked() || resp.dragged_by(egui::PointerButton::Primary))
            && pressed_at(origin, &resp, pointer).is_some_and(|o| o.y < ruler_y + RULER_H && o.x > head_x + LANE_HEAD_W)
            && let Some(pos) = pointer
        {
            let tick = ((pos.x - rect.left() - LANE_HEAD_W) / view.bar_px * beat::BAR_TICKS as f32).max(0.0) as i64;
            if !b.song_mode {
                actions.push(Action::Edit("Song Mode", Box::new(|b| b.song_mode = true)));
            }
            actions.push(Action::LocateTick((tick / beat::STEP_TICKS) * beat::STEP_TICKS));
        }
        if resp.drag_started_by(egui::PointerButton::Primary)
            && let Some((id, r)) = pressed_clip
            && let Some(pos) = origin
        {
            let grab = (pos.x - r.left()) / view.bar_px;
            let lane_off = (pos.y - r.top()) / LANE_H;
            view.drag = Some((id, grab, lane_off.clamp(0.0, 0.99)));
        }
        if resp.drag_stopped()
            && let Some((id, grab, lane_off)) = view.drag.take()
            && let Some(pos) = pointer
        {
            let bar = (((pos.x - rect.left() - LANE_HEAD_W) / view.bar_px) - grab).round().max(0.0) as u32;
            let lane = (((pos.y - rect.top() - RULER_H) / LANE_H) - lane_off).floor().clamp(0.0, f32::from(lanes - 1)) as u16;
            let copy = ui.ctx().input(|i| i.modifiers.command);
            let pattern = b.placements.iter().find(|p| p.id == id).map(|p| p.pattern);
            match (copy, pattern) {
                // Ctrl+drag leaves the clip where it was and drops a copy.
                (true, Some(pattern)) => actions.push(Action::Edit(
                    "Duplicate Clip",
                    Box::new(move |b| {
                        b.place(pattern, lane, bar);
                    }),
                )),
                _ => actions.push(Action::Edit("Move Clip", Box::new(move |b| b.move_placement(id, lane, bar)))),
            }
        }
        if resp.clicked()
            && let Some(pos) = pointer
        {
            let in_ruler = pos.y < ruler_y + RULER_H && pos.x > head_x + LANE_HEAD_W;
            // A click in the ruler moved the playhead (above).
            if in_ruler {
                // Nothing more.
            } else if let Some((_, _, pattern)) = hovered_clip {
                // Clicking a clip selects its pattern (the rack, if open, shows it).
                if pattern != b.current {
                    actions.push(Action::Edit("Select Pattern", Box::new(move |b| b.current = pattern)));
                }
            } else if !over_chrome(pos) {
                let (bar, lane) = to_cell(pos);
                if bar >= 0.0 && lane >= 0.0 {
                    let (bar, lane, pattern) = (bar as u32, lane as u16, b.current);
                    actions.push(Action::Edit(
                        "Place Pattern",
                        Box::new(move |b| {
                            b.place(pattern, lane, bar);
                            b.song_mode = true;
                        }),
                    ));
                }
            }
        }
        // Double-clicking a clip opens its melody in the piano roll.
        if resp.double_clicked()
            && let Some((_, _, pattern)) = hovered_clip
            && let Some(p) = b.pattern(pattern)
        {
            let with_notes = b.channels.iter().find(|c| c.sound.pitched() && p.notes.get(&c.id).is_some_and(|n| !n.is_empty()));
            view.piano = with_notes.or_else(|| b.channels.iter().find(|c| c.sound.pitched())).map(|c| c.id);
        }
        if resp.secondary_clicked()
            && let Some((id, _, _)) = hovered_clip
        {
            actions.push(Action::Edit("Remove Clip", Box::new(move |b| b.remove_placement(id))));
        }
    });
}

/// The bar after the last clip on a playlist track.
fn first_free_bar(b: &Beat, lane: u16) -> u32 {
    b.placements.iter().filter(|pl| pl.lane == lane).map(|pl| pl.bar + b.pattern(pl.pattern).map_or(1, Pattern::bars)).max().unwrap_or(0)
}

/// Something dragged from the browser over the playlist: shows the cell it will land in, and
/// places it there when let go. `pointer` is the pointer when it is over the lanes.
fn playlist_drop(painter: &egui::Painter, resp: &egui::Response, pointer: Option<Pos2>, rect: Rect, bar_px: f32, actions: &mut Vec<Action>) {
    let Some(pos) = pointer else { return };
    let bar = ((pos.x - rect.left() - LANE_HEAD_W) / bar_px).floor();
    let lane = ((pos.y - rect.top() - RULER_H) / LANE_H).floor();
    if bar < 0.0 || lane < 0.0 {
        return;
    }
    if resp.dnd_hover_payload::<BrowserItem>().is_some() {
        let r = Rect::from_min_size(pos2(rect.left() + LANE_HEAD_W + bar * bar_px, rect.top() + RULER_H + lane * LANE_H), vec2(bar_px, LANE_H))
            .shrink2(vec2(1.0, 3.0));
        painter.rect_filled(r, CornerRadius::same(4), pal().accent.gamma_multiply(0.25));
        painter.rect_stroke(r, CornerRadius::same(4), Stroke::new(2.0, pal().accent), StrokeKind::Inside);
    }
    if let Some(item) = resp.dnd_release_payload::<BrowserItem>() {
        actions.push(Action::DropOnPlaylist((*item).clone(), lane as u16, bar as u32));
    }
}

/// Where the mouse went down. egui forgets the press origin on the frame the button comes up,
/// which is the frame a click is reported in; a click doesn't move, so it's where the pointer is.
fn pressed_at(origin: Option<Pos2>, resp: &egui::Response, pointer: Option<Pos2>) -> Option<Pos2> {
    origin.or(if resp.clicked() { pointer } else { None })
}

/// The playlist's bar ruler and track names, pinned to the top and left of the view.
#[allow(clippy::too_many_arguments)]
fn playlist_chrome(
    app: &SoundApp,
    painter: &egui::Painter,
    b: &Beat,
    (rect, width): (Rect, f32),
    (head_x, ruler_y): (f32, f32),
    (bars, lanes): (u32, u16),
    bar_px: f32,
) {
    let x_of = |bar: f32| rect.left() + LANE_HEAD_W + bar * bar_px;
    let lane_top = |lane: f32| rect.top() + RULER_H + lane * LANE_H;
    // Ruler and track headers, drawn last so clips pass under them.
    painter.rect_filled(Rect::from_min_size(pos2(rect.left(), ruler_y), vec2(width, RULER_H)), 0.0, pal().panel);
    for bar in 0..bars {
        let x = x_of(bar as f32);
        let strong = bar % 4 == 0;
        painter.line_segment([pos2(x, ruler_y + RULER_H * 0.55), pos2(x, ruler_y + RULER_H)], Stroke::new(1.0, pal().line));
        painter.text(
            pos2(x + 4.0, ruler_y + RULER_H / 2.0),
            Align2::LEFT_CENTER,
            format!("{}", bar + 1),
            FontId::proportional(11.0),
            if strong { pal().text } else { pal().dim },
        );
    }
    if b.song_mode {
        let s = app.engine.session();
        let bb = s.tempo.bar_beat_at(app.position(), s.sample_rate);
        let bar_f = (bb.bar - 1) as f32 + ((bb.beat - 1) as f32 + bb.tick as f32 / soundcraft_time::TICKS_PER_QUARTER as f32) / 4.0;
        let x = x_of(bar_f.max(0.0));
        painter.add(egui::Shape::convex_polygon(
            vec![pos2(x - 6.0, ruler_y + RULER_H - 9.0), pos2(x + 6.0, ruler_y + RULER_H - 9.0), pos2(x, ruler_y + RULER_H)],
            pal().play,
            Stroke::NONE,
        ));
    }
    for l in 0..lanes {
        let head = Rect::from_min_size(pos2(head_x, lane_top(f32::from(l))), vec2(LANE_HEAD_W, LANE_H));
        painter.rect_filled(head, 0.0, pal().card);
        painter.rect_filled(Rect::from_min_size(head.right_top() - vec2(1.0, 0.0), vec2(1.0, LANE_H)), 0.0, pal().line);
        painter.line_segment([head.left_bottom(), head.right_bottom()], Stroke::new(1.0, pal().line));
        let used = b.placements.iter().any(|pl| pl.lane == l);
        painter.text(
            head.left_top() + vec2(8.0, 7.0),
            Align2::LEFT_TOP,
            format!("Track {}", l + 1),
            FontId::proportional(12.0),
            if used { pal().text } else { pal().dim },
        );
        if used {
            painter.circle_filled(pos2(head.right() - 10.0, head.bottom() - 10.0), 3.5, pal().play);
        }
    }
    painter.rect_filled(Rect::from_min_size(pos2(head_x, ruler_y), vec2(LANE_HEAD_W, RULER_H)), 0.0, pal().panel);
}

/// A pattern clip: its colour, name and a dot per step on.
fn clip_shape(painter: &egui::Painter, r: Rect, p: &Pattern, b: &Beat, current: bool) {
    let base = crate::theme::rgb(p.color);
    painter.rect_filled(r, CornerRadius::same(6), base.gamma_multiply(0.55));
    painter.rect_filled(Rect::from_min_size(r.min, vec2(r.width(), 16.0)), CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 }, base);
    painter.text(pos2(r.left() + 6.0, r.top() + 8.0), Align2::LEFT_CENTER, &p.name, FontId::proportional(11.0), Color32::WHITE);
    if current {
        painter.rect_stroke(r, CornerRadius::same(6), Stroke::new(2.0, pal().text), StrokeKind::Inside);
    }
    // Mini steps: one row per channel that plays.
    let rows: Vec<&Channel> = b.channels.iter().filter(|c| p.rows.get(&c.id).is_some_and(|r| r.iter().any(|s| s.on))).collect();
    if rows.is_empty() || p.steps == 0 {
        return;
    }
    let body = Rect::from_min_max(pos2(r.left() + 3.0, r.top() + 18.0), pos2(r.right() - 3.0, r.bottom() - 2.0));
    let row_h = (body.height() / rows.len() as f32).min(4.0);
    let step_w = body.width() / f32::from(p.steps);
    for (ri, c) in rows.iter().enumerate() {
        for i in 0..usize::from(p.steps) {
            if p.step(c.id, i).on {
                let x = body.left() + i as f32 * step_w;
                let y = body.top() + ri as f32 * row_h;
                painter.rect_filled(
                    Rect::from_min_size(pos2(x, y), vec2((step_w - 1.0).max(1.0), (row_h - 1.0).max(1.0))),
                    0.0,
                    Color32::WHITE.gamma_multiply(0.8),
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Mixer strip

fn mixer_strip(app: &SoundApp, ui: &mut Ui, b: &Beat, view: &mut View, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("Click a track to see its effects · drag a fader · double-click resets · M mutes · S solos").color(pal().dim).small(),
        );
    });
    let master = app.engine.session().tracks.iter().find(|t| t.kind == soundcraft_model::TrackKind::Master);
    if master.is_none() {
        actions.push(Action::EnsureMaster);
    }
    // Every channel is a mixer track; the Master comes first, as in a pattern DAW's mixer.
    let mut tracks: Vec<(TrackId, String, Color32)> = Vec::new();
    if let Some(m) = master {
        tracks.push((m.id, "Master".to_string(), pal().accent2));
    }
    for (i, c) in b.channels.iter().enumerate() {
        if let Some(t) = c.track.map(TrackId) {
            tracks.push((t, c.name.clone(), crate::theme::rgb(soundcraft_model::TRACK_COLORS[i % soundcraft_model::TRACK_COLORS.len()])));
        }
    }
    // The Master is picked first once it exists (it's made on the mixer's first showing).
    if master.is_some() && !tracks.iter().any(|(t, _, _)| Some(t.0) == view.mix_sel) {
        view.mix_sel = tracks.first().map(|(t, _, _)| t.0);
    }
    let panel_w = 320.0;
    let strips_w = (ui.available_width() - panel_w - 12.0).max(120.0);
    let height = ui.available_height();
    ui.horizontal_top(|ui| {
        ui.allocate_ui(vec2(strips_w, height), |ui| {
            egui::ScrollArea::horizontal().id_salt("beat_mixer_scroll").auto_shrink([false, false]).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (n, (t, name, color)) in tracks.iter().enumerate() {
                        let Some(tr) = app.engine.session().track(*t) else { continue };
                        let fader = Fader::of(&tr.mixer.pan, tr.mixer.volume_db, tr.mixer.mute, tr.mixer.solo);
                        let label = if n == 0 && master.is_some() { name.clone() } else { format!("{}  {name}", n) };
                        if strip(app, ui, *t, &label, *color, fader, view.mix_sel == Some(t.0), actions) {
                            view.mix_sel = Some(t.0);
                        }
                        if n == 0 && master.is_some() {
                            ui.add_space(8.0);
                        }
                    }
                });
            });
        });
        ui.separator();
        if let Some((t, name, _)) = tracks.iter().find(|(t, _, _)| Some(t.0) == view.mix_sel) {
            ui.allocate_ui(vec2(panel_w, height), |ui| ui.vertical(|ui| fx::insert_panel(app, ui, *t, name, view, actions)));
        }
    });
}

/// What a mixer strip shows of a track's mixer.
struct Fader {
    pan: Vec<f32>,
    volume_db: f32,
    mute: bool,
    solo: bool,
}

impl Fader {
    fn of(pan: &[f32], volume_db: f32, mute: bool, solo: bool) -> Self {
        Self { pan: pan.to_vec(), volume_db, mute, solo }
    }
}

/// One mixer track's strip; returns whether it was clicked (to select it).
#[allow(clippy::too_many_arguments)]
fn strip(app: &SoundApp, ui: &mut Ui, t: TrackId, name: &str, color: Color32, mixer: Fader, selected: bool, actions: &mut Vec<Action>) -> bool {
    let p = pal();
    let frame = egui::Frame::NONE
        .fill(if selected { p.card_hi } else { p.card })
        .stroke(Stroke::new(if selected { 2.0 } else { 0.0 }, if selected { p.accent } else { Color32::TRANSPARENT }))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(6, 5));
    let shown = frame.show(ui, |ui| {
        ui.set_width(70.0);
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            let (bar, _) = ui.allocate_exact_size(vec2(58.0, 4.0), Sense::hover());
            ui.painter().rect_filled(bar, CornerRadius::same(2), color);
            let short: String = name.chars().take(10).collect();
            ui.label(egui::RichText::new(short).color(p.text).small()).on_hover_text(name);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                ui.add_space(10.0);
                let pan = pan_of(&mixer.pan);
                if let Some(v) = knob(ui, pan, -1.0, 1.0, 0.0, "Pan", |v| format!("Pan {:+.0}", v * 100.0)) {
                    actions.push(Action::Mixer(t, MixerChange::Pan(v)));
                }
                ui.label(egui::RichText::new(format!("{:+.0}", mixer.volume_db)).color(p.dim).font(FontId::monospace(9.5)));
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.spacing_mut().slider_width = 70.0;
                ui.add_space(8.0);
                // Meter.
                let level = app.meters.get(&t).map_or(0.0, |m| m.level[0].max(m.level[1]));
                let (mr, _) = ui.allocate_exact_size(vec2(7.0, 70.0), Sense::hover());
                ui.painter().rect_filled(mr, CornerRadius::same(3), p.well);
                ui.painter().rect_stroke(mr, CornerRadius::same(3), Stroke::new(1.0, p.line), StrokeKind::Inside);
                let h = (level.clamp(0.0, 1.0)) * mr.height();
                let col = if level > 0.98 {
                    p.rec
                } else if level > 0.7 {
                    p.solo
                } else {
                    p.play
                };
                ui.painter().rect_filled(Rect::from_min_max(pos2(mr.left(), mr.bottom() - h), mr.max), CornerRadius::same(3), col);
                let mut v = mixer.volume_db;
                let r = ui.add(egui::Slider::new(&mut v, -60.0..=12.0).vertical().show_value(false).trailing_fill(true));
                if r.changed() {
                    actions.push(Action::Mixer(t, MixerChange::Volume(v)));
                }
                if r.double_clicked() {
                    actions.push(Action::Mixer(t, MixerChange::Volume(0.0)));
                }
                r.on_hover_text(format!("{:+.1} dB", mixer.volume_db));
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.add_space(6.0);
                let on_text = |on: bool, s: &str| egui::RichText::new(s).small().color(if on { Color32::WHITE } else { p.text });
                if ui
                    .add(egui::Button::new(on_text(mixer.mute, "M")).fill(if mixer.mute { p.mute } else { p.card_hi }).min_size(vec2(24.0, 20.0)))
                    .on_hover_text("Mute")
                    .clicked()
                {
                    actions.push(Action::Mixer(t, MixerChange::Mute(!mixer.mute)));
                }
                if ui
                    .add(egui::Button::new(on_text(mixer.solo, "S")).fill(if mixer.solo { p.accent } else { p.card_hi }).min_size(vec2(24.0, 20.0)))
                    .on_hover_text("Solo")
                    .clicked()
                {
                    actions.push(Action::Mixer(t, MixerChange::Solo(!mixer.solo)));
                }
            });
        });
    });
    shown.response.interact(Sense::click()).clicked()
}

// ---------------------------------------------------------------------------------------------
// Dropped samples

/// Audio files dropped on the channel rack (not on a sample channel, which loads its own) become
/// new Sampler channels.
fn claim_sample_drops(app: &mut SoundApp, ctx: &egui::Context, rack: Rect, actions: &mut Vec<Action>) {
    let over_rack = |pos: Option<Pos2>| pos.is_some_and(|p| rack.contains(p));
    let mut paths = Vec::new();
    let mut keep = Vec::new();
    for (file, pos) in std::mem::take(&mut app.pending_drops) {
        let on_row = pos.is_some_and(|p| app.sample_drop_targets.iter().any(|(r, _)| r.contains(p)));
        if over_rack(pos) && !on_row && file.path().is_absolute() && crate::panels::sampler_window::is_audio_name(file.path()) {
            match crate::dialogs::unicode(file.path()) {
                Ok(path) => paths.push(path.to_string()),
                Err(e) => app.ui.status = crate::localization::error_text(&e.to_string()),
            }
        } else {
            keep.push((file, pos));
        }
    }
    app.pending_drops = keep;
    // Outline the rack while files are dragged over it.
    let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty() && over_rack(i.pointer.latest_pos()));
    if hovering {
        ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("beat_rack_drop"))).rect_stroke(
            rack.shrink(2.0),
            CornerRadius::same(8),
            Stroke::new(2.0, pal().accent),
            StrokeKind::Inside,
        );
    }
    if !paths.is_empty() {
        actions.push(Action::SampleChannels(paths));
    }
}

/// What a dropped file is, by its name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DropKind {
    Audio,
    Midi,
    FlStudio,
}

pub(crate) fn drop_kind(path: &std::path::Path) -> Option<DropKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "mid" | "midi" | "smf" => Some(DropKind::Midi),
        "flp" => Some(DropKind::FlStudio),
        _ if crate::panels::sampler_window::is_audio_name(path) => Some(DropKind::Audio),
        _ => None,
    }
}

/// Files dropped anywhere else in the beat window: audio on the playlist lands in the cell under
/// the pointer (elsewhere it becomes a channel), MIDI becomes a pattern, and an FL Studio project
/// is rebuilt as the beat. Anything else (a Lyfe Music project) is left to the window to open.
fn claim_file_drops(app: &mut SoundApp, ctx: &egui::Context, actions: &mut Vec<Action>) {
    let at = PLAYLIST_AT.with(std::cell::Cell::get);
    let cell = |pos: Option<Pos2>| -> Option<(u16, u32)> {
        let (rect, shown, bar_px) = at?;
        let p = pos.filter(|p| shown.contains(*p))?;
        let bar = ((p.x - rect.left() - LANE_HEAD_W) / bar_px).floor();
        let lane = ((p.y - rect.top() - RULER_H) / LANE_H).floor();
        (bar >= 0.0 && lane >= 0.0).then(|| ((lane as u16).min(beat::MAX_LANES - 1), bar as u32))
    };
    let mut samples = Vec::new();
    let mut keep = Vec::new();
    for (file, pos) in std::mem::take(&mut app.pending_drops) {
        let kind = drop_kind(file.path()).filter(|_| file.path().is_absolute());
        let Some(kind) = kind else {
            keep.push((file, pos));
            continue;
        };
        let path = match crate::dialogs::unicode(file.path()) {
            Ok(p) => p.to_string(),
            Err(e) => {
                app.ui.status = crate::localization::error_text(&e.to_string());
                continue;
            }
        };
        match (kind, cell(pos)) {
            (DropKind::Audio, Some((lane, bar))) => actions.push(Action::DropOnPlaylist(BrowserItem::File(path), lane, bar)),
            (DropKind::Audio, None) => samples.push(path),
            (DropKind::Midi, at) => actions.push(Action::ImportMidi(path, at)),
            (DropKind::FlStudio, _) => actions.push(Action::ImportFlp(path)),
        }
    }
    app.pending_drops = keep;
    if !samples.is_empty() {
        actions.push(Action::SampleChannels(samples));
    }
    // Light up the playlist cell a dragged-in file would land in.
    let hovering = ctx.input(|i| (!i.raw.hovered_files.is_empty()).then(|| i.pointer.latest_pos()).flatten());
    if let (Some(pos), Some((rect, _, bar_px))) = (hovering, at)
        && let Some((lane, bar)) = cell(Some(pos))
    {
        let r = Rect::from_min_size(
            pos2(rect.left() + LANE_HEAD_W + bar as f32 * bar_px, rect.top() + RULER_H + f32::from(lane) * LANE_H),
            vec2(bar_px, LANE_H),
        )
        .shrink2(vec2(1.0, 3.0));
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("beat_file_drop")));
        painter.rect_filled(r, CornerRadius::same(4), pal().accent.gamma_multiply(0.25));
        painter.rect_stroke(r, CornerRadius::same(4), Stroke::new(2.0, pal().accent), StrokeKind::Inside);
    }
}

/// Ask for audio, MIDI or an FL Studio project and bring it into the beat.
fn pick_import(app: &mut SoundApp, kind: DropKind) {
    let picked: Vec<std::path::PathBuf> = match kind {
        DropKind::Audio => app.services.pick_open_many.as_ref().map(|pick| pick("beat.import_audio")).unwrap_or_default(),
        DropKind::Midi => app.services.pick_open.as_ref().and_then(|pick| pick("beat.import_midi", &["mid", "midi", "smf"])).into_iter().collect(),
        DropKind::FlStudio => app.services.pick_open.as_ref().and_then(|pick| pick("beat.import_flp", &["flp"])).into_iter().collect(),
    };
    let mut samples = Vec::new();
    for path in picked {
        match crate::dialogs::unicode(&path) {
            Ok(p) => match kind {
                DropKind::Audio => samples.push(p.to_string()),
                DropKind::Midi => import_midi(app, p, None),
                DropKind::FlStudio => import_flp(app, p),
            },
            Err(e) => app.ui.status = crate::localization::error_text(&e.to_string()),
        }
    }
    if !samples.is_empty() {
        apply(app, vec![Action::SampleChannels(samples)]);
    }
}

/// Add a MIDI file to the beat as a new pattern (placed at `at` when given).
pub(crate) fn import_midi(app: &mut SoundApp, path: &str, at: Option<(u16, u32)>) {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            app.ui.status = format!("Couldn't read {path}: {e}");
            return;
        }
    };
    let name = std::path::Path::new(path).file_stem().and_then(|x| x.to_str()).unwrap_or("MIDI").to_string();
    let before = app.engine.session_arc();
    let mut result = Ok((0, None));
    beat::edit(app.engine.session_mut(), |b| {
        result = soundcraft_engine::beat_import::midi_into(b, &bytes, &name);
        if let (Ok((pid, _)), Some((lane, bar))) = (&result, at) {
            b.place(*pid, lane, bar);
        }
    });
    match result {
        Ok(_) => {
            app.engine.push_undo("Import MIDI", before);
            app.ui.status = format!("Added {name} as a pattern");
        }
        // A refused file changes nothing (no channels are made before the notes are found).
        Err(e) => app.ui.status = e,
    }
}

/// Where FL Studio keeps a sample it saved as `saved` (with `%FLStudioFactoryData%` and the
/// like), or the same file name next to the project.
fn find_fl_sample(saved: &str, project_dir: &std::path::Path) -> Option<String> {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    let installs: Vec<std::path::PathBuf> = ["C:\\Program Files\\Image-Line", "C:\\Program Files (x86)\\Image-Line"]
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(|r| r.flatten().map(|e| e.path()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("FL Studio")))
        .collect();
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let user_data = std::path::Path::new(&home).join("Documents").join("Image-Line").join("FL Studio");
    if let Some(rest) = saved.strip_prefix("%FLStudioFactoryData%") {
        candidates.extend(installs.iter().map(|i| std::path::PathBuf::from(format!("{}{rest}", i.display()))));
    } else if let Some(rest) = saved.strip_prefix("%FLStudioUserData%") {
        candidates.push(std::path::PathBuf::from(format!("{}{rest}", user_data.display())));
    } else {
        // Other %NAME% parts are environment variables.
        let mut s = saved.to_string();
        while let Some(a) = s.find('%') {
            let Some(len) = s[a + 1..].find('%') else { break };
            let value = std::env::var(&s[a + 1..a + 1 + len]).unwrap_or_default();
            s.replace_range(a..a + len + 2, &value);
        }
        candidates.push(s.into());
    }
    let file = saved.rsplit(['\\', '/']).next().unwrap_or(saved);
    for sub in ["", "Audio", "Samples", "Sounds", "Recorded", "Rendered"] {
        candidates.push(project_dir.join(sub).join(file));
    }
    candidates.into_iter().find(|c| c.is_file()).and_then(|c| c.to_str().map(str::to_string))
}

/// Rebuild an FL Studio project as this beat: its channels, patterns, playlist and tempo, with
/// the nearest built-in sound for each instrument. One Undo step brings the old beat back.
pub(crate) fn import_flp(app: &mut SoundApp, path: &str) {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            app.ui.status = format!("Couldn't read {path}: {e}");
            return;
        }
    };
    let dir = std::path::Path::new(path).parent().map(std::path::Path::to_path_buf).unwrap_or_default();
    let imported = match soundcraft_engine::beat_import::read_flp(&bytes, &|s| find_fl_sample(s, &dir)) {
        Ok(i) => i,
        Err(e) => {
            app.ui.status = e;
            return;
        }
    };
    let mut fresh = imported.beat;
    let before = app.engine.session_arc();
    let s = app.engine.session_mut();
    if let Some(old) = beat::load(s) {
        let gone: Vec<u64> = old.channels.iter().filter_map(|c| c.track).collect();
        s.tracks.retain(|t| !gone.contains(&t.id.0));
    }
    if let Some(bpm) = imported.bpm.filter(|b| (20.0..=999.0).contains(b)) {
        let _ = s.tempo.set_tempo(0, bpm);
    }
    beat::compile(s, &mut fresh);
    beat::store(s, &fresh);
    app.engine.push_undo("Import FL Studio Project", before);
    for (cid, sample) in &imported.samples {
        if let Some(t) = fresh.channel(*cid).and_then(|c| c.track) {
            let _ = app.run("mix.sampler_load", json!({"track": t, "path": sample}));
        }
    }
    let name = std::path::Path::new(path).file_stem().and_then(|x| x.to_str()).unwrap_or("project");
    let missing = imported.missing.len();
    app.ui.status = if missing == 0 {
        format!("Brought in {name}: {} channels, {} patterns", fresh.channels.len(), fresh.patterns.len())
    } else {
        format!(
            "Brought in {name}: {} channels, {} patterns ({missing} samples not found; those use built-in sounds)",
            fresh.channels.len(),
            fresh.patterns.len()
        )
    };
}

/// Something dragged from the browser and let go over the channel rack becomes a channel.
fn rack_drop(ctx: &egui::Context, rack: &egui::Response, actions: &mut Vec<Action>) {
    if !egui::DragAndDrop::has_payload_of_type::<BrowserItem>(ctx) {
        return;
    }
    let over = ctx.pointer_latest_pos().is_some_and(|p| rack.rect.contains(p) && ctx.layer_id_at(p) == Some(rack.layer_id));
    if !over || SWAP_HOVER.with(std::cell::Cell::get) {
        return;
    }
    ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("beat_rack_drop"))).rect_stroke(
        rack.rect.shrink(2.0),
        CornerRadius::same(8),
        Stroke::new(2.0, pal().accent),
        StrokeKind::Inside,
    );
    if ctx.input(|i| i.pointer.any_released())
        && let Some(item) = egui::DragAndDrop::take_payload::<BrowserItem>(ctx)
    {
        match (*item).clone() {
            BrowserItem::Sound(name, sound) => actions.push(Action::Edit("Add Channel", Box::new(move |b| add_channel(b, &name, sound)))),
            BrowserItem::File(path) => actions.push(Action::SampleChannels(vec![path])),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Piano roll

/// Row height and step width of the piano roll at its default zoom: big enough to read and hit.
const KEY_H_DEFAULT: f32 = 20.0;
const PR_STEP_W_DEFAULT: f32 = 40.0;
const PR_KEYS_W: f32 = 58.0;
const PR_RULER_H: f32 = 20.0;
/// The velocity lane under the grid.
const PR_VEL_H: f32 = 104.0;
const PR_TOP_KEY: u8 = 108;
const PR_BOTTOM_KEY: u8 = 24;
const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// Piano-roll tools.
const TOOL_DRAW: u8 = 0;
const TOOL_PAINT: u8 = 1;
const TOOL_DELETE: u8 = 2;

/// Chord stamps: (name, semitones above the clicked key, what it sounds like).
const CHORDS: [(&str, &[u8], &str); 6] = [
    ("Single note", &[0], "one note per click"),
    ("Major", &[0, 4, 7], "happy and bright"),
    ("Minor", &[0, 3, 7], "sad or moody"),
    ("Seventh", &[0, 4, 7, 10], "bluesy, wants to move on"),
    ("Minor 7th", &[0, 3, 7, 10], "smooth and jazzy"),
    ("Power (5th)", &[0, 7, 12], "strong and open"),
];

fn note_name(key: u8) -> String {
    format!("{}{}", NOTE_NAMES[usize::from(key % 12)], i32::from(key) / 12 - 1)
}

/// The piano roll's (row height, step width) at the view's zoom.
fn roll_zoom(view: &View) -> (f32, f32) {
    (if view.pr_key_h > 0.0 { view.pr_key_h } else { KEY_H_DEFAULT }, if view.pr_step_w > 0.0 { view.pr_step_w } else { PR_STEP_W_DEFAULT })
}

fn is_black(key: u8) -> bool {
    matches!(key % 12, 1 | 3 | 6 | 8 | 10)
}

/// Scales for the piano roll: (name, semitones above the root). Index 0 is off; 1 major and 2
/// minor keep their old numbers.
const SCALES: &[(&str, &[u8])] = &[
    ("Off", &[]),
    ("Major", &[0, 2, 4, 5, 7, 9, 11]),
    ("Minor", &[0, 2, 3, 5, 7, 8, 10]),
    ("Harmonic minor", &[0, 2, 3, 5, 7, 8, 11]),
    ("Melodic minor", &[0, 2, 3, 5, 7, 9, 11]),
    ("Major pentatonic", &[0, 2, 4, 7, 9]),
    ("Minor pentatonic", &[0, 3, 5, 7, 10]),
    ("Blues", &[0, 3, 5, 6, 7, 10]),
    ("Dorian", &[0, 2, 3, 5, 7, 9, 10]),
    ("Phrygian", &[0, 1, 3, 5, 7, 8, 10]),
    ("Lydian", &[0, 2, 4, 6, 7, 9, 11]),
    ("Mixolydian", &[0, 2, 4, 5, 7, 9, 10]),
    ("Locrian", &[0, 1, 3, 5, 6, 8, 10]),
    ("Phrygian dominant", &[0, 1, 4, 5, 7, 8, 10]),
    ("Hungarian minor", &[0, 2, 3, 6, 7, 8, 11]),
    ("Neapolitan minor", &[0, 1, 3, 5, 7, 8, 11]),
    ("Romanian minor", &[0, 2, 3, 6, 7, 9, 10]),
    ("Arabic (double harmonic)", &[0, 1, 4, 5, 7, 8, 11]),
    ("Persian", &[0, 1, 4, 5, 6, 8, 11]),
    ("Egyptian", &[0, 2, 5, 7, 10]),
    ("Hirajoshi", &[0, 2, 3, 7, 8]),
    ("Japanese (Insen)", &[0, 1, 5, 7, 10]),
    ("Iwato", &[0, 1, 5, 6, 10]),
    ("Bebop major", &[0, 2, 4, 5, 7, 8, 9, 11]),
    ("Bebop dominant", &[0, 2, 4, 5, 7, 9, 10, 11]),
    ("Whole tone", &[0, 2, 4, 6, 8, 10]),
    ("Diminished", &[0, 2, 3, 5, 6, 8, 9, 11]),
    ("Enigmatic", &[0, 1, 4, 6, 8, 10, 11]),
    ("Prometheus", &[0, 2, 4, 6, 9, 10]),
    ("Chromatic", &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
];

/// Semitones of a scale kind above its root.
fn scale_steps(kind: u8) -> &'static [u8] {
    SCALES.get(usize::from(kind)).map_or(&[], |s| s.1)
}

/// The nearest key in the scale (the lower one on a tie); any key when the scale is off.
fn snap_to_scale(key: u8, scale: (u8, u8)) -> u8 {
    if scale.1 == 0 {
        return key;
    }
    (0..12u8).flat_map(|d| [key.checked_sub(d), key.checked_add(d)]).flatten().find(|k| *k <= 127 && in_scale(*k, scale)).unwrap_or(key)
}

fn in_scale(key: u8, scale: (u8, u8)) -> bool {
    let steps = scale_steps(scale.1);
    steps.is_empty() || steps.contains(&((key + 12 - scale.0 % 12) % 12))
}

fn scale_name(s: (u8, u8)) -> String {
    match SCALES.get(usize::from(s.1)) {
        None | Some(("Off", _)) => "Off".to_string(),
        Some((name, _)) => format!("{} {}", NOTE_NAMES[usize::from(s.0 % 12)], name.to_lowercase()),
    }
}

/// A small keyboard button that opens the piano roll of a pitched channel.
fn piano_button(ui: &mut Ui, p: &Pattern, c: &Channel, view: &mut View) {
    let (r, resp) = ui.allocate_exact_size(vec2(22.0, STEP_H), Sense::click());
    if !c.sound.pitched() {
        return;
    }
    let open = view.piano == Some(c.id);
    let has_notes = p.notes.get(&c.id).is_some_and(|n| !n.is_empty());
    let painter = ui.painter();
    painter.rect_filled(
        r,
        CornerRadius::same(5),
        if open {
            pal().accent
        } else if resp.hovered() {
            pal().card_hi
        } else {
            pal().card
        },
    );
    // Three white keys and two black ones.
    let keys = Rect::from_center_size(r.center(), vec2(14.0, 14.0));
    for i in 0..3 {
        let k = Rect::from_min_size(keys.min + vec2(i as f32 * 4.7, 0.0), vec2(4.0, 14.0));
        painter.rect_filled(k, CornerRadius::same(1), if has_notes { Color32::WHITE } else { pal().text.gamma_multiply(0.7) });
    }
    for i in [0.0f32, 1.0] {
        painter.rect_filled(Rect::from_min_size(keys.min + vec2(3.2 + i * 4.7, 0.0), vec2(2.6, 8.0)), CornerRadius::ZERO, Color32::BLACK);
    }
    let resp = resp.on_hover_text("Piano roll: draw melodies and chords");
    if resp.clicked() {
        view.piano = if open { None } else { Some(c.id) };
    }
}

/// The channel and pattern the piano roll shows, closing it when there is nothing to show.
fn piano_target(b: &Beat, view: &mut View) -> Option<(Channel, Pattern)> {
    let cid = view.piano?;
    match (b.channel(cid).cloned(), b.pattern(b.current).cloned()) {
        (Some(c), Some(p)) if c.sound.pitched() => Some((c, p)),
        _ => {
            view.piano = None;
            None
        }
    }
}

/// Where the docked piano roll was drawn last frame (for tests and tools).
pub(crate) fn piano_rect_id() -> egui::Id {
    egui::Id::unique("lyfe-beat-piano-rect")
}

fn piano_roll(app: &SoundApp, ui: &mut Ui, b: &Beat, view: &mut View, actions: &mut Vec<Action>) {
    let Some((c, p)) = piano_target(b, view) else { return };
    let area = ui.max_rect();
    ui.ctx().data_mut(|d| d.insert_temp(piano_rect_id(), area));
    instrument_bar(ui, b, &p, &c, view);
    // Up in the corner, like a window's maximize button.
    let full = app.ui.piano_full;
    let tip = if full { "Back to a floating window (remembered next time)" } else { "Fill the window (remembered next time)" };
    let corner = Rect::from_min_size(pos2(area.right() - 132.0, area.top()), vec2(132.0, 22.0));
    if ui.put(corner, egui::Button::new(if full { "Exit full screen" } else { "Full screen" })).on_hover_text(tip).clicked() {
        actions.push(Action::PianoFull(!full));
    }
    ui.add_space(4.0);
    piano_toolbar(ui, view);
    if matches!(c.sound, Sound::Bass808) {
        tick_box(ui, &mut view.slide, "Draw slide notes");
    }
    ui.add_space(4.0);
    roll_hint(ui, view);
    ui.add_space(4.0);
    let tick = playhead_tick(app, b, &p);
    piano_grid(ui, b, &p, &c, tick, view, actions);
}

/// The instrument being written for, switchable in place: first those with notes in this
/// pattern, then every instrument that plays notes.
fn instrument_bar(ui: &mut Ui, b: &Beat, p: &Pattern, c: &Channel, view: &mut View) {
    ui.horizontal(|ui| {
        let label = ui.label(egui::RichText::new("Instrument").color(pal().dim));
        let pitched: Vec<&Channel> = b.channels.iter().filter(|ch| ch.sound.pitched()).collect();
        let with_notes: Vec<&Channel> = pitched.iter().copied().filter(|ch| p.notes.get(&ch.id).is_some_and(|n| !n.is_empty())).collect();
        egui::ComboBox::from_id_salt("pr_instrument")
            .selected_text(egui::RichText::new(&c.name).strong().color(pal().accent2))
            .width(190.0)
            .show_ui(ui, |ui| {
                for (title, list) in [("In this pattern", with_notes), ("All instruments", pitched)] {
                    if list.is_empty() {
                        continue;
                    }
                    ui.label(egui::RichText::new(title).small().color(pal().dim));
                    for ch in list {
                        if ui.selectable_label(ch.id == c.id, &ch.name).clicked() {
                            view.piano = Some(ch.id);
                        }
                    }
                }
            })
            .response
            .labelled_by(label.id)
            .on_hover_text("Switch which instrument you're writing notes for");
        let bars = p.bars();
        ui.label(egui::RichText::new(format!("{}  ·  {bars} bar{}", p.name, if bars == 1 { "" } else { "s" })).color(pal().dim));
    });
}

fn piano_toolbar(ui: &mut Ui, view: &mut View) {
    ui.horizontal_wrapped(|ui| {
        for (tool, name, tip) in [
            (TOOL_DRAW, "Draw", "Click to place notes · drag a note to move it · drag its right edge to lengthen it"),
            (TOOL_PAINT, "Paint", "Drag across the grid to paint a run of notes"),
            (TOOL_DELETE, "Delete", "Click or drag over notes to remove them"),
        ] {
            if pill(ui, name, view.pr_tool == tool, pal().accent).on_hover_text(tip).clicked() {
                view.pr_tool = tool;
            }
        }
        divider(ui);
        let len_label = ui.label(egui::RichText::new("Note length").color(pal().dim));
        let len = if view.note_len == 0 { beat::STEP_TICKS as u32 } else { view.note_len };
        let label = |t: u32| match t / beat::STEP_TICKS as u32 {
            1 => "1/16".to_string(),
            2 => "1/8".to_string(),
            4 => "1/4".to_string(),
            8 => "1/2".to_string(),
            16 => "1 bar".to_string(),
            n => format!("{n} steps"),
        };
        egui::ComboBox::from_id_salt("pr_len")
            .selected_text(label(len))
            .width(70.0)
            .show_ui(ui, |ui| {
                for n in [1u32, 2, 4, 8, 16] {
                    let t = n * beat::STEP_TICKS as u32;
                    if ui.selectable_label(len == t, label(t)).clicked() {
                        view.note_len = t;
                    }
                }
            })
            .response
            .labelled_by(len_label.id);
        let scale_label = ui.label(egui::RichText::new("Scale").color(pal().dim));
        egui::ComboBox::from_id_salt("pr_scale_root")
            .selected_text(NOTE_NAMES[usize::from(view.scale.0 % 12)])
            .width(44.0)
            .show_ui(ui, |ui| {
                for root in 0..12u8 {
                    if ui.selectable_label(view.scale.0 == root, NOTE_NAMES[usize::from(root)]).clicked() {
                        view.scale.0 = root;
                    }
                }
            })
            .response
            .labelled_by(scale_label.id)
            .on_hover_text("Root note");
        egui::ComboBox::from_id_salt("pr_scale")
            .selected_text(SCALES.get(usize::from(view.scale.1)).map_or("Off", |s| s.0))
            .width(130.0)
            .height(420.0)
            .show_ui(ui, |ui| {
                for (kind, (name, _)) in SCALES.iter().enumerate() {
                    let kind = kind as u8;
                    if ui.selectable_label(view.scale.1 == kind, *name).clicked() {
                        view.scale.1 = kind;
                    }
                }
            })
            .response
            .on_hover_text("Scale: its notes are tinted in the grid");
        // A lit button that says which it is, so on and off can't be mistaken for each other.
        let snapping = view.snaps();
        let snap = ui.add_enabled_ui(view.scale.1 != 0, |ui| {
            pill(ui, if snapping { "Snap to scale: On" } else { "Snap to scale: Off" }, snapping, pal().accent)
        });
        let snap = snap.inner.on_hover_text(if snapping {
            "Notes you draw land on the nearest note of the scale. Click to draw on any key"
        } else {
            "Notes land exactly where you click. Click to keep them in the scale"
        });
        if snap.on_disabled_hover_text("Pick a scale first").clicked() {
            view.snap_scale = !view.snap_scale;
        }
        let chord_label = ui.label(egui::RichText::new("Chord stamp").color(pal().dim));
        egui::ComboBox::from_id_salt("pr_chord")
            .selected_text(CHORDS[usize::from(view.chord).min(CHORDS.len() - 1)].0)
            .width(100.0)
            .show_ui(ui, |ui| {
                for (i, (name, _, about)) in CHORDS.iter().enumerate() {
                    if ui.selectable_label(usize::from(view.chord) == i, *name).on_hover_text(*about).clicked() {
                        view.chord = i as u8;
                    }
                }
            })
            .response
            .labelled_by(chord_label.id);
        divider(ui);
        let (kh, sw) = roll_zoom(view);
        ui.label(egui::RichText::new("Zoom").color(pal().dim));
        if ui.small_button("\u{2212}").on_hover_text("Zoom out (Ctrl+wheel)").clicked() {
            view.pr_step_w = (sw / 1.25).max(16.0);
        }
        if ui.small_button("+").on_hover_text("Zoom in (Ctrl+wheel)").clicked() {
            view.pr_step_w = (sw * 1.25).min(140.0);
        }
        ui.label(egui::RichText::new("Rows").color(pal().dim));
        if ui.small_button("\u{2212}").on_hover_text("Shorter rows: see more keys").clicked() {
            view.pr_key_h = (kh - 3.0).max(12.0);
        }
        if ui.small_button("+").on_hover_text("Taller rows: bigger notes").clicked() {
            view.pr_key_h = (kh + 3.0).min(36.0);
        }
    });
}

/// A quiet line under the toolbar that explains the scale and chord choices in plain words, and
/// names the notes a click will place. Not interactive.
fn roll_hint(ui: &mut Ui, view: &View) {
    let mut lines: Vec<String> = Vec::new();
    if view.scale.1 != 0 {
        let names: Vec<&str> = scale_steps(view.scale.1).iter().map(|s| NOTE_NAMES[usize::from((view.scale.0 + s) % 12)]).collect();
        lines.push(format!(
            "{}: {}  \u{2014}  the tinted rows are in this key. {}",
            scale_name(view.scale),
            names.join(" \u{00B7} "),
            if view.snap_scale { "Notes you draw snap to them." } else { "You can draw on any row." }
        ));
    }
    if view.chord != 0 {
        let (name, offs, about) = CHORDS[usize::from(view.chord).min(CHORDS.len() - 1)];
        let root = view.pr_hover_key.unwrap_or(60);
        let names: Vec<String> = chord_keys(root, view.chord).into_iter().map(note_name).collect();
        let shape: Vec<String> = offs.iter().map(|o| format!("+{o}")).collect();
        let lead = if view.pr_hover_key.is_some() { "a click here places" } else { "on C4 a click places" };
        lines.push(format!(
            "{name} chord ({about}): {lead} {}  \u{2014}  the clicked key plus {} semitones. The outlines show where they'll go.",
            names.join(" \u{00B7} "),
            shape[1..].join(", ")
        ));
    }
    if lines.is_empty() {
        lines.push(
            "Hint: pick a Scale to tint the notes that fit your song's key, or a Chord stamp to place a whole chord with one click.".to_string(),
        );
    }
    egui::Frame::NONE.fill(pal().well).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        for l in lines {
            ui.add(egui::Label::new(egui::RichText::new(l).color(pal().dim).small()).selectable(false));
        }
    });
}

fn chord_keys(root: u8, chord: u8) -> Vec<u8> {
    CHORDS[usize::from(chord).min(CHORDS.len() - 1)].1.iter().map(|o| root.saturating_add(*o).min(127)).collect()
}

fn dragged_note(n: PNote, resize: bool, tick: i64, key: i32, grab_t: i64, grab_k: i32) -> PNote {
    let snap = |t: i64| ((t + beat::STEP_TICKS / 2) / beat::STEP_TICKS) * beat::STEP_TICKS;
    if resize {
        let end = snap(tick).max(i64::from(n.start) + beat::STEP_TICKS);
        PNote { len: u32::try_from(end - i64::from(n.start)).unwrap_or(n.len), ..n }
    } else {
        let start = snap(tick - grab_t).max(0);
        PNote { start: u32::try_from(start).unwrap_or(n.start), key: (key - grab_k).clamp(0, 127) as u8, ..n }
    }
}

/// How a drag changed a note: (start, key, length).
fn note_delta(from: PNote, to: PNote) -> (i64, i32, i64) {
    (i64::from(to.start) - i64::from(from.start), i32::from(to.key) - i32::from(from.key), i64::from(to.len) - i64::from(from.len))
}

/// `n` moved and stretched by `d` (see [`note_delta`]), kept on the grid.
fn shift_note(n: PNote, (dt, dk, dl): (i64, i32, i64)) -> PNote {
    PNote {
        start: u32::try_from((i64::from(n.start) + dt).max(0)).unwrap_or(n.start),
        key: (i32::from(n.key) + dk).clamp(0, 127) as u8,
        len: u32::try_from((i64::from(n.len) + dl).max(1)).unwrap_or(n.len),
        ..n
    }
}

/// The piano roll's keys: Ctrl+A selects every note, Delete removes the selection, Escape
/// lets go of it. A selection is dropped when the notes change under it.
fn roll_keys(ui: &Ui, view: &mut View, notes: &[PNote], (pid, cid): (u64, u64), actions: &mut Vec<Action>) {
    if view.pr_sel_for != (cid, notes.len()) {
        view.pr_sel.clear();
        view.pr_sel_for = (cid, notes.len());
    }
    if ui.ctx().egui_wants_keyboard_input() {
        return;
    }
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::A)) {
        view.pr_sel = (0..notes.len()).collect();
    }
    if view.pr_sel.is_empty() {
        return;
    }
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        view.pr_sel.clear();
    } else if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Delete) || i.consume_key(egui::Modifiers::NONE, egui::Key::Backspace))
    {
        let mut gone = std::mem::take(&mut view.pr_sel);
        gone.sort_unstable();
        actions.push(Action::Edit(
            "Delete Notes",
            Box::new(move |b| {
                for &i in gone.iter().rev() {
                    b.remove_note(pid, cid, i);
                }
            }),
        ));
    }
}

fn draw_roll_note(painter: &egui::Painter, r: Rect, color: Color32, shown: PNote) {
    // Softer notes are a little darker.
    let k = 0.35 * (1.0 - f32::from(shown.vel) / 127.0);
    painter.rect_filled(r, CornerRadius::same(3), color.lerp_to_gamma(Color32::BLACK, k));
    painter.rect_stroke(r, CornerRadius::same(3), Stroke::new(1.0, color.lerp_to_gamma(Color32::BLACK, 0.35)), StrokeKind::Inside);
    if shown.slide {
        painter.line_segment([r.left_bottom(), r.right_top()], Stroke::new(1.5, Color32::WHITE));
    }
    if r.width() > 24.0 && r.height() >= 11.0 {
        painter.with_clip_rect(r).text(
            pos2(r.left() + 4.0, r.center().y),
            Align2::LEFT_CENTER,
            note_name(shown.key),
            FontId::proportional((r.height() * 0.55).clamp(9.0, 13.0)),
            pal().on_accent,
        );
    }
}

/// The piano roll's keyboard (sticky on the left) and bar ruler (sticky on top), drawn over the
/// grid; returns their rects so clicks on them do not draw notes. Keys in the chosen scale are
/// tinted and named, like the rows beside them.
#[allow(clippy::too_many_arguments)]
fn roll_overlays(
    painter: &egui::Painter,
    rect: Rect,
    keys_x: f32,
    ruler_y: f32,
    (first, last): (usize, usize),
    pattern_end: usize,
    (kh, sw): (f32, f32),
    scale: (u8, u8),
) -> (Rect, Rect) {
    let width = rect.width();
    let grid_top = rect.top() + PR_RULER_H;
    let y_of = |key: u8| grid_top + f32::from(PR_TOP_KEY - key.clamp(PR_BOTTOM_KEY, PR_TOP_KEY)) * kh;
    let keyboard = Rect::from_min_max(pos2(keys_x, grid_top), pos2(keys_x + PR_KEYS_W, rect.bottom()));
    for k in PR_BOTTOM_KEY..=PR_TOP_KEY {
        let key_r = Rect::from_min_size(pos2(keys_x, y_of(k)), vec2(PR_KEYS_W, kh));
        let fits = scale.1 != 0 && in_scale(k, scale);
        let mut fill = if is_black(k) { pal().key_black } else { pal().key_white };
        if fits {
            fill = fill.lerp_to_gamma(pal().accent, if is_black(k) { 0.45 } else { 0.3 });
        }
        // Black keys are shorter, like a real keyboard.
        let shape = if is_black(k) { Rect::from_min_size(key_r.min, vec2(PR_KEYS_W * 0.62, kh)) } else { key_r };
        if is_black(k) {
            painter.rect_filled(key_r.shrink2(vec2(0.0, 0.5)), CornerRadius::ZERO, pal().key_white);
        }
        painter.rect_filled(shape.shrink2(vec2(0.0, 0.5)), CornerRadius { ne: 3, se: 3, ..Default::default() }, fill);
        painter.line_segment([key_r.left_bottom(), key_r.right_bottom()], Stroke::new(1.0, pal().roll_line));
        let root = fits && k % 12 == scale.0 % 12;
        if (k % 12 == 0 || root) && kh >= 11.0 {
            painter.text(
                pos2(key_r.right() - 4.0, key_r.center().y),
                Align2::RIGHT_CENTER,
                note_name(k),
                if root { crate::theme::bold((kh * 0.5).clamp(9.0, 12.0)) } else { FontId::proportional((kh * 0.5).clamp(9.0, 12.0)) },
                Color32::from_gray(70),
            );
        }
    }
    painter.rect_stroke(keyboard, CornerRadius::ZERO, Stroke::new(1.0, pal().line), StrokeKind::Inside);
    // Bar ruler (sticky on top).
    let ruler = Rect::from_min_size(pos2(rect.left(), ruler_y), vec2(width, PR_RULER_H));
    painter.rect_filled(ruler, 0.0, pal().panel);
    for bar in (first / 16)..=(last / 16) {
        let x = rect.left() + PR_KEYS_W + (bar * 16) as f32 * sw;
        painter.line_segment([pos2(x, ruler.top() + 4.0), pos2(x, ruler.bottom())], Stroke::new(1.0, pal().line));
        let past = bar * 16 >= pattern_end;
        painter.text(
            pos2(x + 4.0, ruler.center().y),
            Align2::LEFT_CENTER,
            format!("{}", bar + 1),
            FontId::proportional(11.0),
            if past { pal().dim.gamma_multiply(0.6) } else { pal().text },
        );
    }
    painter.rect_filled(Rect::from_min_size(pos2(keys_x, ruler_y), vec2(PR_KEYS_W, PR_RULER_H)), 0.0, pal().panel);
    (keyboard, ruler)
}

/// The piano roll's rows (tinted for the scale), the dimmed area past the pattern's end and the
/// step, beat and bar lines in view; returns the first and last step in view.
fn roll_background(
    painter: &egui::Painter,
    rect: Rect,
    clip: Rect,
    (kh, sw): (f32, f32),
    scale: (u8, u8),
    pattern_end: usize,
    shown_steps: usize,
) -> (usize, usize) {
    let width = rect.width();
    let grid_top = rect.top() + PR_RULER_H;
    let y_of = |key: u8| grid_top + f32::from(PR_TOP_KEY - key.clamp(PR_BOTTOM_KEY, PR_TOP_KEY)) * kh;
    // Rows: the chosen scale's rows tinted, its root a little more.
    for k in PR_BOTTOM_KEY..=PR_TOP_KEY {
        let y = y_of(k);
        let row = Rect::from_min_size(pos2(rect.left() + PR_KEYS_W, y), vec2(width - PR_KEYS_W, kh));
        let base = if is_black(k) { pal().roll_black } else { pal().roll_white };
        let fill = if scale.1 != 0 && in_scale(k, scale) {
            base.lerp_to_gamma(pal().accent, if k % 12 == scale.0 % 12 { 0.22 } else { 0.12 })
        } else {
            base
        };
        painter.rect_filled(row, 0.0, fill);
        painter.line_segment([pos2(row.left(), y + kh), pos2(row.right(), y + kh)], Stroke::new(1.0, pal().roll_line));
    }
    // Past the pattern's end: dimmed, but still drawable.
    let end_x = rect.left() + PR_KEYS_W + pattern_end as f32 * sw;
    painter.rect_filled(Rect::from_min_max(pos2(end_x, grid_top), rect.max), 0.0, pal().bg.gamma_multiply(0.45));
    // Columns: steps, beats, bars (only those in view).
    let first = (((clip.left() - rect.left() - PR_KEYS_W) / sw).floor().max(0.0)) as usize;
    let last = ((((clip.right() - rect.left() - PR_KEYS_W) / sw).ceil()) as usize + 1).min(shown_steps);
    for i in first..=last {
        let x = rect.left() + PR_KEYS_W + i as f32 * sw;
        let (w, col) = if i % 16 == 0 {
            (1.5, pal().line)
        } else if i % 4 == 0 {
            (1.0, pal().line.gamma_multiply(0.8))
        } else {
            (1.0, pal().line.gamma_multiply(0.35))
        };
        painter.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(w, col));
    }
    (first, last)
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn piano_grid(ui: &mut Ui, b: &Beat, p: &Pattern, c: &Channel, playhead: Option<i64>, view: &mut View, actions: &mut Vec<Action>) {
    let (kh, sw) = roll_zoom(view);
    let pid = p.id;
    let cid = c.id;
    let steps = usize::from(p.steps);
    // The grid always runs well past the pattern's end; drawing there makes the pattern longer,
    // and the grid grows with it, so there is no last bar.
    let pattern_end = p.bars() as usize * usize::from(beat::STEPS_PER_BAR);
    let shown_steps = (p.bars() as usize + 8).max(16) * usize::from(beat::STEPS_PER_BAR);
    let keys = usize::from(PR_TOP_KEY - PR_BOTTOM_KEY) + 1;
    let width = PR_KEYS_W + shown_steps as f32 * sw;
    let height = PR_RULER_H + keys as f32 * kh;
    let notes: Vec<PNote> = p.notes.get(&cid).cloned().unwrap_or_default();
    let color = pal().accent;
    let tick_px = sw / beat::STEP_TICKS as f32;
    let len = if view.note_len == 0 { beat::STEP_TICKS as u32 } else { view.note_len };
    // Ctrl+wheel zooms in and out of time while the pointer is over the roll.
    let zoom = wheel_zoom(ui);
    if zoom != 1.0 {
        view.pr_step_w = (sw * zoom).clamp(16.0, 140.0);
    }
    roll_keys(ui, view, &notes, (pid, cid), actions);
    let sel = view.pr_sel.clone();
    let grid_h = (ui.available_height() - PR_VEL_H - 6.0).max(140.0);
    let mut hover_key = None;
    let mut content_left = ui.max_rect().left();
    egui::ScrollArea::both().id_salt("pr_scroll").max_height(grid_h).auto_shrink([false, false]).scroll_source(NO_DRAG_SCROLL).show(ui, |ui| {
        let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click_and_drag());
        middle_pan(ui);
        content_left = rect.left();
        // Start scrolled to the middle of the keyboard (around C4).
        let first = egui::Id::unique(("pr_scrolled", cid));
        if !ui.ctx().data(|d| d.get_temp::<bool>(first).unwrap_or(false)) {
            let y = rect.top() + PR_RULER_H + f32::from(PR_TOP_KEY - 76) * kh;
            ui.scroll_to_rect(Rect::from_min_size(pos2(rect.left(), y), vec2(10.0, 200.0)), Some(egui::Align::Min));
            ui.ctx().data_mut(|d| d.insert_temp(first, true));
        }
        let painter = ui.painter_at(rect);
        let clip = ui.clip_rect();
        // The keyboard and the bar ruler stay put while the grid scrolls under them.
        let keys_x = rect.left().max(clip.left());
        let ruler_y = rect.top().max(clip.top());
        let keys_right = keys_x + PR_KEYS_W;
        let ruler_bottom = ruler_y + PR_RULER_H;
        let grid_top = rect.top() + PR_RULER_H;
        let y_of = |key: u8| grid_top + f32::from(PR_TOP_KEY - key.clamp(PR_BOTTOM_KEY, PR_TOP_KEY)) * kh;
        let x_of = |tick: i64| rect.left() + PR_KEYS_W + tick as f32 * tick_px;
        let end_x = rect.left() + PR_KEYS_W + pattern_end as f32 * sw;
        let (first, last) = roll_background(&painter, rect, clip, (kh, sw), view.scale, pattern_end, shown_steps);
        painter.line_segment([pos2(end_x, grid_top), pos2(end_x, rect.bottom())], Stroke::new(2.0, pal().accent2));
        // Ghost: the channel's step-sequencer hits, faint, for reference.
        for i in 0..steps {
            let s = p.step(cid, i);
            if s.on {
                let key = c.sound.note(s.pitch);
                let r = Rect::from_min_size(pos2(x_of(i as i64 * beat::STEP_TICKS), y_of(key)), vec2(sw, kh)).shrink(1.0);
                painter.rect_stroke(r, CornerRadius::same(3), Stroke::new(1.0, color.gamma_multiply(0.6)), StrokeKind::Inside);
            }
        }
        // Notes (the dragged one where the pointer has it).
        let pointer = ui.ctx().input(|i| i.pointer.interact_pos());
        let to_tick = |x: f32| ((x - rect.left() - PR_KEYS_W) / tick_px) as i64;
        let to_key = |y: f32| (i32::from(PR_TOP_KEY) - ((y - grid_top) / kh).floor() as i32).clamp(i32::from(PR_BOTTOM_KEY), i32::from(PR_TOP_KEY));
        let snap = |t: i64| (t / beat::STEP_TICKS) * beat::STEP_TICKS;
        let in_grid = |pos: Pos2| rect.contains(pos) && clip.contains(pos) && pos.x > keys_right && pos.y > ruler_bottom;
        let mut hovered: Option<(usize, bool)> = None;
        let mut note_rects: Vec<Rect> = Vec::with_capacity(notes.len());
        // Dragging a selected note takes the whole selection with it.
        let dragged = match (view.note_drag, pointer) {
            (Some((di, resize, grab_t, grab_k)), Some(pos)) => {
                notes.get(di).map(|n| (di, *n, dragged_note(*n, resize, to_tick(pos.x), to_key(pos.y), grab_t, grab_k)))
            }
            _ => None,
        };
        let group = dragged.filter(|(di, _, _)| sel.contains(di)).map(|(_, from, to)| note_delta(from, to));
        for (i, n) in notes.iter().enumerate() {
            let shown = match (dragged, group) {
                (_, Some(d)) if sel.contains(&i) => shift_note(*n, d),
                (Some((di, _, to)), _) if di == i => to,
                _ => *n,
            };
            let r = Rect::from_min_size(pos2(x_of(i64::from(shown.start)), y_of(shown.key)), vec2(shown.len as f32 * tick_px, kh))
                .shrink2(vec2(0.5, 1.0));
            note_rects.push(r);
            draw_roll_note(&painter, r, color, shown);
            if sel.contains(&i) {
                painter.rect_stroke(r.expand(1.0), CornerRadius::same(4), Stroke::new(2.0, pal().text), StrokeKind::Outside);
            }
            if let Some(pos) = pointer
                && r.contains(pos)
                && in_grid(pos)
            {
                hovered = Some((i, pos.x > r.right() - 6.0));
            }
        }
        // Where a click would put notes: outlines of the whole chord, so you can see it first.
        if view.pr_tool != TOOL_DELETE
            && hovered.is_none()
            && view.note_drag.is_none()
            && let Some(pos) = pointer.filter(|p| in_grid(*p))
        {
            let key = view.lands_on(to_key(pos.y) as u8);
            hover_key = Some(key);
            let start = snap(to_tick(pos.x)).max(0);
            for k in chord_keys(key, if view.pr_tool == TOOL_DRAW { view.chord } else { 0 }) {
                let r = Rect::from_min_size(pos2(x_of(start), y_of(k)), vec2(len as f32 * tick_px, kh)).shrink2(vec2(0.5, 1.0));
                painter.rect_filled(r, CornerRadius::same(3), color.gamma_multiply(0.18));
                painter.rect_stroke(r, CornerRadius::same(3), Stroke::new(1.5, color.gamma_multiply(0.8)), StrokeKind::Inside);
            }
        }
        // Playhead.
        if let Some(t) = playhead {
            let x = x_of(t);
            painter.line_segment([pos2(x, grid_top), pos2(x, rect.bottom())], Stroke::new(1.5, pal().play));
        }
        roll_overlays(&painter, rect, keys_x, ruler_y, (first, last), pattern_end, (kh, sw), view.scale);
        // Click or drag along the ruler: the playhead goes there.
        let origin = pressed_at(ui.ctx().input(|i| i.pointer.press_origin()), &resp, pointer);
        if (resp.clicked() || resp.dragged_by(egui::PointerButton::Primary))
            && origin.is_some_and(|o| o.y < ruler_bottom && o.x > keys_right)
            && let Some(pos) = pointer
        {
            let tick = (to_tick(pos.x).max(0) / beat::STEP_TICKS) * beat::STEP_TICKS;
            // In Song mode, inside this pattern's first clip.
            let base = if b.song_mode {
                b.placements.iter().filter(|pl| pl.pattern == pid).map(|pl| i64::from(pl.bar) * i64::from(beat::BAR_TICKS)).min().unwrap_or(0)
            } else {
                0
            };
            actions.push(Action::LocateTick(base + tick));
        }
        let in_ruler = origin.is_some_and(|o| o.y < ruler_bottom);
        // The keys down the side play (harder toward their tip), and so does a note while it is
        // held or moved.
        if (resp.is_pointer_button_down_on() || resp.clicked())
            && !in_ruler
            && let (Some(o), Some(pos)) = (origin, pointer)
        {
            let on_note = || note_rects.iter().position(|r| r.contains(o)).and_then(|i| notes.get(i)).copied();
            if o.x < keys_right {
                let tip = ((pos.x - keys_x) / PR_KEYS_W).clamp(0.0, 1.0);
                view.keys.hold(c.track, to_key(pos.y) as u8, (50.0 + 65.0 * tip) as u8);
            } else if view.pr_tool != TOOL_DELETE
                && view.pr_box.is_none()
                && let Some(n) = dragged.map(|d| d.2).or_else(on_note)
            {
                view.keys.hold(c.track, n.key, n.vel.max(1));
            }
        }
        // Interaction.
        if let Some((_, edge)) = hovered {
            ui.ctx().set_cursor_icon(match view.pr_tool {
                TOOL_DELETE => egui::CursorIcon::NotAllowed,
                _ if edge => egui::CursorIcon::ResizeHorizontal,
                _ => egui::CursorIcon::Grab,
            });
        }
        let primary_down = ui.ctx().input(|i| i.pointer.primary_down());
        let g = RollGeom { rect, clip, kh, tick_px, keys_right, ruler_bottom };
        let ctrl = ui.ctx().input(|i| i.modifiers.command);
        if (ctrl || view.pr_box.is_some()) && !in_ruler {
            select_tool(ui, &resp, &painter, &g, &note_rects, hovered, view);
        } else {
            match view.pr_tool {
                TOOL_PAINT => {
                    // Every cell the pointer passes over gets a note, at the note length.
                    if (resp.clicked() || (resp.dragged() && primary_down))
                        && let Some(pos) = pointer.filter(|p| in_grid(*p))
                    {
                        let step = i64::from(len.max(1));
                        let start = u32::try_from((to_tick(pos.x).max(0) / step) * step).unwrap_or(0);
                        let key = view.lands_on(to_key(pos.y) as u8);
                        let taken = notes.iter().any(|n| n.key == key && n.start <= start && start < n.start + n.len);
                        if !taken {
                            view.keys.strike(c.track, key, 100);
                            actions.push(Action::Stroke(
                                "Paint Notes",
                                Box::new(move |b| {
                                    b.add_note(pid, cid, PNote { start, len, key, vel: 100, slide: false });
                                }),
                            ));
                        }
                    }
                }
                TOOL_DELETE => {
                    if (resp.clicked() || (resp.dragged() && primary_down))
                        && let Some((i, _)) = hovered
                    {
                        actions.push(Action::Stroke("Delete Notes", Box::new(move |b| b.remove_note(pid, cid, i))));
                    }
                }
                _ => draw_tool(ui, &resp, &g, &notes, &note_rects, hovered, in_ruler, c, (pid, cid), len, view, actions),
            }
        }
        if resp.secondary_clicked()
            && let Some((i, _)) = hovered
        {
            if ui.ctx().input(|i| i.modifiers.shift) && matches!(c.sound, Sound::Bass808) {
                let n = notes[i];
                actions.push(Action::Edit("Toggle Slide", Box::new(move |b| b.set_note(pid, cid, i, PNote { slide: !n.slide, ..n }))));
            } else {
                actions.push(Action::Edit("Delete Note", Box::new(move |b| b.remove_note(pid, cid, i))));
            }
        }
        let _ = b;
    });
    view.pr_hover_key = hover_key;
    velocity_lane(ui, &notes, (pid, cid), content_left, tick_px, actions);
}

/// The piano roll grid's geometry, for turning pointer positions into ticks and keys.
struct RollGeom {
    rect: Rect,
    clip: Rect,
    kh: f32,
    tick_px: f32,
    keys_right: f32,
    ruler_bottom: f32,
}

impl RollGeom {
    fn to_tick(&self, x: f32) -> i64 {
        ((x - self.rect.left() - PR_KEYS_W) / self.tick_px) as i64
    }

    fn to_key(&self, y: f32) -> i32 {
        (i32::from(PR_TOP_KEY) - ((y - self.rect.top() - PR_RULER_H) / self.kh).floor() as i32).clamp(i32::from(PR_BOTTOM_KEY), i32::from(PR_TOP_KEY))
    }

    fn in_grid(&self, pos: Pos2) -> bool {
        self.rect.contains(pos) && self.clip.contains(pos) && pos.x > self.keys_right && pos.y > self.ruler_bottom
    }
}

/// With Ctrl held, any tool selects: Ctrl+click picks notes out one by one, and Ctrl+drag draws
/// a box that adds every note it touches to the selection.
fn select_tool(
    ui: &Ui,
    resp: &egui::Response,
    painter: &egui::Painter,
    g: &RollGeom,
    note_rects: &[Rect],
    hovered: Option<(usize, bool)>,
    view: &mut View,
) {
    let (origin, pointer, down) = ui.ctx().input(|i| (i.pointer.press_origin(), i.pointer.interact_pos(), i.pointer.primary_down()));
    if resp.drag_started_by(egui::PointerButton::Primary)
        && let Some(o) = origin.filter(|o| g.in_grid(*o))
    {
        view.pr_box = Some(o);
    }
    if let (Some(o), Some(p)) = (view.pr_box, pointer) {
        let r = Rect::from_two_pos(o, p);
        if down {
            painter.rect_filled(r, CornerRadius::same(2), pal().accent.gamma_multiply(0.12));
            painter.rect_stroke(r, CornerRadius::same(2), Stroke::new(1.5, pal().accent), StrokeKind::Inside);
        } else {
            for (i, nr) in note_rects.iter().enumerate() {
                if nr.intersects(r) && !view.pr_sel.contains(&i) {
                    view.pr_sel.push(i);
                }
            }
            view.pr_box = None;
        }
    } else if !down {
        view.pr_box = None;
    }
    if resp.clicked()
        && let Some((i, _)) = hovered
    {
        if let Some(at) = view.pr_sel.iter().position(|&j| j == i) {
            view.pr_sel.remove(at);
        } else {
            view.pr_sel.push(i);
        }
    }
}

/// The Draw tool: click to place notes (or a chord), drag a note to move it (with the rest of
/// the selection) or its right edge to lengthen it, Ctrl+click to pick notes out.
#[allow(clippy::too_many_arguments)]
fn draw_tool(
    ui: &Ui,
    resp: &egui::Response,
    g: &RollGeom,
    notes: &[PNote],
    note_rects: &[Rect],
    hovered: Option<(usize, bool)>,
    in_ruler: bool,
    c: &Channel,
    (pid, cid): (u64, u64),
    len: u32,
    view: &mut View,
    actions: &mut Vec<Action>,
) {
    let pointer = ui.ctx().input(|i| i.pointer.interact_pos());
    let sel = view.pr_sel.clone();
    // A drag is aimed where the button went down, not where the pointer is by the
    // time the drag is recognised.
    let origin = ui.ctx().input(|i| i.pointer.press_origin());
    if resp.drag_started_by(egui::PointerButton::Primary)
        && !in_ruler
        && let Some(pos) = origin
        && let Some(i) = note_rects.iter().position(|r| r.contains(pos))
        && let Some(n) = notes.get(i)
    {
        let edge = pos.x > note_rects[i].right() - 6.0;
        view.note_drag = Some((i, edge, g.to_tick(pos.x) - i64::from(n.start), g.to_key(pos.y) - i32::from(n.key)));
    }
    if resp.drag_stopped()
        && let (Some((i, resize, grab_t, grab_k)), Some(pos)) = (view.note_drag.take(), pointer)
        && let Some(n) = notes.get(i).copied()
    {
        let new = dragged_note(n, resize, g.to_tick(pos.x), g.to_key(pos.y), grab_t, grab_k);
        if new != n && sel.contains(&i) {
            let d = note_delta(n, new);
            let moved: Vec<(usize, PNote)> = sel.iter().filter_map(|&j| notes.get(j).map(|m| (j, shift_note(*m, d)))).collect();
            actions.push(Action::Edit(
                if resize { "Notes Length" } else { "Move Notes" },
                Box::new(move |b| {
                    for (j, m) in moved {
                        b.set_note(pid, cid, j, m);
                    }
                }),
            ));
        } else if new != n {
            view.note_len = new.len;
            actions.push(Action::Edit(if resize { "Note Length" } else { "Move Note" }, Box::new(move |b| b.set_note(pid, cid, i, new))));
        }
    }
    let ctrl = ui.ctx().input(|i| i.modifiers.command);
    if resp.clicked()
        && let Some((i, _)) = hovered
    {
        // Ctrl+click picks notes out one by one.
        if ctrl {
            if let Some(at) = view.pr_sel.iter().position(|&j| j == i) {
                view.pr_sel.remove(at);
            } else {
                view.pr_sel.push(i);
            }
        }
    } else if resp.clicked() && !view.pr_sel.is_empty() && pointer.is_some_and(|p| g.in_grid(p)) {
        // With notes selected, a click on empty grid lets go of them first.
        view.pr_sel.clear();
    } else if resp.clicked()
        && hovered.is_none()
        && let Some(pos) = pointer.filter(|p| g.in_grid(*p))
    {
        let start = u32::try_from((g.to_tick(pos.x) / beat::STEP_TICKS) * beat::STEP_TICKS.max(0)).unwrap_or(0);
        let slide = view.slide && matches!(c.sound, Sound::Bass808);
        let key = view.lands_on(g.to_key(pos.y) as u8);
        let keys = chord_keys(key, if slide { 0 } else { view.chord });
        for &k in &keys {
            view.keys.strike(c.track, k, 100);
        }
        actions.push(Action::Edit(
            "Draw Note",
            Box::new(move |b| {
                for key in keys {
                    b.add_note(pid, cid, PNote { start, len, key, vel: 100, slide });
                }
            }),
        ));
    }
}

/// Where the velocity lane was drawn last frame (for tests and tools).
pub(crate) fn velocity_rect_id() -> egui::Id {
    egui::Id::unique("lyfe-beat-velocity-rect")
}

/// Under the grid: a stem per note showing how hard it's played. Click or drag up and down to
/// set it; a chord's notes move together.
fn velocity_lane(ui: &mut Ui, notes: &[PNote], (pid, cid): (u64, u64), content_left: f32, tick_px: f32, actions: &mut Vec<Action>) {
    ui.add_space(4.0);
    let (lane, resp) = ui.allocate_exact_size(vec2(ui.available_width(), PR_VEL_H.min(ui.available_height()).max(48.0)), Sense::click_and_drag());
    ui.ctx().data_mut(|d| d.insert_temp(velocity_rect_id(), lane));
    let painter = ui.painter_at(lane);
    painter.rect_filled(lane, CornerRadius::same(6), pal().roll_black);
    let label = Rect::from_min_size(lane.min, vec2(PR_KEYS_W, lane.height()));
    painter.rect_filled(label, CornerRadius { nw: 6, sw: 6, ..Default::default() }, pal().panel);
    painter.text(label.center(), Align2::CENTER_CENTER, "Velocity", FontId::proportional(11.0), pal().dim);
    let body = Rect::from_min_max(pos2(label.right() + 1.0, lane.top() + 8.0), pos2(lane.right(), lane.bottom() - 6.0));
    for f in [0.25f32, 0.5, 0.75, 1.0] {
        let y = body.bottom() - f * body.height();
        painter.line_segment([pos2(body.left(), y), pos2(body.right(), y)], Stroke::new(1.0, pal().roll_line));
    }
    let x_of = |t: u32| content_left + PR_KEYS_W + t as f32 * tick_px;
    let y_of = |v: u8| body.bottom() - f32::from(v) / 127.0 * body.height();
    let stems = painter.with_clip_rect(body.expand2(vec2(0.0, 6.0)));
    for n in notes {
        let x = x_of(n.start) + 2.0;
        let y = y_of(n.vel);
        let end = (x_of(n.start + n.len) - 3.0).max(x);
        stems.line_segment([pos2(x, y), pos2(end, y)], Stroke::new(1.5, pal().accent.gamma_multiply(0.55)));
        stems.line_segment([pos2(x, body.bottom()), pos2(x, y)], Stroke::new(2.0, pal().accent));
        stems.circle_filled(pos2(x, y), 4.0, pal().accent);
    }
    if (resp.clicked() || resp.dragged())
        && let Some(pos) = resp.interact_pointer_pos()
        && pos.x > body.left()
    {
        let tick = ((pos.x - content_left - PR_KEYS_W) / tick_px).max(0.0) as u32;
        let vel = (((body.bottom() - pos.y) / body.height()) * 127.0).round().clamp(1.0, 127.0) as u8;
        // The notes sounding under the pointer that started last (a chord moves together).
        let latest = notes.iter().filter(|n| n.start <= tick && tick < n.start + n.len).map(|n| n.start).max();
        let changes: Vec<(usize, PNote)> =
            notes.iter().enumerate().filter(|(_, n)| Some(n.start) == latest && n.vel != vel).map(|(i, n)| (i, PNote { vel, ..*n })).collect();
        if !changes.is_empty() {
            actions.push(Action::Stroke(
                "Note Velocity",
                Box::new(move |b| {
                    for (i, n) in changes {
                        b.set_note(pid, cid, i, n);
                    }
                }),
            ));
        }
    }
    resp.on_hover_text("Velocity: how hard each note is played. Click or drag a note's stem up or down to change it");
}

#[cfg(test)]
#[path = "beat_window_tests.rs"]
mod tests;
