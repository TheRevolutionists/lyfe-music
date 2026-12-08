//! The Beat window: Lyfe Music's pattern-first workspace.
//!
//! Top: mode (Pattern / Song), transport, tempo, swing and the pattern picker. Left: the channel
//! rack with its step sequencer. Middle: the pattern list and the playlist of pattern clips.
//! Bottom: a mixer strip per channel. All data is [`soundcraft_engine::beat`]; this file only
//! draws it and turns clicks into edits (each one undoable).

#[path = "beat_samples.rs"]
mod samples;

use crate::{MainWindow, SoundApp};
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use serde_json::json;
use soundcraft_engine::TransportRequest;
use soundcraft_engine::beat::{self, Beat, Channel, PNote, Pattern, Sound, Step};
use soundcraft_model::{Session, TrackId};
use std::cell::RefCell;
use std::sync::Arc;

// Lyfe palette: calm dark surfaces, the Lyfe Sync purple as accent.
const BG: Color32 = Color32::from_rgb(16, 16, 22);
const PANEL: Color32 = Color32::from_rgb(22, 22, 30);
const CARD: Color32 = Color32::from_rgb(30, 30, 40);
const CARD_HI: Color32 = Color32::from_rgb(40, 40, 54);
const LINE: Color32 = Color32::from_rgb(48, 48, 62);
const TEXT: Color32 = Color32::from_rgb(236, 234, 246);
const DIM: Color32 = Color32::from_rgb(150, 148, 168);
const ACCENT: Color32 = Color32::from_rgb(108, 79, 224);
const PLAY: Color32 = Color32::from_rgb(76, 208, 128);
const REC: Color32 = Color32::from_rgb(232, 72, 88);
const STEP_OFF_A: Color32 = Color32::from_rgb(44, 44, 58);
const STEP_OFF_B: Color32 = Color32::from_rgb(58, 50, 78);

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
    browser: samples::Browser,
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
    Window(MainWindow),
    Tempo(f64),
    Mixer(TrackId, MixerChange),
    LoadSample(u64),
    /// Start over from a genre template.
    Template(&'static str),
    /// New Sampler channels from dropped audio files (absolute paths).
    SampleChannels(Vec<String>),
    /// Render the song to an audio file (opens the Bounce dialog over the whole song).
    Export,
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

pub fn show(app: &mut SoundApp, ui: &mut Ui) {
    // A new, empty project starts with a playable beat.
    if !beat::has_beat(app.engine.session()) && beat::is_blank(app.engine.session()) {
        beat::edit(app.engine.session_mut(), |_| {});
        app.engine.mark_clean();
    }
    let ctx = ui.ctx().clone();
    let mut view: View = ctx.data_mut(|d| d.get_temp::<View>(view_id())).unwrap_or_default();
    if view.bar_px <= 0.0 {
        view.bar_px = 96.0;
    }
    let beat = cached_beat(app, &ctx);
    let mut actions = Vec::new();

    egui::Panel::top("beat_top").exact_size(52.0).frame(egui::Frame::NONE.fill(PANEL).inner_margin(egui::Margin::symmetric(10, 6))).show(ui, |ui| {
        top_bar(app, ui, beat.as_ref(), &mut actions);
    });
    match beat {
        None => {
            egui::CentralPanel::default().frame(egui::Frame::NONE.fill(BG)).show(ui, |ui| {
                no_beat(ui, &mut actions);
            });
        }
        Some(b) => {
            egui::Panel::bottom("beat_mixer").exact_size(176.0).frame(egui::Frame::NONE.fill(PANEL).inner_margin(egui::Margin::same(8))).show(
                ui,
                |ui| {
                    mixer_strip(app, ui, &b, &mut actions);
                },
            );
            let rack = egui::Panel::left("beat_rack")
                .resizable(true)
                .default_size(rack_width(&b))
                .size_range(320.0..=1400.0)
                .frame(egui::Frame::NONE.fill(BG).inner_margin(egui::Margin::same(10)))
                .show(ui, |ui| {
                    channel_rack(app, ui, &b, &mut view, &mut actions);
                });
            claim_sample_drops(app, &ctx, rack.response.rect, &mut actions);
            egui::Panel::left("beat_patterns").exact_size(170.0).frame(egui::Frame::NONE.fill(PANEL).inner_margin(egui::Margin::same(8))).show(
                ui,
                |ui| {
                    pattern_list(ui, &b, &mut view, &mut actions);
                },
            );
            egui::CentralPanel::default().frame(egui::Frame::NONE.fill(BG)).show(ui, |ui| {
                playlist(app, ui, &b, &mut view, &mut actions);
            });
            view.browser.show(app, &ctx, &mut actions);
            piano_roll(&ctx, &b, &mut view, &mut actions);
        }
    }
    // A gesture ends when no button is held.
    if ctx.input(|i| !i.pointer.any_down()) {
        view.paint = None;
        if STROKE.with(|s| s.borrow().is_some()) {
            actions.push(Action::EndStroke);
        }
    }
    ctx.data_mut(|d| d.insert_temp(view_id(), view));
    apply(app, actions);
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
            Action::Window(w) => app.ui.window = w,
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
                        MixerChange::Pan(p) => tr.mixer.pan.iter_mut().for_each(|x| *x = p),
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
            Action::SampleChannels(paths) => {
                for path in paths {
                    let name = std::path::Path::new(&path).file_stem().and_then(|x| x.to_str()).unwrap_or("Sample").to_string();
                    let before = app.engine.session_arc();
                    let mut new_id = 0;
                    beat::edit(app.engine.session_mut(), |b| {
                        new_id = b.new_id();
                        b.channels.push(Channel { id: new_id, name: name.clone(), sound: Sound::Sample, track: None });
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

fn pill(ui: &mut Ui, text: &str, on: bool, color: Color32) -> egui::Response {
    let font = FontId::proportional(13.0);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font.clone(), TEXT);
    let size = vec2(galley.size().x + 22.0, 30.0);
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    let hover = resp.hovered();
    let fill = if on {
        color
    } else if hover {
        CARD_HI
    } else {
        CARD
    };
    ui.painter().rect_filled(r, CornerRadius::same(8), fill);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, text, font, if on { Color32::WHITE } else { TEXT });
    resp
}

fn icon_button(ui: &mut Ui, glyph: &str, on: bool, color: Color32, tip: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(36.0, 30.0), Sense::click());
    let fill = if on {
        color
    } else if resp.hovered() {
        CARD_HI
    } else {
        CARD
    };
    ui.painter().rect_filled(r, CornerRadius::same(8), fill);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(15.0), if on { Color32::WHITE } else { TEXT });
    resp.on_hover_text(tip)
}

fn top_bar(app: &SoundApp, ui: &mut Ui, b: Option<&Beat>, actions: &mut Vec<Action>) {
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(egui::RichText::new("Lyfe Music").color(TEXT).font(FontId::proportional(17.0)).strong());
        ui.add_space(10.0);
        if let Some(b) = b {
            let song = b.song_mode;
            if pill(ui, "Pattern", !song, ACCENT).on_hover_text("Loop the pattern you're editing").clicked() && song {
                actions.push(Action::Edit("Pattern Mode", Box::new(|b| b.song_mode = false)));
            }
            if pill(ui, "Song", song, ACCENT).on_hover_text("Play the playlist from the start").clicked() && !song {
                actions.push(Action::Edit("Song Mode", Box::new(|b| b.song_mode = true)));
            }
            ui.add_space(8.0);
        }
        let playing = app.is_playing();
        if icon_button(ui, if playing { "\u{23F8}" } else { "\u{25B6}" }, playing, PLAY, "Play / Pause (Space)").clicked() {
            actions.push(Action::Transport(TransportRequest::TogglePlay));
        }
        if icon_button(ui, "\u{25A0}", false, CARD, "Stop").clicked() {
            actions.push(Action::Transport(TransportRequest::Stop));
        }
        if icon_button(ui, "\u{25CF}", app.engine.transport.recording, REC, "Record").clicked() {
            actions.push(Action::Transport(TransportRequest::Record));
        }
        ui.add_space(8.0);
        // Position: bar.beat.
        let s = app.engine.session();
        let bb = s.tempo.bar_beat_at(app.position(), s.sample_rate);
        counter(ui, &format!("{:>3}.{}", bb.bar, bb.beat), "Bar");
        // Tempo.
        let mut bpm = s.tempo.tempo_at_tick(0);
        ui.add_space(4.0);
        let r = ui.add(egui::DragValue::new(&mut bpm).range(20.0..=400.0).speed(0.25).fixed_decimals(1).suffix(" BPM"));
        if r.changed() {
            actions.push(Action::Tempo(bpm));
        }
        if let Some(b) = b {
            ui.add_space(8.0);
            let label = ui.label(egui::RichText::new("Swing").color(DIM));
            let mut swing = b.swing * 100.0;
            let r = ui.add(egui::Slider::new(&mut swing, 0.0..=100.0).show_value(false).trailing_fill(true)).labelled_by(label.id);
            if r.changed() {
                let v = swing / 100.0;
                actions.push(Action::Stroke("Swing", Box::new(move |b| b.swing = v)));
            }
            ui.add_space(8.0);
            pattern_picker(ui, b, actions);
            ui.add_space(8.0);
            ui.menu_button(egui::RichText::new("New beat").color(TEXT), |ui| {
                ui.label(egui::RichText::new("Start from a style (you can undo this)").color(DIM).small());
                for &(name, bpm, about) in beat::TEMPLATES {
                    if ui.button(format!("{name}  ·  {bpm:.0} BPM")).on_hover_text(about).clicked() {
                        actions.push(Action::Template(name));
                        ui.close();
                    }
                }
            });
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if b.is_some() && pill(ui, "Export", true, ACCENT).on_hover_text("Save the whole song as an audio file (WAV, MP3, …)").clicked() {
                actions.push(Action::Export);
            }
            if pill(ui, "Mixer", false, ACCENT).on_hover_text("Full mixer: inserts, sends, routing (F9)").clicked() {
                actions.push(Action::Window(MainWindow::Mix));
            }
            if pill(ui, "Studio", false, ACCENT).on_hover_text("Tracks, recording and audio editing (F7)").clicked() {
                actions.push(Action::Window(MainWindow::Edit));
            }
        });
    });
}

fn counter(ui: &mut Ui, text: &str, label: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(86.0, 34.0), Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::same(8), Color32::from_rgb(10, 10, 14));
    ui.painter().text(pos2(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, label, FontId::proportional(10.0), DIM);
    ui.painter().text(pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, text, FontId::monospace(16.0), PLAY);
}

fn pattern_picker(ui: &mut Ui, b: &Beat, actions: &mut Vec<Action>) {
    let current = b.pattern(b.current);
    let name = current.map_or_else(|| "Pattern".to_string(), |p| p.name.clone());
    let label = ui.label(egui::RichText::new("Pattern").color(DIM));
    egui::ComboBox::from_id_salt("beat_pattern_pick")
        .selected_text(name)
        .width(140.0)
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
    if icon_button(ui, "+", false, CARD, "New pattern").clicked() {
        actions.push(Action::Edit(
            "New Pattern",
            Box::new(|b| {
                let id = b.add_pattern(None);
                b.current = id;
            }),
        ));
    }
    if pill(ui, "Clone", false, ACCENT).on_hover_text("Copy this pattern into a new one").clicked() {
        let from = b.current;
        actions.push(Action::Edit(
            "Clone Pattern",
            Box::new(move |b| {
                let id = b.add_pattern(Some(from));
                b.current = id;
            }),
        ));
    }
}

fn no_beat(ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() * 0.3);
        ui.label(egui::RichText::new("This project has no beat yet").color(TEXT).font(FontId::proportional(20.0)));
        ui.label(egui::RichText::new("Start one: a drum kit and a bass in a channel rack, with a pattern ready to play.").color(DIM));
        ui.add_space(12.0);
        if pill(ui, "Start a beat", true, ACCENT).clicked() {
            actions.push(Action::Edit("Start Beat", Box::new(|_| {})));
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Channel rack

fn rack_width(b: &Beat) -> f32 {
    let steps = b.pattern(b.current).map_or(16, |p| p.steps.min(32));
    let groups = f32::from(steps.div_ceil(4));
    20.0 + 14.0 + 2.0 * 30.0 + 26.0 + NAME_W + f32::from(steps) * (STEP_W + STEP_GAP) + groups * GROUP_GAP + 24.0
}

fn channel_rack(app: &mut SoundApp, ui: &mut Ui, b: &Beat, view: &mut View, actions: &mut Vec<Action>) {
    let Some(p) = b.pattern(b.current).cloned() else { return };
    // Header: pattern name, length, helpers.
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Channel rack").color(TEXT).font(FontId::proportional(15.0)).strong());
        ui.add_space(8.0);
        let (sw, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
        ui.painter().rect_filled(sw, CornerRadius::same(3), crate::theme::rgb(p.color));
        ui.label(egui::RichText::new(&p.name).color(TEXT));
        ui.add_space(8.0);
        let pid = p.id;
        let label = ui.label(egui::RichText::new("Length").color(DIM));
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
    });
    ui.add_space(8.0);
    let playing_step = current_step(app, b, &p);
    egui::ScrollArea::both().id_salt("rack_scroll").auto_shrink([false, false]).scroll_source(NO_DRAG_SCROLL).show(ui, |ui| {
        for c in &b.channels {
            channel_row(app, ui, b, &p, c, playing_step, view, actions);
            ui.add_space(ROW_GAP);
        }
        ui.add_space(6.0);
        add_channel_button(ui, actions);
        if ui.button("Sample browser…").clicked() {
            view.browser.open = true;
        }
    });
}

/// The step the playhead is on, while the current pattern is playing.
fn current_step(app: &SoundApp, b: &Beat, p: &Pattern) -> Option<usize> {
    if !app.is_playing() {
        return None;
    }
    let s = app.engine.session();
    let bb = s.tempo.bar_beat_at(app.position(), s.sample_rate);
    let step_in_song = (bb.bar - 1) * 16 + (bb.beat - 1) * 4 + bb.tick / beat::STEP_TICKS;
    if b.song_mode {
        // The step within whichever clip of this pattern is under the playhead.
        let bar = u32::try_from(bb.bar - 1).ok()?;
        let pl = b.placements.iter().find(|pl| pl.pattern == p.id && pl.bar <= bar && bar < pl.bar + p.bars())?;
        let from = i64::from(pl.bar) * 16;
        usize::try_from(step_in_song - from).ok().filter(|&i| i < usize::from(p.steps))
    } else {
        usize::try_from(step_in_song.rem_euclid(i64::from(p.steps).max(1))).ok()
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
    let track = c.track.map(TrackId);
    let mixer = track.and_then(|t| app.engine.session().track(t)).map(|t| t.mixer.clone());
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        // Mute LED: click mutes, right-click solos.
        let muted = mixer.as_ref().is_some_and(|m| m.mute);
        let solo = mixer.as_ref().is_some_and(|m| m.solo);
        let (r, resp) = ui.allocate_exact_size(vec2(14.0, STEP_H), Sense::click());
        let led = if solo {
            Color32::from_rgb(240, 200, 60)
        } else if muted {
            LINE
        } else {
            PLAY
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
            let pan = m.pan.first().copied().unwrap_or(0.0);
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
    });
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
    painter.circle_filled(c, rad, CARD_HI);
    let n = 24;
    let pts: Vec<Pos2> = (0..=n).map(|i| a0 + sweep * t * i as f32 / n as f32).map(|a| c + vec2(a.cos(), a.sin()) * (rad - 1.5)).collect();
    painter.add(egui::Shape::line(pts, Stroke::new(2.5, ACCENT)));
    let a = a0 + sweep * t;
    painter.line_segment([c, c + vec2(a.cos(), a.sin()) * (rad - 3.0)], Stroke::new(1.5, TEXT));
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
        r.request_focus();
        if r.lost_focus() {
            let name = text.trim().to_string();
            view.rename_channel = None;
            if !name.is_empty() {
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
    ui.painter().rect_filled(r, CornerRadius::same(6), if selected { CARD_HI } else { CARD });
    ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(4.0, r.height())), CornerRadius { nw: 6, sw: 6, ne: 0, se: 0 }, color);
    let tag = match c.sound {
        Sound::Drum { .. } => "",
        Sound::Sample => "SMP",
        Sound::Bass808 => "808",
        Sound::Synth { .. } => "SYN",
    };
    ui.painter().text(pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, &c.name, FontId::proportional(13.0), TEXT);
    if !tag.is_empty() {
        ui.painter().text(pos2(r.right() - 6.0, r.center().y), Align2::RIGHT_CENTER, tag, FontId::proportional(9.0), DIM);
    }
    if let (Sound::Sample, Some(t)) = (&c.sound, c.track) {
        crate::panels::sampler_window::drop_target(app, ui.ctx(), r, TrackId(t));
    }
    let resp = resp.on_hover_text("Click to select · Double-click to rename · Right-click for more");
    if resp.clicked() {
        view.selected = Some(id);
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
    }
}

fn steps(ui: &mut Ui, b: &Beat, p: &Pattern, c: &Channel, playing: Option<usize>, view: &mut View, actions: &mut Vec<Action>) {
    let n = usize::from(p.steps);
    let pid = p.id;
    let cid = c.id;
    let pitched = c.sound.pitched();
    let pattern_color = crate::theme::rgb(p.color);
    let _ = b;
    for i in 0..n {
        if i > 0 && i % 4 == 0 {
            ui.add_space(GROUP_GAP - ui.spacing().item_spacing.x + STEP_GAP);
        }
        let step = p.step(cid, i);
        let (r, resp) = ui.allocate_exact_size(vec2(STEP_W, STEP_H), Sense::click_and_drag());
        let group = (i / 4) % 2 == 0;
        let fill = if step.on {
            let k = 0.45 + 0.55 * f32::from(step.vel) / 127.0;
            Color32::from_rgb(
                (f32::from(pattern_color.r()) * k) as u8,
                (f32::from(pattern_color.g()) * k) as u8,
                (f32::from(pattern_color.b()) * k) as u8,
            )
        } else if group {
            STEP_OFF_A
        } else {
            STEP_OFF_B
        };
        let painter = ui.painter();
        painter.rect_filled(r, CornerRadius::same(5), fill);
        if playing == Some(i) {
            painter.rect_stroke(r, CornerRadius::same(5), Stroke::new(2.0, Color32::WHITE), StrokeKind::Inside);
        } else if resp.hovered() {
            painter.rect_stroke(r, CornerRadius::same(5), Stroke::new(1.0, TEXT.gamma_multiply(0.5)), StrokeKind::Inside);
        }
        if step.on && pitched && step.pitch != 0 {
            painter.text(r.center(), Align2::CENTER_CENTER, format!("{:+}", step.pitch), FontId::proportional(9.5), Color32::WHITE);
        }
        if step.on && step.slide && matches!(c.sound, Sound::Bass808) {
            painter.line_segment([r.left_bottom(), r.right_top()], Stroke::new(1.0, TEXT));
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
                if matches!(c.sound, Sound::Bass808) && ui.checkbox(&mut slide, "Slide into this step").changed() {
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
    ui.menu_button(egui::RichText::new("+  Add channel").color(TEXT), |ui| {
        ui.label(egui::RichText::new("Drums").color(DIM));
        for &(name, note) in DRUM_VOICES {
            if ui.button(name).clicked() {
                actions.push(Action::Edit("Add Channel", Box::new(move |b| add_channel(b, name, Sound::Drum { note }))));
                ui.close();
            }
        }
        ui.separator();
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
    let id = b.new_id();
    let taken = b.channels.iter().filter(|c| c.name.starts_with(name)).count();
    let name = if taken == 0 { name.to_string() } else { format!("{name} {}", taken + 1) };
    b.channels.push(Channel { id, name, sound, track: None });
}

// ---------------------------------------------------------------------------------------------
// Pattern list

fn pattern_list(ui: &mut Ui, b: &Beat, view: &mut View, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Patterns").color(TEXT).font(FontId::proportional(14.0)).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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
    ui.label(egui::RichText::new("Click to edit · then click the playlist to place it").color(DIM).small());
    ui.add_space(6.0);
    egui::ScrollArea::vertical().id_salt("pattern_list").auto_shrink([false, false]).show(ui, |ui| {
        for p in &b.patterns {
            let id = p.id;
            if let Some((rid, text)) = &mut view.rename_pattern
                && *rid == id
            {
                let r = ui.add(egui::TextEdit::singleline(text).desired_width(f32::INFINITY));
                r.request_focus();
                if r.lost_focus() {
                    let name = text.trim().to_string();
                    view.rename_pattern = None;
                    if !name.is_empty() {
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
                    CARD_HI
                } else if resp.hovered() {
                    CARD
                } else {
                    PANEL
                },
            );
            ui.painter().rect_filled(
                Rect::from_min_size(r.min + vec2(6.0, 9.0), vec2(12.0, 12.0)),
                CornerRadius::same(3),
                crate::theme::rgb(p.color),
            );
            ui.painter().text(pos2(r.left() + 26.0, r.center().y), Align2::LEFT_CENTER, &p.name, FontId::proportional(13.0), TEXT);
            ui.painter().text(pos2(r.right() - 6.0, r.center().y), Align2::RIGHT_CENTER, format!("{}b", p.bars()), FontId::proportional(10.0), DIM);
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
    });
}

// ---------------------------------------------------------------------------------------------
// Playlist

fn playlist(app: &SoundApp, ui: &mut Ui, b: &Beat, view: &mut View, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        ui.label(egui::RichText::new("Playlist").color(TEXT).font(FontId::proportional(15.0)).strong());
        ui.label(egui::RichText::new("Click: place the current pattern · Drag: move · Right-click: remove · Ctrl+wheel: zoom").color(DIM).small());
    });
    let lanes = b.lanes(12) + 2;
    let bars = (b.song_bars() + 16).max(32);
    // Ctrl+wheel zooms.
    let zoom = ui.ctx().input(|i| if i.modifiers.command { i.smooth_scroll_delta.y } else { 0.0 });
    if zoom != 0.0 && ui.ui_contains_pointer() {
        view.bar_px = (view.bar_px * (1.0 + zoom / 400.0)).clamp(24.0, 400.0);
    }
    let width = LANE_HEAD_W + bars as f32 * view.bar_px;
    let height = RULER_H + f32::from(lanes) * LANE_H;
    egui::ScrollArea::both().id_salt("playlist_scroll").auto_shrink([false, false]).scroll_source(NO_DRAG_SCROLL).show(ui, |ui| {
        let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click_and_drag());
        ui.ctx().data_mut(|d| d.insert_temp(playlist_rect_id(), rect));
        let painter = ui.painter_at(rect);
        let x_of = |bar: f32| rect.left() + LANE_HEAD_W + bar * view.bar_px;
        let lane_top = |lane: f32| rect.top() + RULER_H + lane * LANE_H;
        // Lanes.
        for l in 0..lanes {
            let r = Rect::from_min_size(pos2(rect.left(), lane_top(f32::from(l))), vec2(width, LANE_H));
            painter.rect_filled(r, 0.0, if l % 2 == 0 { BG } else { Color32::from_rgb(20, 20, 27) });
            let head = Rect::from_min_size(r.min, vec2(LANE_HEAD_W, LANE_H));
            painter.rect_filled(head.shrink(2.0), CornerRadius::same(6), CARD);
            painter.text(pos2(head.left() + 10.0, head.center().y), Align2::LEFT_CENTER, format!("Track {}", l + 1), FontId::proportional(12.0), DIM);
        }
        // Bar grid and ruler.
        painter.rect_filled(Rect::from_min_size(rect.min, vec2(width, RULER_H)), 0.0, PANEL);
        for bar in 0..=bars {
            let x = x_of(bar as f32);
            let strong = bar % 4 == 0;
            painter.line_segment(
                [pos2(x, rect.top() + RULER_H), pos2(x, rect.bottom())],
                Stroke::new(1.0, if strong { LINE } else { LINE.gamma_multiply(0.5) }),
            );
            if bar < bars {
                painter.text(
                    pos2(x + 4.0, rect.top() + RULER_H / 2.0),
                    Align2::LEFT_CENTER,
                    format!("{}", bar + 1),
                    FontId::proportional(11.0),
                    if strong { TEXT } else { DIM },
                );
            }
        }
        // Song length.
        if b.song_bars() > 0 {
            let x = x_of(b.song_bars() as f32);
            painter.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(1.5, ACCENT.gamma_multiply(0.6)));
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
            if pointer.is_some_and(|pos| r.contains(pos)) {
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
                painter.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(2.0, PLAY));
                painter.add(egui::Shape::convex_polygon(
                    vec![pos2(x - 6.0, rect.top()), pos2(x + 6.0, rect.top()), pos2(x, rect.top() + 9.0)],
                    PLAY,
                    Stroke::NONE,
                ));
            }
        }
        // Interaction.
        let to_cell = |pos: Pos2| {
            let bar = ((pos.x - rect.left() - LANE_HEAD_W) / view.bar_px).floor();
            let lane = ((pos.y - rect.top() - RULER_H) / LANE_H).floor();
            (bar, lane)
        };
        if resp.drag_started()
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
            // A click in the ruler moves the playhead there.
            if pos.y < rect.top() + RULER_H && pos.x > rect.left() + LANE_HEAD_W {
                let bar = ((pos.x - rect.left() - LANE_HEAD_W) / view.bar_px).floor().max(0.0) as u32;
                let at = beat::bar_range(app.engine.session(), bar, 1).start;
                actions.push(Action::Edit("Song Mode", Box::new(|b| b.song_mode = true)));
                actions.push(Action::Transport(TransportRequest::Locate(at)));
            } else if let Some((_, _, pattern)) = hovered_clip {
                // Clicking a clip opens its pattern in the rack.
                actions.push(Action::Edit("Select Pattern", Box::new(move |b| b.current = pattern)));
            } else if pos.x > rect.left() + LANE_HEAD_W {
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
        if resp.secondary_clicked()
            && let Some((id, _, _)) = hovered_clip
        {
            actions.push(Action::Edit("Remove Clip", Box::new(move |b| b.remove_placement(id))));
        }
    });
}

/// A pattern clip: its colour, name and a dot per step on.
fn clip_shape(painter: &egui::Painter, r: Rect, p: &Pattern, b: &Beat, current: bool) {
    let base = crate::theme::rgb(p.color);
    painter.rect_filled(r, CornerRadius::same(6), base.gamma_multiply(0.55));
    painter.rect_filled(Rect::from_min_size(r.min, vec2(r.width(), 16.0)), CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 }, base);
    painter.text(pos2(r.left() + 6.0, r.top() + 8.0), Align2::LEFT_CENTER, &p.name, FontId::proportional(11.0), Color32::WHITE);
    if current {
        painter.rect_stroke(r, CornerRadius::same(6), Stroke::new(1.5, Color32::WHITE), StrokeKind::Inside);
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

fn mixer_strip(app: &SoundApp, ui: &mut Ui, b: &Beat, actions: &mut Vec<Action>) {
    egui::ScrollArea::horizontal().id_salt("beat_mixer_scroll").auto_shrink([false, false]).show(ui, |ui| {
        ui.horizontal(|ui| {
            for c in &b.channels {
                let Some(t) = c.track.map(TrackId) else { continue };
                let Some(tr) = app.engine.session().track(t) else { continue };
                strip(app, ui, t, &c.name, tr.mixer.volume_db, tr.mixer.mute, tr.mixer.solo, actions);
            }
            if let Some(master) = app.engine.session().tracks.iter().find(|t| t.kind == soundcraft_model::TrackKind::Master) {
                ui.add_space(12.0);
                strip(app, ui, master.id, "Master", master.mixer.volume_db, master.mixer.mute, master.mixer.solo, actions);
            }
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn strip(app: &SoundApp, ui: &mut Ui, t: TrackId, name: &str, volume: f32, mute: bool, solo: bool, actions: &mut Vec<Action>) {
    egui::Frame::NONE.fill(CARD).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
        ui.set_width(74.0);
        ui.vertical_centered(|ui| {
            ui.label(egui::RichText::new(name).color(TEXT).small());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                // Meter.
                let level = app.meters.get(&t).map_or(0.0, |m| m.level[0].max(m.level[1]));
                let (mr, _) = ui.allocate_exact_size(vec2(6.0, 84.0), Sense::hover());
                ui.painter().rect_filled(mr, CornerRadius::same(2), Color32::from_rgb(10, 10, 14));
                let h = (level.clamp(0.0, 1.0)) * mr.height();
                let col = if level > 0.98 {
                    REC
                } else if level > 0.7 {
                    Color32::from_rgb(240, 200, 60)
                } else {
                    PLAY
                };
                ui.painter().rect_filled(Rect::from_min_max(pos2(mr.left(), mr.bottom() - h), mr.max), CornerRadius::same(2), col);
                let mut v = volume;
                let r = ui.add(egui::Slider::new(&mut v, -60.0..=12.0).vertical().show_value(false).trailing_fill(true));
                if r.changed() {
                    actions.push(Action::Mixer(t, MixerChange::Volume(v)));
                }
                if r.double_clicked() {
                    actions.push(Action::Mixer(t, MixerChange::Volume(0.0)));
                }
                r.on_hover_text(format!("{volume:+.1} dB"));
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                if ui
                    .add(egui::Button::new(egui::RichText::new("M").small()).fill(if mute { Color32::from_rgb(200, 150, 40) } else { CARD_HI }))
                    .clicked()
                {
                    actions.push(Action::Mixer(t, MixerChange::Mute(!mute)));
                }
                if ui
                    .add(egui::Button::new(egui::RichText::new("S").small()).fill(if solo { Color32::from_rgb(60, 140, 220) } else { CARD_HI }))
                    .clicked()
                {
                    actions.push(Action::Mixer(t, MixerChange::Solo(!solo)));
                }
            });
        });
    });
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
            Stroke::new(2.0, ACCENT),
            StrokeKind::Inside,
        );
    }
    if !paths.is_empty() {
        actions.push(Action::SampleChannels(paths));
    }
}

// ---------------------------------------------------------------------------------------------
// Piano roll

const KEY_H: f32 = 14.0;
const PR_STEP_W: f32 = 26.0;
const PR_KEYS_W: f32 = 46.0;
const PR_TOP_KEY: u8 = 108;
const PR_BOTTOM_KEY: u8 = 24;
const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

fn is_black(key: u8) -> bool {
    matches!(key % 12, 1 | 3 | 6 | 8 | 10)
}

fn in_scale(key: u8, scale: (u8, u8)) -> bool {
    let steps: &[u8] = match scale.1 {
        1 => &[0, 2, 4, 5, 7, 9, 11],
        2 => &[0, 2, 3, 5, 7, 8, 10],
        _ => return true,
    };
    steps.contains(&((key + 12 - scale.0 % 12) % 12))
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
            ACCENT
        } else if resp.hovered() {
            CARD_HI
        } else {
            CARD
        },
    );
    // Three white keys and two black ones.
    let keys = Rect::from_center_size(r.center(), vec2(14.0, 14.0));
    for i in 0..3 {
        let k = Rect::from_min_size(keys.min + vec2(i as f32 * 4.7, 0.0), vec2(4.0, 14.0));
        painter.rect_filled(k, CornerRadius::same(1), if has_notes { Color32::WHITE } else { TEXT.gamma_multiply(0.7) });
    }
    for i in [0.0f32, 1.0] {
        painter.rect_filled(Rect::from_min_size(keys.min + vec2(3.2 + i * 4.7, 0.0), vec2(2.6, 8.0)), CornerRadius::ZERO, Color32::BLACK);
    }
    let resp = resp.on_hover_text("Piano roll: draw melodies and chords");
    if resp.clicked() {
        view.piano = if open { None } else { Some(c.id) };
    }
}

fn piano_roll(ctx: &egui::Context, b: &Beat, view: &mut View, actions: &mut Vec<Action>) {
    let Some(cid) = view.piano else { return };
    let (Some(c), Some(p)) = (b.channel(cid).cloned(), b.pattern(b.current).cloned()) else {
        view.piano = None;
        return;
    };
    if !c.sound.pitched() {
        view.piano = None;
        return;
    }
    let mut open = true;
    let title = format!("Piano roll  ·  {}  ·  {}", c.name, p.name);
    egui::Window::new(title)
        .id(egui::Id::unique("beat_piano_roll"))
        .open(&mut open)
        .default_size([900.0, 520.0])
        .min_size([420.0, 260.0])
        .frame(egui::Frame::window(&ctx.global_style()).fill(PANEL))
        .show(ctx, |ui| {
            piano_toolbar(ui, view);
            if matches!(c.sound, Sound::Bass808) {
                ui.checkbox(&mut view.slide, "Draw slide notes");
            }
            ui.add_space(4.0);
            piano_grid(ui, b, &p, &c, view, actions);
        });
    if !open {
        view.piano = None;
    }
}

fn piano_toolbar(ui: &mut Ui, view: &mut View) {
    ui.horizontal(|ui| {
        let len_label = ui.label(egui::RichText::new("Note length").color(DIM));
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
            .width(80.0)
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
        ui.add_space(10.0);
        let scale_label = ui.label(egui::RichText::new("Scale").color(DIM));
        let scale_name = |s: (u8, u8)| match s.1 {
            0 => "Off".to_string(),
            1 => format!("{} major", NOTE_NAMES[usize::from(s.0 % 12)]),
            _ => format!("{} minor", NOTE_NAMES[usize::from(s.0 % 12)]),
        };
        egui::ComboBox::from_id_salt("pr_scale")
            .selected_text(scale_name(view.scale))
            .width(100.0)
            .show_ui(ui, |ui| {
                if ui.selectable_label(view.scale.1 == 0, "Off").clicked() {
                    view.scale = (view.scale.0, 0);
                }
                for kind in [1u8, 2] {
                    for root in 0..12u8 {
                        if ui.selectable_label(view.scale == (root, kind), scale_name((root, kind))).clicked() {
                            view.scale = (root, kind);
                        }
                    }
                }
            })
            .response
            .labelled_by(scale_label.id);
        ui.add_space(10.0);
        let chord_label = ui.label(egui::RichText::new("Chord stamp").color(DIM));
        let chords = ["Single note", "Major", "Minor", "Seventh"];
        egui::ComboBox::from_id_salt("pr_chord")
            .selected_text(chords[usize::from(view.chord.min(3))])
            .width(100.0)
            .show_ui(ui, |ui| {
                for (i, name) in chords.iter().enumerate() {
                    if ui.selectable_label(usize::from(view.chord) == i, *name).clicked() {
                        view.chord = i as u8;
                    }
                }
            })
            .response
            .labelled_by(chord_label.id);
        ui.add_space(10.0);
        ui.label(egui::RichText::new("Click: draw · Drag: move · Drag right edge: length · Right-click: delete").color(DIM).small());
    });
}

fn chord_keys(root: u8, chord: u8) -> Vec<u8> {
    let offs: &[u8] = match chord {
        1 => &[0, 4, 7],
        2 => &[0, 3, 7],
        3 => &[0, 4, 7, 10],
        _ => &[0],
    };
    offs.iter().map(|o| root.saturating_add(*o).min(127)).collect()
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

fn draw_roll_note(painter: &egui::Painter, r: Rect, color: Color32, shown: PNote) {
    let k = 0.5 + 0.5 * f32::from(shown.vel) / 127.0;
    painter.rect_filled(r, CornerRadius::same(3), color.gamma_multiply(k));
    painter.rect_stroke(r, CornerRadius::same(3), Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.5)), StrokeKind::Inside);
    if shown.slide {
        painter.line_segment([r.left_bottom(), r.right_top()], Stroke::new(1.5, Color32::WHITE));
    }
    if r.width() > 26.0 {
        painter.text(
            pos2(r.left() + 3.0, r.center().y),
            Align2::LEFT_CENTER,
            format!("{}{}", NOTE_NAMES[usize::from(shown.key % 12)], i32::from(shown.key) / 12 - 1),
            FontId::proportional(9.0),
            Color32::WHITE,
        );
    }
}

fn piano_grid(ui: &mut Ui, b: &Beat, p: &Pattern, c: &Channel, view: &mut View, actions: &mut Vec<Action>) {
    let pid = p.id;
    let cid = c.id;
    let steps = usize::from(p.steps);
    let keys = usize::from(PR_TOP_KEY - PR_BOTTOM_KEY) + 1;
    let width = PR_KEYS_W + steps as f32 * PR_STEP_W;
    let height = keys as f32 * KEY_H;
    let notes: Vec<PNote> = p.notes.get(&cid).cloned().unwrap_or_default();
    let color = crate::theme::rgb(p.color);
    let tick_px = PR_STEP_W / beat::STEP_TICKS as f32;
    egui::ScrollArea::both().id_salt("pr_scroll").auto_shrink([false, false]).scroll_source(NO_DRAG_SCROLL).show(ui, |ui| {
        let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click_and_drag());
        // Start scrolled to the middle of the keyboard (around C4).
        let first = egui::Id::unique(("pr_scrolled", cid));
        if !ui.ctx().data(|d| d.get_temp::<bool>(first).unwrap_or(false)) {
            let y = rect.top() + f32::from(PR_TOP_KEY - 72) * KEY_H;
            ui.scroll_to_rect(Rect::from_min_size(pos2(rect.left(), y), vec2(10.0, 200.0)), Some(egui::Align::Min));
            ui.ctx().data_mut(|d| d.insert_temp(first, true));
        }
        let painter = ui.painter_at(rect);
        let y_of = |key: u8| rect.top() + f32::from(PR_TOP_KEY - key.clamp(PR_BOTTOM_KEY, PR_TOP_KEY)) * KEY_H;
        let x_of = |tick: i64| rect.left() + PR_KEYS_W + tick as f32 * tick_px;
        // Rows.
        for k in PR_BOTTOM_KEY..=PR_TOP_KEY {
            let y = y_of(k);
            let row = Rect::from_min_size(pos2(rect.left() + PR_KEYS_W, y), vec2(width - PR_KEYS_W, KEY_H));
            let base = if is_black(k) { Color32::from_rgb(20, 20, 27) } else { Color32::from_rgb(28, 28, 37) };
            let fill = if view.scale.1 != 0 && in_scale(k, view.scale) { base.lerp_to_gamma(ACCENT, 0.12) } else { base };
            painter.rect_filled(row, 0.0, fill);
            painter.line_segment([pos2(row.left(), y + KEY_H), pos2(row.right(), y + KEY_H)], Stroke::new(1.0, Color32::from_rgb(14, 14, 19)));
            // Keyboard.
            let key_r = Rect::from_min_size(pos2(rect.left(), y), vec2(PR_KEYS_W, KEY_H));
            painter.rect_filled(
                key_r.shrink2(vec2(0.0, 0.5)),
                CornerRadius::ZERO,
                if is_black(k) { Color32::from_rgb(24, 24, 30) } else { Color32::from_rgb(220, 218, 230) },
            );
            if k % 12 == 0 {
                painter.text(
                    pos2(key_r.right() - 4.0, key_r.center().y),
                    Align2::RIGHT_CENTER,
                    format!("C{}", i32::from(k) / 12 - 1),
                    FontId::proportional(9.0),
                    Color32::from_rgb(40, 40, 50),
                );
            }
        }
        // Columns: steps, beats, bars.
        for i in 0..=steps {
            let x = rect.left() + PR_KEYS_W + i as f32 * PR_STEP_W;
            let (w, col) = if i % 16 == 0 {
                (1.5, LINE)
            } else if i % 4 == 0 {
                (1.0, LINE.gamma_multiply(0.8))
            } else {
                (1.0, LINE.gamma_multiply(0.35))
            };
            painter.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(w, col));
        }
        // Ghost: the channel's step-sequencer hits, faint, for reference.
        for i in 0..steps {
            let s = p.step(cid, i);
            if s.on {
                let key = c.sound.note(s.pitch);
                let r = Rect::from_min_size(pos2(x_of(i as i64 * beat::STEP_TICKS), y_of(key)), vec2(PR_STEP_W, KEY_H)).shrink(1.0);
                painter.rect_stroke(r, CornerRadius::same(3), Stroke::new(1.0, color.gamma_multiply(0.6)), StrokeKind::Inside);
            }
        }
        // Notes (the dragged one where the pointer has it).
        let pointer = ui.ctx().input(|i| i.pointer.interact_pos());
        let to_tick = |x: f32| ((x - rect.left() - PR_KEYS_W) / tick_px) as i64;
        let to_key =
            |y: f32| (i32::from(PR_TOP_KEY) - ((y - rect.top()) / KEY_H).floor() as i32).clamp(i32::from(PR_BOTTOM_KEY), i32::from(PR_TOP_KEY));
        let snap = |t: i64| (t / beat::STEP_TICKS) * beat::STEP_TICKS;
        let mut hovered: Option<(usize, bool)> = None;
        let mut note_rects: Vec<Rect> = Vec::with_capacity(notes.len());
        for (i, n) in notes.iter().enumerate() {
            let shown = match (view.note_drag, pointer) {
                (Some((di, resize, grab_t, grab_k)), Some(pos)) if di == i => {
                    dragged_note(*n, resize, to_tick(pos.x), to_key(pos.y), grab_t, grab_k)
                }
                _ => *n,
            };
            let r = Rect::from_min_size(pos2(x_of(i64::from(shown.start)), y_of(shown.key)), vec2(shown.len as f32 * tick_px, KEY_H))
                .shrink2(vec2(0.5, 1.0));
            note_rects.push(r);
            draw_roll_note(&painter, r, color, shown);
            if let Some(pos) = pointer
                && r.contains(pos)
            {
                hovered = Some((i, pos.x > r.right() - 6.0));
            }
        }
        // Interaction.
        if let Some((_, edge)) = hovered {
            ui.ctx().set_cursor_icon(if edge { egui::CursorIcon::ResizeHorizontal } else { egui::CursorIcon::Grab });
        }
        // A drag is aimed where the button went down, not where the pointer is by the time the
        // drag is recognised.
        let origin = ui.ctx().input(|i| i.pointer.press_origin());
        if resp.drag_started()
            && let Some(pos) = origin
            && let Some(i) = note_rects.iter().position(|r| r.contains(pos))
            && let Some(n) = notes.get(i)
        {
            let edge = pos.x > note_rects[i].right() - 6.0;
            view.note_drag = Some((i, edge, to_tick(pos.x) - i64::from(n.start), to_key(pos.y) - i32::from(n.key)));
        }
        if resp.drag_stopped()
            && let (Some((i, resize, grab_t, grab_k)), Some(pos)) = (view.note_drag.take(), pointer)
            && let Some(n) = notes.get(i).copied()
        {
            let new = dragged_note(n, resize, to_tick(pos.x), to_key(pos.y), grab_t, grab_k);
            if new != n {
                view.note_len = new.len;
                actions.push(Action::Edit(if resize { "Note Length" } else { "Move Note" }, Box::new(move |b| b.set_note(pid, cid, i, new))));
            }
        }
        if resp.clicked()
            && hovered.is_none()
            && let Some(pos) = pointer
            && pos.x > rect.left() + PR_KEYS_W
        {
            let start = u32::try_from(snap(to_tick(pos.x)).max(0)).unwrap_or(0);
            let len = if view.note_len == 0 { beat::STEP_TICKS as u32 } else { view.note_len };
            let slide = view.slide && matches!(c.sound, Sound::Bass808);
            let keys = chord_keys(to_key(pos.y) as u8, if slide { 0 } else { view.chord });
            actions.push(Action::Edit(
                "Draw Note",
                Box::new(move |b| {
                    for key in keys {
                        b.add_note(pid, cid, PNote { start, len, key, vel: 100, slide });
                    }
                }),
            ));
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
}

#[cfg(test)]
#[path = "beat_window_tests.rs"]
mod tests;
