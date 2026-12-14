//! The channel settings window (opened by clicking a channel in the rack: the instrument's
//! controls, quick effects and a list of sounds to switch to) and the mixer's effect slots.

use super::{Action, BrowserItem, Channel, DRUM_VOICES, KIT, KIT_PIECES, MixerChange, STROKE, Sound, SoundApp, View, instrument_families, keys, pal};
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Sense, Stroke, Ui, pos2, vec2};
use serde_json::json;
use soundcraft_dsp::{Category, ParamInfo, Taper, Unit};
use soundcraft_engine::channel_fx;
use soundcraft_model::{Insert, TrackId};

/// A change to a track's instrument settings or its effect slots.
#[derive(Clone, Debug)]
pub(super) enum FxChange {
    /// An instrument parameter.
    Inst(String, f32),
    /// A parameter of the effect in a slot.
    Param(usize, String, f32),
    /// Put an effect in a slot.
    Add(usize, &'static str),
    /// Add an effect at its usual place in the chain.
    AddInOrder(&'static str),
    /// Switch one of the channel settings' effects on, adding it if it isn't there.
    On(&'static Quick),
    /// Turn a control of one of them, which switches it on.
    Turn(&'static Quick, String, f32),
    Remove(usize),
    Bypass(usize, bool),
}

/// An effect you can switch on from the channel settings.
#[derive(Debug)]
pub(super) struct Quick {
    pub(super) title: &'static str,
    pub(super) plugin: &'static str,
    tip: &'static str,
    /// Where its light sets it when it is first switched on, for an effect whose usual settings
    /// change nothing.
    start: &'static [(&'static str, f32)],
}

/// The effects every channel offers, in the order the sound goes through them.
pub(super) static QUICK_FX: &[Quick] = &[
    Quick {
        title: "EQ",
        plugin: "lyfe_eq",
        tip: "More or less bass, mids and treble. Filter: left keeps only the bass, right only the top.",
        start: &[("low", 4.0), ("high", 4.0)],
    },
    Quick { title: "Punch", plugin: "lyfe_punch", tip: "Evens out loud and soft, for a tighter, fuller sound (a compressor).", start: &[] },
    Quick { title: "Distortion", plugin: "lyfe_drive", tip: "From a warm glow to a guitar amp or a fuzz pedal.", start: &[] },
    Quick { title: "Chorus", plugin: "lyfe_chorus", tip: "Wide and shimmering, like several playing together.", start: &[] },
    Quick { title: "Delay", plugin: "lyfe_delay", tip: "Echoes in time with the song.", start: &[] },
    Quick { title: "Reverb", plugin: "lyfe_reverb", tip: "The space around the sound, from a room to a cathedral.", start: &[] },
    Quick { title: "Loudness", plugin: "lyfe_loud", tip: "Louder without clipping (a limiter).", start: &[] },
];

static VOLUME: ParamInfo =
    ParamInfo { id: "volume", name: "Volume", min: -60.0, max: 12.0, default: 0.0, unit: Unit::Db, taper: Taper::Linear, choices: &[] };
static PAN: ParamInfo = ParamInfo { id: "pan", name: "Pan", min: -1.0, max: 1.0, default: 0.0, unit: Unit::None, taper: Taper::Linear, choices: &[] };

pub(super) fn apply_fx(app: &mut SoundApp, t: TrackId, change: FxChange) {
    let begin = |app: &SoundApp, label: &str| {
        // A knob drag is one Undo step, recorded on release.
        STROKE.with(|s| {
            let mut s = s.borrow_mut();
            if s.is_none() {
                *s = Some((label.to_string(), app.engine.session_arc()));
            }
        });
    };
    const FULL: &str = "Every effect slot on this channel is in use: remove one first";
    match change {
        FxChange::Inst(id, v) => {
            begin(app, "Instrument Setting");
            let Some(ins) = app.engine.session_mut().track_mut(t).and_then(|tr| tr.instrument.as_mut()) else { return };
            if let Some(pi) = soundcraft_dsp::plugin_info(&ins.plugin).and_then(|i| i.params.iter().find(|p| p.id == id)) {
                ins.params.insert(id, pi.clamp(v));
            }
        }
        FxChange::Param(slot, id, v) => {
            begin(app, "Effect Setting");
            channel_fx::set(app.engine.session_mut(), t, slot, &id, v);
        }
        FxChange::On(q) => {
            begin(app, "Effect On");
            if channel_fx::switch_on(app.engine.session_mut(), t, q.plugin, q.start).is_none() {
                app.ui.status = FULL.to_string();
            }
        }
        FxChange::Turn(q, id, v) => {
            begin(app, "Effect Setting");
            let s = app.engine.session_mut();
            match channel_fx::switch_on(s, t, q.plugin, &[]) {
                Some(slot) => {
                    channel_fx::set(s, t, slot, &id, v);
                }
                None => app.ui.status = FULL.to_string(),
            }
        }
        FxChange::AddInOrder(plugin) => {
            begin(app, "Add Effect");
            if channel_fx::add(app.engine.session_mut(), t, plugin).is_none() {
                app.ui.status = FULL.to_string();
            }
        }
        FxChange::Add(slot, plugin) => {
            let _ = app.run("mix.insert", json!({"track": t.0, "slot": slot, "plugin": plugin}));
        }
        FxChange::Remove(slot) => {
            let _ = app.run("mix.insert_remove", json!({"track": t.0, "slot": slot}));
        }
        FxChange::Bypass(slot, on) => {
            let _ = app.run("mix.insert_bypass", json!({"track": t.0, "slot": slot, "value": on}));
        }
    }
}

/// A big labelled knob for one parameter (a menu for choices, a box for switches). Drag up or
/// down (Shift for fine steps); double-click resets. Returns the new value.
pub(super) fn param_knob(
    ui: &mut Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    pi: &ParamInfo,
    value: f32,
    color: Color32,
    enabled: bool,
) -> Option<f32> {
    let p = pal();
    match pi.unit {
        Unit::Toggle => {
            let mut on = value >= 0.5;
            return super::tick_box(ui, &mut on, pi.name).changed().then_some(if on { 1.0 } else { 0.0 });
        }
        Unit::Choice => {
            let mut out = None;
            ui.vertical(|ui| {
                ui.label(egui::RichText::new(pi.name).small().color(p.dim));
                egui::ComboBox::from_id_salt((salt, pi.id)).selected_text(pi.format(value)).width(110.0).show_ui(ui, |ui| {
                    for (i, c) in pi.choices.iter().enumerate() {
                        if ui.selectable_label(value.round() as usize == i, *c).clicked() {
                            out = Some(i as f32);
                        }
                    }
                });
            });
            return out;
        }
        _ => {}
    }
    let (r, resp) = ui.allocate_exact_size(vec2(knob_width(pi), 66.0), Sense::click_and_drag());
    let c = pos2(r.center().x, r.top() + 22.0);
    let rad = 18.0;
    let t = pi.to_normalized(value);
    let a0 = std::f32::consts::PI * 0.75;
    let sweep = std::f32::consts::PI * 1.5;
    let color = if enabled { color } else { p.dim };
    let painter = ui.painter();
    let ring = |t0: f32, t1: f32| -> Vec<Pos2> {
        (0..=32).map(|i| a0 + sweep * (t0 + (t1 - t0) * i as f32 / 32.0)).map(|a| c + vec2(a.cos(), a.sin()) * rad).collect()
    };
    painter.add(egui::Shape::line(ring(0.0, 1.0), Stroke::new(3.0, p.well)));
    // Pan-like controls fill from the middle.
    let from = if pi.min < 0.0 && pi.max > 0.0 { pi.to_normalized(0.0) } else { 0.0 };
    painter.add(egui::Shape::line(ring(from.min(t), from.max(t)), Stroke::new(3.0, color)));
    painter.circle_filled(c, rad - 5.0, if resp.hovered() || resp.dragged() { p.card_hi } else { p.card });
    let a = a0 + sweep * t;
    painter.line_segment([c + vec2(a.cos(), a.sin()) * 4.0, c + vec2(a.cos(), a.sin()) * (rad - 6.0)], Stroke::new(2.0, p.text));
    let shown = if resp.hovered() || resp.dragged() { value_text(pi, value) } else { pi.name.to_string() };
    painter.text(
        pos2(r.center().x, r.bottom() - 10.0),
        Align2::CENTER_CENTER,
        shown,
        FontId::proportional(11.0),
        if enabled { p.text } else { p.dim },
    );
    let resp = resp.on_hover_text(format!("{}: {} (drag up or down · Shift: fine · double-click: reset)", pi.name, value_text(pi, value)));
    if resp.double_clicked() {
        return Some(pi.default);
    }
    if resp.dragged() {
        let dy = -resp.drag_delta().y;
        if dy != 0.0 {
            let fine = ui.input(|i| i.modifiers.shift);
            let nt = (t + dy / if fine { 800.0 } else { 200.0 }).clamp(0.0, 1.0);
            return Some(pi.from_normalized(nt));
        }
    }
    None
}

/// A knob is as wide as its name needs (at least 62 points), so long names don't run together.
fn knob_width(pi: &ParamInfo) -> f32 {
    (pi.name.chars().count() as f32 * 6.4 + 12.0).max(62.0)
}

fn value_text(pi: &ParamInfo, value: f32) -> String {
    if pi.id == "pan" {
        let v = (value * 100.0).round();
        return if v == 0.0 {
            "Centre".to_string()
        } else if v < 0.0 {
            format!("{:.0}% left", -v)
        } else {
            format!("{v:.0}% right")
        };
    }
    pi.format(value)
}

/// Section boxes don't wrap on their own (egui places a box before knowing its size), so rows
/// are broken by hand: each box's width is known from its controls.
struct Flow {
    avail: f32,
    used: f32,
}

impl Flow {
    const GAP: f32 = 8.0;

    fn new(ui: &Ui) -> Self {
        Self { avail: ui.available_width(), used: 0.0 }
    }

    /// Call before a box `width` wide: starts a new row when it wouldn't fit on this one.
    fn next(&mut self, ui: &mut Ui, width: f32) {
        if self.used > 0.0 && self.used + width > self.avail {
            ui.end_row();
            self.used = 0.0;
        }
        self.used += width + Self::GAP;
    }
}

fn control_width(p: &ParamInfo) -> f32 {
    match p.unit {
        Unit::Choice => 118.0,
        Unit::Toggle => p.name.chars().count() as f32 * 6.8 + 34.0,
        _ => knob_width(p),
    }
}

/// A section's controls broken into rows that fit in `avail`.
fn rows<'a>(params: &[&'a ParamInfo], avail: f32) -> Vec<Vec<&'a ParamInfo>> {
    let mut out: Vec<Vec<&ParamInfo>> = vec![Vec::new()];
    let mut used = 0.0;
    for &p in params {
        let w = control_width(p) + 2.0;
        if used > 0.0 && used + w > avail - 24.0 {
            out.push(Vec::new());
            used = 0.0;
        }
        used += w;
        if let Some(row) = out.last_mut() {
            row.push(p);
        }
    }
    out
}

/// How wide a section of these controls is in `avail` (title included).
fn section_width(title: &str, params: &[&ParamInfo], avail: f32) -> f32 {
    let controls = rows(params, avail)
        .iter()
        .map(|r| r.iter().map(|p| control_width(p)).sum::<f32>() + 2.0 * r.len().saturating_sub(1) as f32)
        .fold(0.0, f32::max);
    let title = title.chars().count() as f32 * 9.0 + 50.0;
    controls.max(title) + 22.0
}

/// A section's controls, `avail` wide at most; calls `set` with each one that was moved.
#[allow(clippy::too_many_arguments)]
fn controls(
    ui: &mut Ui,
    salt: (&str, u64, usize),
    params: &[&ParamInfo],
    avail: f32,
    color: Color32,
    on: bool,
    value: impl Fn(&ParamInfo) -> f32,
    mut set: impl FnMut(&ParamInfo, f32),
) {
    for row in rows(params, avail) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for pi in row {
                if let Some(v) = param_knob(ui, salt, pi, value(pi), color, on) {
                    set(pi, v);
                }
            }
        });
    }
}

/// What was clicked in a section's title.
#[derive(Clone, Copy, PartialEq)]
enum Title {
    Power,
    Remove,
}

/// A titled box of controls, like one section of a hardware synth's panel. With `power`, the
/// light and the name switch it.
fn section(ui: &mut Ui, title: &str, tip: &str, power: Option<bool>, removable: bool, add: impl FnOnce(&mut Ui)) -> Option<Title> {
    let p = pal();
    let mut clicked = None;
    let lit = power == Some(true);
    egui::Frame::NONE
        .fill(if lit { p.card_hi } else { p.card })
        .corner_radius(CornerRadius::same(10))
        .stroke(Stroke::new(1.0, if lit { p.play } else { p.line }))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    if let Some(on) = power {
                        let (r, resp) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::click());
                        let stroke = Stroke::new(2.0, if on { p.play } else { p.dim });
                        ui.painter().circle_stroke(r.center(), 6.0, stroke);
                        ui.painter().line_segment([r.center() - vec2(0.0, 8.0), r.center() - vec2(0.0, 2.0)], stroke);
                        if resp.on_hover_text(if on { "Switch off" } else { "Switch on" }).clicked() {
                            clicked = Some(Title::Power);
                        }
                    }
                    let text = egui::RichText::new(title.to_uppercase())
                        .strong()
                        .color(if power == Some(false) { p.dim } else { p.text })
                        .font(FontId::proportional(13.0));
                    if power.is_some() {
                        let name = ui.add(egui::Label::new(text).selectable(false).sense(Sense::click()));
                        if name.on_hover_text(tip).clicked() {
                            clicked = Some(Title::Power);
                        }
                    } else {
                        ui.label(text);
                    }
                    if removable && ui.add(egui::Button::new("\u{00D7}").frame(false)).on_hover_text("Remove this effect").clicked() {
                        clicked = Some(Title::Remove);
                    }
                });
                add(ui);
            });
        });
    clicked
}

/// An instrument's parameters in sections: those sharing a first word ("Amp Attack", "Amp
/// Decay") together, the rest under "Sound".
fn groups(params: &[&'static ParamInfo]) -> Vec<(String, Vec<&'static ParamInfo>)> {
    let first = |p: &ParamInfo| p.name.split_whitespace().next().unwrap_or("").to_string();
    let mut out: Vec<(String, Vec<&'static ParamInfo>)> = Vec::new();
    for &pi in params {
        let word = first(pi);
        let shared = params.iter().filter(|q| first(q) == word).count() > 1;
        let title = if shared { word } else { "Sound".to_string() };
        match out.iter_mut().find(|(t, _)| *t == title) {
            Some((_, v)) => v.push(pi),
            None => out.push((title, vec![pi])),
        }
    }
    // "Sound" first, like the main controls of a synth.
    out.sort_by_key(|(t, _)| t != "Sound");
    out
}

/// The family of sounds a channel's sound belongs to, for the list beside its settings.
fn family_of(sound: &Sound) -> String {
    match sound {
        Sound::Instrument { note: Some(_), .. } => "Acoustic Drums".to_string(),
        Sound::Instrument { id, .. } => soundcraft_dsp::plugins::sampled::group(id).unwrap_or("Keys").to_string(),
        Sound::Drum { .. } => "Drum Machine".to_string(),
        _ => "Synths".to_string(),
    }
}

/// Every sound of a family, as (name, sound).
fn family_sounds(family: &str) -> Vec<(String, Sound)> {
    match family {
        "Acoustic Drums" => {
            KIT_PIECES.iter().map(|&(n, note)| (n.to_string(), Sound::Instrument { id: KIT.to_string(), note: Some(note) })).collect()
        }
        "Drum Machine" => DRUM_VOICES.iter().map(|&(n, note)| (n.to_string(), Sound::Drum { note })).collect(),
        "Synths" => vec![
            ("Synth".to_string(), Sound::Synth { root: 48 }),
            ("Synth Bass".to_string(), Sound::Synth { root: 36 }),
            ("808 Bass".to_string(), Sound::Bass808),
        ],
        f => instrument_families()
            .into_iter()
            .filter(|(fam, _)| *fam == f)
            .flat_map(|(_, items)| items)
            .map(|(n, id)| (n.to_string(), Sound::Instrument { id: id.to_string(), note: None }))
            .collect(),
    }
}

fn families() -> Vec<String> {
    let mut v: Vec<String> = instrument_families().into_iter().map(|(f, _)| f.to_string()).collect();
    v.extend(["Acoustic Drums", "Drum Machine", "Synths"].map(String::from));
    v
}

/// The channel settings: volume and pan, the instrument's own controls, quick effects, and the
/// sounds it can switch to (keeping its notes).
pub(super) fn channel_settings(app: &SoundApp, ui: &mut Ui, c: &Channel, view: &mut View, actions: &mut Vec<Action>) {
    let p = pal();
    let Some(t) = c.track.map(TrackId) else {
        ui.label("This channel isn't ready yet: play or edit the beat first.");
        return;
    };
    let Some(tr) = app.engine.session().track(t) else { return };
    // The sounds to switch to, down the right side; the controls wrap in what's left, over a
    // keyboard to try it all on.
    egui::Panel::right(("chan_sounds_panel", c.id))
        .exact_size(200.0)
        .frame(egui::Frame::NONE.inner_margin(egui::Margin { left: 10, right: 0, top: 0, bottom: 0 }))
        .show(ui, |ui| sound_list(ui, c, actions));
    egui::Panel::bottom(("chan_keys_panel", c.id))
        .exact_size(keys::HEIGHT)
        .show_separator_line(false)
        .frame(egui::Frame::NONE.inner_margin(egui::Margin { left: 0, right: 0, top: 6, bottom: 0 }))
        .show(ui, |ui| keys::keyboard(ui, c, view));
    egui::ScrollArea::vertical().id_salt(("chan_settings", c.id)).auto_shrink([false, false]).show(ui, |ui| {
        ui.set_max_width(ui.available_width());
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        let avail = ui.available_width();
        ui.horizontal_wrapped(|ui| {
            let mut flow = Flow::new(ui);
            // Channel: the mixer track's volume and pan.
            flow.next(ui, section_width("Channel", &[&VOLUME, &PAN], avail));
            section(ui, "Channel", "", None, false, |ui| {
                let pan = super::pan_of(&tr.mixer.pan);
                let value = |pi: &ParamInfo| if pi.id == "pan" { pan } else { tr.mixer.volume_db };
                controls(ui, ("chan", c.id, 0), &[&VOLUME, &PAN], avail, p.accent, true, value, |pi, v| {
                    actions.push(Action::Mixer(t, if pi.id == "pan" { MixerChange::Pan(v) } else { MixerChange::Volume(v) }));
                });
            });
            // The instrument's own controls (for a drum, only that drum's).
            if let Some(ins) = &tr.instrument
                && let Some(info) = soundcraft_dsp::plugin_info(&ins.plugin)
            {
                let params: Vec<&'static ParamInfo> = info.params.iter().filter(|pi| plays_on(&c.sound, pi.id)).collect();
                // A drum's few knobs make one box named after it.
                let sections = if matches!(c.sound, Sound::Drum { .. }) { vec![(c.name.clone(), params)] } else { groups(&params) };
                for (n, (title, params)) in sections.into_iter().enumerate() {
                    let title = if title == "Sound" { info.name.to_string() } else { title };
                    flow.next(ui, section_width(&title, &params, avail));
                    section(ui, &title, "", None, false, |ui| {
                        let value = |pi: &ParamInfo| ins.params.get(pi.id).copied().unwrap_or(pi.default);
                        controls(ui, ("inst", c.id, n), &params, avail, p.accent2, true, value, |pi, v| {
                            actions.push(Action::Fx(t, FxChange::Inst(pi.id.to_string(), v)));
                        });
                    });
                }
            }
        });
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("EFFECTS").small().strong().color(p.dim));
            ui.label(egui::RichText::new("Turn a knob or click a light to switch one on").small().color(p.dim));
        });
        ui.horizontal_wrapped(|ui| effects(ui, c, t, &tr.mixer.inserts, avail, actions));
        ui.horizontal(|ui| {
            ui.menu_button("+  More effects", |ui| {
                if let Some(id) = effect_menu(ui) {
                    actions.push(Action::Fx(t, FxChange::AddInOrder(id)));
                }
            })
            .response
            .on_hover_text("Every effect, by kind");
            if ui.button("Effect slots in the mixer").on_hover_text("Open this channel's mixer track (F9)").clicked() {
                view.show_mixer = true;
                view.mix_sel = Some(t.0);
            }
            if matches!(c.sound, Sound::Sample) && ui.button("Load a sample…").clicked() {
                actions.push(Action::LoadSample(c.id));
            }
        });
    });
}

/// The channel's effects: a box for each of [`QUICK_FX`], on or off, then one for everything else
/// in its slots (picked from the full list, or in projects from before).
fn effects(ui: &mut Ui, c: &Channel, t: TrackId, slots: &[Option<Insert>], avail: f32, actions: &mut Vec<Action>) {
    let p = pal();
    let mut flow = Flow::new(ui);
    let mut listed = Vec::new();
    for (n, q) in QUICK_FX.iter().enumerate() {
        let Some(info) = soundcraft_dsp::plugin_info(q.plugin) else { continue };
        let params: Vec<&ParamInfo> = info.params.iter().collect();
        flow.next(ui, section_width(q.title, &params, avail));
        let slot = slots.iter().position(|s| s.as_ref().is_some_and(|i| i.plugin == q.plugin));
        listed.extend(slot);
        let ins = slot.and_then(|s| slots[s].as_ref());
        let on = ins.is_some_and(|i| !i.bypass);
        let clicked = section(ui, q.title, q.tip, Some(on), false, |ui| {
            let value = |pi: &ParamInfo| ins.and_then(|i| i.params.get(pi.id).copied()).unwrap_or(pi.default);
            controls(ui, ("fx", c.id, n), &params, avail, p.play, on, value, |pi, v| {
                actions.push(Action::Fx(t, FxChange::Turn(q, pi.id.to_string(), v)));
            });
        });
        if clicked.is_some() {
            let change = match slot {
                Some(s) if on => FxChange::Bypass(s, true),
                _ => FxChange::On(q),
            };
            actions.push(Action::Fx(t, change));
        }
    }
    for (slot, ins) in slots.iter().enumerate().filter(|(s, _)| !listed.contains(s)) {
        let Some(ins) = ins else { continue };
        let info = soundcraft_dsp::plugin_info(&ins.plugin);
        let title = info.map_or(ins.plugin.as_str(), |i| i.name);
        let params: Vec<&ParamInfo> = info.map(|i| i.params.iter().collect()).unwrap_or_default();
        flow.next(ui, section_width(title, &params, avail));
        let clicked = section(ui, title, "Click to switch it on or off", Some(!ins.bypass), true, |ui| {
            let value = |pi: &ParamInfo| ins.params.get(pi.id).copied().unwrap_or(pi.default);
            controls(ui, ("slotfx", c.id, slot), &params, avail, p.play, !ins.bypass, value, |pi, v| {
                if ins.bypass {
                    actions.push(Action::Fx(t, FxChange::Bypass(slot, false)));
                }
                actions.push(Action::Fx(t, FxChange::Param(slot, pi.id.to_string(), v)));
            });
        });
        match clicked {
            Some(Title::Power) => actions.push(Action::Fx(t, FxChange::Bypass(slot, !ins.bypass))),
            Some(Title::Remove) => actions.push(Action::Fx(t, FxChange::Remove(slot))),
            None => {}
        }
    }
}

/// Whether instrument parameter `id` matters to `sound`: the Drum Synth plays one voice per
/// channel, so a kick channel shows the kick's knobs (and the level), not the snare's.
pub(super) fn plays_on(sound: &Sound, id: &str) -> bool {
    let Sound::Drum { note } = sound else { return true };
    let voice = match note {
        36 | 35 => "kick_",
        38 | 40 => "snare_",
        42 | 44 => "hat_",
        46 => "open_hat_",
        41 | 43 | 45 | 47 | 48 | 50 => "tom_",
        49 | 51 | 52 | 55 | 57 | 59 => "cymbal_",
        _ => "",
    };
    id == "level" || (!voice.is_empty() && id.starts_with(voice))
}

/// The sounds of the channel's family (switchable to another family), like an instrument's
/// preset list: clicking one swaps the sound and keeps the notes.
fn sound_list(ui: &mut Ui, c: &Channel, actions: &mut Vec<Action>) {
    let p = pal();
    let key = egui::Id::unique(("chan_family", c.id));
    let mut family = ui.ctx().data(|d| d.get_temp::<String>(key)).unwrap_or_else(|| family_of(&c.sound));
    egui::ComboBox::from_id_salt(("family", c.id)).selected_text(egui::RichText::new(&family).strong()).width(190.0).show_ui(ui, |ui| {
        for f in families() {
            if ui.selectable_label(f == family, &f).clicked() {
                family = f;
            }
        }
    });
    ui.ctx().data_mut(|d| d.insert_temp(key, family.clone()));
    ui.add_space(4.0);
    egui::ScrollArea::vertical().id_salt(("chan_sounds", c.id)).auto_shrink([false, false]).show(ui, |ui| {
        for (name, sound) in family_sounds(&family) {
            let current = sound == c.sound;
            let text = egui::RichText::new(&name).color(if current { p.on_accent } else { p.text });
            let r =
                ui.add_sized(vec2(ui.available_width(), 22.0), egui::Button::new(text).fill(if current { p.accent } else { Color32::TRANSPARENT }));
            if r.on_hover_text("Switch to this sound (notes stay)").clicked() && !current {
                actions.push(Action::SwapSound(c.id, BrowserItem::Sound(name, sound)));
            }
        }
    });
}

fn category_name(c: Category) -> &'static str {
    match c {
        Category::Eq => "EQ & Filter",
        Category::Dynamics => "Dynamics",
        Category::PitchShift => "Pitch",
        Category::Reverb => "Reverb",
        Category::Delay => "Delay",
        Category::Modulation => "Modulation",
        Category::Harmonic => "Distortion",
        Category::Dither => "Utility",
        Category::Instrument => "Instruments",
        Category::Other => "Utility",
    }
}

/// The built-in effects, by category, for a slot's menu.
fn effect_menu(ui: &mut Ui) -> Option<&'static str> {
    let mut picked = None;
    let mut cats: Vec<&'static str> = Vec::new();
    let effects: Vec<&'static soundcraft_dsp::PluginInfo> =
        soundcraft_dsp::plugins().iter().copied().filter(|i| !i.is_instrument && !i.params.is_empty() && i.category != Category::Dither).collect();
    for i in &effects {
        let c = category_name(i.category);
        if !cats.contains(&c) {
            cats.push(c);
        }
    }
    for cat in cats {
        ui.menu_button(cat, |ui| {
            for i in effects.iter().filter(|i| category_name(i.category) == cat) {
                if ui.button(i.name).clicked() {
                    picked = Some(i.id);
                    ui.close();
                }
            }
        });
    }
    picked
}

/// The selected mixer track's effect slots, FL-style: each slot names its effect (click for a
/// menu of effects), a light switches it on and off, and the open one shows its knobs.
pub(super) fn insert_panel(app: &SoundApp, ui: &mut Ui, t: TrackId, name: &str, view: &mut View, actions: &mut Vec<Action>) {
    let p = pal();
    let Some(tr) = app.engine.session().track(t) else { return };
    ui.label(egui::RichText::new(format!("Mixer \u{00B7} {name}")).strong().color(p.text));
    ui.label(egui::RichText::new("Click a slot to pick an effect · the light switches it on/off").small().color(p.dim));
    ui.add_space(4.0);
    egui::ScrollArea::vertical().id_salt(("insert_panel", t.0)).auto_shrink([false, false]).show(ui, |ui| {
        for (slot, ins) in tr.mixer.inserts.iter().enumerate() {
            let info = ins.as_ref().and_then(|i| soundcraft_dsp::plugin_info(&i.plugin));
            let open = view.fx_open == Some((t.0, slot));
            egui::Frame::NONE
                .fill(if open { p.card_hi } else { p.card })
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(6, 3))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.set_width(ui.available_width());
                        // Expand arrow.
                        let arrow = if open { "\u{2212}" } else { "+" };
                        if ui.add_enabled(info.is_some(), egui::Button::new(arrow).frame(false)).on_hover_text("Show its knobs").clicked() {
                            view.fx_open = if open { None } else { Some((t.0, slot)) };
                        }
                        let label = match info {
                            Some(i) => egui::RichText::new(i.name).color(if ins.as_ref().is_some_and(|x| x.bypass) { p.dim } else { p.text }),
                            None => egui::RichText::new(format!("Slot {}", slot + 1)).italics().color(p.dim),
                        };
                        let menu = ui.menu_button(label, |ui| {
                            if let Some(id) = effect_menu(ui) {
                                actions.push(Action::Fx(t, FxChange::Add(slot, id)));
                                view.fx_open = Some((t.0, slot));
                            }
                            if ins.is_some() {
                                ui.separator();
                                if ui.button("Remove").clicked() {
                                    actions.push(Action::Fx(t, FxChange::Remove(slot)));
                                    ui.close();
                                }
                            }
                        });
                        menu.response.on_hover_text("Pick an effect for this slot");
                        if let Some(i) = ins {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let (r, resp) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::click());
                                ui.painter().circle_filled(r.center(), 5.0, if i.bypass { p.line } else { p.play });
                                if resp.on_hover_text(if i.bypass { "Switch on" } else { "Switch off" }).clicked() {
                                    actions.push(Action::Fx(t, FxChange::Bypass(slot, !i.bypass)));
                                }
                            });
                        }
                    });
                    if open && let (Some(i), Some(info)) = (ins, info) {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(2.0, 4.0);
                            for pi in info.params {
                                let v = i.params.get(pi.id).copied().unwrap_or(pi.default);
                                if let Some(v) = param_knob(ui, ("slot", t.0, slot), pi, v, p.play, !i.bypass) {
                                    if i.bypass {
                                        actions.push(Action::Fx(t, FxChange::Bypass(slot, false)));
                                    }
                                    actions.push(Action::Fx(t, FxChange::Param(slot, pi.id.to_string(), v)));
                                }
                            }
                        });
                    }
                });
            ui.add_space(2.0);
        }
    });
}
