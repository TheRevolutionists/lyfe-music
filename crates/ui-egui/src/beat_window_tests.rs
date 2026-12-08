use super::*;
use crate::Services;
use egui_kittest::Harness;

fn harness() -> Harness<'static, SoundApp> {
    let mut app = SoundApp::new(soundcraft_engine::Engine::default(), None, Services::default());
    app.ui.window = MainWindow::Beat;
    let mut h = Harness::builder().with_size(vec2(1600.0, 1000.0)).with_step_dt(1.0 / 60.0).with_context_setup(crate::framework::install_headless).build_ui_state(
        |ui, app: &mut SoundApp| {
            let ctx = ui.ctx().clone();
            app.logic(&ctx);
            app.ui(ui);
        },
        app,
    );
    h.run_steps(4);
    h
}

fn press(h: &mut Harness<'_, SoundApp>, at: Pos2, button: egui::PointerButton) {
    h.hover_at(at);
    h.step();
    h.event(egui::Event::PointerButton { pos: at, button, pressed: true, modifiers: egui::Modifiers::NONE });
    h.step();
    h.event(egui::Event::PointerButton { pos: at, button, pressed: false, modifiers: egui::Modifiers::NONE });
    h.run_steps(3);
}

fn beat(h: &Harness<'_, SoundApp>) -> Beat {
    beat::load(h.state().engine.session()).expect("the Beat window starts a beat")
}

fn playlist(h: &Harness<'_, SoundApp>) -> Rect {
    h.ctx.data(|d| d.get_temp::<Rect>(playlist_rect_id())).expect("playlist drawn")
}

#[test]
fn a_new_project_opens_with_a_starter_beat() {
    let h = harness();
    let b = beat(&h);
    assert_eq!(b.channels.len(), 6);
    assert_eq!(b.placements.len(), 2);
    assert!(!h.state().engine.is_dirty(), "the starter beat is not an unsaved change");
}

#[test]
fn clicking_the_playlist_places_the_current_pattern() {
    let mut h = harness();
    let r = playlist(&h);
    let at = r.min + vec2(LANE_HEAD_W + 3.5 * 96.0, RULER_H + 1.5 * LANE_H);
    press(&mut h, at, egui::PointerButton::Primary);
    let b = beat(&h);
    assert!(b.placements.iter().any(|p| p.lane == 1 && p.bar == 3), "{:?}", b.placements);
    assert!(b.song_mode, "placing a clip switches to Song mode");
}

#[test]
fn right_clicking_a_clip_removes_it() {
    let mut h = harness();
    let r = playlist(&h);
    let at = r.min + vec2(LANE_HEAD_W + 1.5 * 96.0, RULER_H + 0.5 * LANE_H);
    press(&mut h, at, egui::PointerButton::Secondary);
    assert_eq!(beat(&h).placements.len(), 1);
    assert!(h.state().engine.can_undo());
}

fn drag(h: &mut Harness<'_, SoundApp>, from: Pos2, to: Pos2, modifiers: egui::Modifiers) {
    // Held keys live in the input state, not only on the button events.
    h.event(egui::Event::ModifiersChanged(modifiers));
    h.hover_at(from);
    h.step();
    h.event(egui::Event::PointerButton { pos: from, button: egui::PointerButton::Primary, pressed: true, modifiers });
    h.step();
    for k in 1..=6 {
        h.event(egui::Event::PointerMoved(from + (to - from) * (k as f32 / 6.0)));
        h.step();
    }
    h.event(egui::Event::PointerButton { pos: to, button: egui::PointerButton::Primary, pressed: false, modifiers });
    h.run_steps(3);
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.step();
}

#[test]
fn dragging_a_clip_moves_it_and_ctrl_dragging_copies_it() {
    let mut h = harness();
    let r = playlist(&h);
    let first = r.min + vec2(LANE_HEAD_W + 0.5 * 96.0, RULER_H + 0.5 * LANE_H);
    drag(&mut h, first, first + vec2(4.0 * 96.0, 2.0 * LANE_H), egui::Modifiers::NONE);
    let b = beat(&h);
    assert!(b.placements.iter().any(|p| p.lane == 2 && p.bar == 4), "{:?}", b.placements);
    assert_eq!(b.placements.len(), 2);
    let second = r.min + vec2(LANE_HEAD_W + 1.5 * 96.0, RULER_H + 0.5 * LANE_H);
    drag(&mut h, second, second + vec2(6.0 * 96.0, 3.0 * LANE_H), egui::Modifiers::COMMAND);
    let b = beat(&h);
    assert_eq!(b.placements.len(), 3, "{:?}", b.placements);
    assert!(b.placements.iter().any(|p| p.lane == 0 && p.bar == 1), "the original stays");
    assert!(b.placements.iter().any(|p| p.lane == 3 && p.bar == 7), "{:?}", b.placements);
}

#[test]
fn export_selects_the_whole_song_and_opens_the_bounce_dialog() {
    let mut h = harness();
    apply(h.state_mut(), vec![Action::Export]);
    h.run_steps(2);
    let app = h.state();
    let b = beat(&h);
    assert!(b.song_mode);
    let want = beat::bar_range(app.engine.session(), 0, b.song_bars() + 1);
    assert_eq!(app.engine.session().edit.selection, want);
    assert!(app.dialogs.open.is_some(), "the Bounce dialog is open");
}

#[test]
fn a_template_replaces_the_beat_and_sets_the_tempo() {
    let mut h = harness();
    let old: Vec<u64> = beat(&h).channels.iter().filter_map(|c| c.track).collect();
    apply(h.state_mut(), vec![Action::Template("House")]);
    h.run_steps(2);
    let s = h.state().engine.session();
    assert!((s.tempo.tempo_at_tick(0) - 124.0).abs() < 1e-6);
    assert!(old.iter().all(|t| s.track(TrackId(*t)).is_none()), "the old channel tracks are gone");
    assert_eq!(beat(&h).song_bars(), 8);
    // And Undo brings the old beat back.
    assert!(h.state_mut().engine.undo());
    assert!(old.iter().all(|t| h.state().engine.session().track(TrackId(*t)).is_some()));
}
