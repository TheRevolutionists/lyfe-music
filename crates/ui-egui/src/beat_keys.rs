//! Hearing sounds without pressing Play: the keyboard under the channel settings, the piano
//! roll's keys and notes, and a channel's new sound as soon as it is picked. Keys sound through
//! the channel's effects and fader, as they will in the song.

use super::{Action, Beat, Channel, Sound, SoundApp, View, is_black, note_name, pal};
use egui::{Align2, Color32, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use soundcraft_dsp::library::{self, Status};
use soundcraft_dsp::plugins::sampled;
use soundcraft_model::TrackId;
use std::time::Duration;

/// The notes being tried out (kept in [`View`]).
#[derive(Clone, Default)]
pub(super) struct Keys {
    /// The key held by the pointer this frame: (track, key, velocity).
    want: Option<(u64, u8, u8)>,
    /// The one sounding for it, and since when.
    held: Option<(u64, u8, f64)>,
    /// Keys to strike briefly.
    strike: Vec<(u64, u8, u8)>,
    /// Those struck, and when they are let go.
    ringing: Vec<(u64, u8, f64)>,
    /// A channel to hear once its sound is ready: (channel, not before, give up after).
    waiting: Option<(u64, f64, f64)>,
    /// Every key sent to the player, for tests.
    #[cfg(test)]
    pub(super) sent: Vec<(u64, u8, u8)>,
}

/// The shortest a key sounds, in seconds, however quickly it is let go.
const TAP: f64 = 0.2;

impl Keys {
    /// The pointer holds this key down; call every frame it does.
    pub(super) fn hold(&mut self, track: Option<u64>, key: u8, velocity: u8) {
        self.want = track.map(|t| (t, key, velocity));
    }

    /// Sounds a key for a moment.
    pub(super) fn strike(&mut self, track: Option<u64>, key: u8, velocity: u8) {
        self.strike.extend(track.map(|t| (t, key, velocity)));
    }

    /// Plays a channel's sound once, as soon as it has loaded.
    pub(super) fn hear(&mut self, channel: u64, now: f64) {
        // A moment for the player to take the new sound in.
        self.waiting = Some((channel, now + 0.08, now + 8.0));
    }

    /// Whether this key is sounding (to draw it pressed).
    fn down(&self, track: Option<u64>, key: u8) -> bool {
        track.is_some_and(|t| self.held.is_some_and(|h| (h.0, h.1) == (t, key)) || self.ringing.iter().any(|r| (r.0, r.1) == (t, key)))
    }

    /// Strikes the channel waiting to be heard once its sound has loaded.
    fn wait(&mut self, app: &SoundApp, now: f64, b: Option<&Beat>) {
        let Some((id, from, until)) = self.waiting.filter(|w| now >= w.1) else { return };
        debug_assert!(now >= from);
        let Some(c) = b.and_then(|b| b.channel(id)).filter(|_| now <= until && !app.is_playing()) else {
            self.waiting = None;
            return;
        };
        match status(&c.sound) {
            Some(Status::Loading) => {}
            // Nothing has asked for it yet: without a sound device nothing will.
            None if recorded(&c.sound).is_some() => {}
            Some(Status::Missing) => self.waiting = None,
            _ => {
                self.waiting = None;
                self.strike(c.track, c.sound.note(0), 96);
            }
        }
    }

    /// Passes the frame's keys on to the player; call once, after drawing.
    pub(super) fn send(&mut self, app: &SoundApp, ctx: &egui::Context, b: Option<&Beat>) {
        let now = ctx.input(|i| i.time);
        let mut out: Vec<(u64, u8, u8)> = Vec::new();
        self.ringing.retain(|&(t, k, until)| {
            let on = now < until;
            if !on {
                out.push((t, k, 0));
            }
            on
        });
        self.wait(app, now, b);
        let want = self.want.take();
        if want.map(|w| (w.0, w.1)) != self.held.map(|h| (h.0, h.1)) {
            if let Some((t, k, since)) = self.held.take() {
                // A quick tap is still a note, not a click.
                if now - since < TAP {
                    self.ringing.push((t, k, since + TAP));
                } else {
                    out.push((t, k, 0));
                }
            }
            if let Some((t, k, v)) = want {
                if let Some(i) = self.ringing.iter().position(|r| (r.0, r.1) == (t, k)) {
                    self.ringing.remove(i);
                    out.push((t, k, 0));
                }
                out.push((t, k, v));
                self.held = Some((t, k, now));
            }
        }
        for (t, k, v) in std::mem::take(&mut self.strike) {
            if let Some(i) = self.ringing.iter().position(|r| (r.0, r.1) == (t, k)) {
                self.ringing.remove(i);
                out.push((t, k, 0));
            }
            out.push((t, k, v));
            self.ringing.push((t, k, now + 0.45));
        }
        if let Some(p) = &app.player {
            for &(t, k, v) in &out {
                p.key(TrackId(t), k, v);
            }
        }
        #[cfg(test)]
        self.sent.extend(&out);
        if self.waiting.is_some() || !self.ringing.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(40));
        }
    }
}

/// The recordings a sound plays, if it plays any.
fn recorded(sound: &Sound) -> Option<&str> {
    match sound {
        Sound::Instrument { id, .. } => sampled::folder(id),
        _ => None,
    }
}

/// How far along a recorded sound's recordings are; `None` for other sounds, and until something
/// asks for them.
fn status(sound: &Sound) -> Option<Status> {
    library::status(recorded(sound)?)
}

/// A line for a sound that can't be heard yet, or at all.
fn trouble(sound: &Sound) -> Option<&'static str> {
    match status(sound)? {
        Status::Loading => Some("Loading the recordings…"),
        Status::Missing => Some("This instrument's recordings are missing: reinstall Lyfe Music to bring them back"),
        Status::Ready => None,
    }
}

/// The channel whose sound changed (or that was added) since `before`, when it is just the one.
pub(super) fn changed(before: &[(u64, Sound)], after: &Beat) -> Option<u64> {
    let mut it = after.channels.iter().filter(|c| !before.iter().any(|(id, s)| *id == c.id && *s == c.sound));
    let first = it.next()?.id;
    it.next().is_none().then_some(first)
}

/// Whether an action can give a channel a sound worth hearing at once.
pub(super) fn picks_sound(a: &Action) -> bool {
    match a {
        Action::Edit(label, _) => matches!(*label, "Add Channel" | "Channel Sound"),
        Action::SwapSound(..) | Action::DropOnPlaylist(..) | Action::DropOnPatterns(_) | Action::AddToPattern(..) => true,
        _ => false,
    }
}

/// How hard a key is struck: softly near its top, harder toward its front edge.
fn velocity(at: f32) -> u8 {
    (45.0 + 75.0 * at.clamp(0.0, 1.0)) as u8
}

/// The height [`keyboard`] needs.
pub(super) const HEIGHT: f32 = 104.0;

/// Where the keyboard was drawn last frame (for tests and tools).
#[cfg(test)]
pub(super) fn rect_id() -> egui::Id {
    egui::Id::unique("lyfe-beat-keyboard-rect")
}

/// A keyboard that plays the channel (or, for a drum, one wide pad).
pub(super) fn keyboard(ui: &mut Ui, c: &Channel, view: &mut View) {
    let p = pal();
    let pitched = c.sound.pitched();
    let octave_key = egui::Id::unique(("chan_octave", c.id));
    // Middle C an octave or so in from the left; a bass starts lower.
    let usual = (i32::from(c.sound.note(0)) / 12 - 2).clamp(0, 7);
    let mut octave = ui.ctx().data(|d| d.get_temp::<i32>(octave_key)).unwrap_or(usual);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("TRY IT").small().strong().color(p.dim));
        if let Some(t) = trouble(&c.sound) {
            ui.label(egui::RichText::new(t).small().color(p.accent2));
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        } else {
            let what = if pitched { "Press the keys" } else { "Press the pad" };
            ui.label(egui::RichText::new(format!("{what}, effects included. Lower down plays louder.")).small().color(p.dim));
        }
        if pitched {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add_enabled(octave < 7, egui::Button::new("Higher").small()).on_hover_text("An octave up").clicked() {
                    octave += 1;
                }
                if ui.add_enabled(octave > 0, egui::Button::new("Lower").small()).on_hover_text("An octave down").clicked() {
                    octave -= 1;
                }
            });
        }
    });
    ui.ctx().data_mut(|d| d.insert_temp(octave_key, octave));
    let size = vec2(ui.available_width(), (ui.available_height() - 2.0).clamp(40.0, 74.0));
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    #[cfg(test)]
    ui.ctx().data_mut(|d| d.insert_temp(rect_id(), rect));
    let tapped = resp.clicked();
    let pressed = resp.is_pointer_button_down_on() || tapped;
    let at = ui.ctx().input(|i| i.pointer.interact_pos()).filter(|at| pressed && rect.expand(30.0).contains(*at));
    let painter = ui.painter_at(rect);
    if !pitched {
        let key = c.sound.note(0);
        if let Some(at) = at {
            view.keys.hold(c.track, key, velocity((at.y - rect.top()) / rect.height()));
        }
        let down = view.keys.down(c.track, key);
        let fill = if down {
            p.accent
        } else if resp.hovered() {
            p.card_hi
        } else {
            p.card
        };
        painter.rect_filled(rect, CornerRadius::same(8), fill);
        painter.rect_stroke(rect, CornerRadius::same(8), Stroke::new(1.0, p.line), StrokeKind::Inside);
        painter.text(rect.center(), Align2::CENTER_CENTER, &c.name, crate::theme::bold(15.0), if down { p.on_accent } else { p.text });
        return;
    }
    let board = Board::new(rect, (octave * 12 + 12).clamp(0, 96) as u8);
    if let Some((key, at)) = at.and_then(|at| board.hit(at)) {
        view.keys.hold(c.track, key, velocity(at));
    }
    for i in 0..board.n {
        let (key, r) = (board.white(i), board.white_rect(i).shrink2(vec2(0.75, 0.0)));
        let down = view.keys.down(c.track, key);
        painter.rect_filled(r, CornerRadius { sw: 4, se: 4, ..Default::default() }, if down { p.accent } else { p.key_white });
        painter.rect_stroke(r, CornerRadius { sw: 4, se: 4, ..Default::default() }, Stroke::new(1.0, p.line), StrokeKind::Inside);
        if key.is_multiple_of(12) {
            let at = pos2(r.center().x, r.bottom() - 8.0);
            painter.text(at, Align2::CENTER_CENTER, note_name(key), FontId::proportional(9.0), Color32::from_gray(90));
        }
    }
    for i in (0..board.n).filter(|&i| board.has_black(i)) {
        let down = view.keys.down(c.track, board.white(i) + 1);
        painter.rect_filled(board.black_rect(i), CornerRadius { sw: 3, se: 3, ..Default::default() }, if down { p.accent } else { p.key_black });
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
}

/// White keys across the width, as many as fit, from a C up, with their black keys.
struct Board {
    rect: Rect,
    first: u8,
    n: usize,
    w: f32,
}

impl Board {
    fn new(rect: Rect, first: u8) -> Self {
        let above = (usize::from(127 - first) * 7).div_ceil(12);
        let n = ((rect.width() / 24.0).floor() as usize).clamp(7, 36).min(above);
        Self { rect, first, n, w: rect.width() / n as f32 }
    }

    fn white(&self, i: usize) -> u8 {
        const WHITE: [usize; 7] = [0, 2, 4, 5, 7, 9, 11];
        (usize::from(self.first) + 12 * (i / 7) + WHITE[i % 7]).min(127) as u8
    }

    fn white_rect(&self, i: usize) -> Rect {
        Rect::from_min_size(pos2(self.rect.left() + i as f32 * self.w, self.rect.top()), vec2(self.w, self.rect.height()))
    }

    fn has_black(&self, i: usize) -> bool {
        i + 1 < self.n && self.white(i) < 127 && is_black(self.white(i) + 1)
    }

    /// The black key to the right of white key `i`.
    fn black_rect(&self, i: usize) -> Rect {
        let x = self.rect.left() + (i as f32 + 0.68) * self.w;
        Rect::from_min_size(pos2(x, self.rect.top()), vec2(0.64 * self.w, 0.6 * self.rect.height()))
    }

    /// The key at a point, and how far down it the point is (0 to 1).
    fn hit(&self, at: egui::Pos2) -> Option<(u8, f32)> {
        let r = self.rect;
        let at = pos2(at.x.clamp(r.left(), r.right() - 0.5), at.y.clamp(r.top(), r.bottom()));
        let black = (0..self.n).find(|&i| self.has_black(i) && self.black_rect(i).contains(at)).map(|i| (self.white(i) + 1, self.black_rect(i)));
        let (key, r) = black.or_else(|| (0..self.n).find(|&i| at.x < self.white_rect(i).right()).map(|i| (self.white(i), self.white_rect(i))))?;
        Some((key, (at.y - r.top()) / r.height()))
    }
}
