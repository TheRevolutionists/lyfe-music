use super::*;
use crate::Services;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

fn harness() -> Harness<'static, SoundApp> {
    let mut app = SoundApp::new(soundcraft_engine::Engine::default(), None, Services::default());
    app.ui.window = MainWindow::Beat;
    let mut h = Harness::builder()
        .with_size(vec2(1600.0, 1000.0))
        .with_step_dt(1.0 / 60.0)
        .with_context_setup(crate::framework::install_headless)
        .build_ui_state(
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

fn harness_sized(width: f32) -> Harness<'static, SoundApp> {
    let mut app = SoundApp::new(soundcraft_engine::Engine::default(), None, Services::default());
    app.ui.window = MainWindow::Beat;
    let mut h = Harness::builder()
        .with_size(vec2(width, 1000.0))
        .with_step_dt(1.0 / 60.0)
        .with_context_setup(crate::framework::install_headless)
        .build_ui_state(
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

fn view(h: &Harness<'_, SoundApp>) -> View {
    h.ctx.data(|d| d.get_temp::<View>(view_id())).expect("view stored")
}

#[test]
fn the_browser_opens_by_itself_only_on_a_wide_window() {
    assert!(view(&harness_sized(1600.0)).hide_browser, "a narrow window keeps the playlist wide");
    let h = harness_sized(1920.0);
    assert!(!view(&h).hide_browser, "a wide window shows the browser");
    // The playlist is still drawn beside it.
    assert!(playlist(&h).width() > 100.0);
}

#[test]
fn the_theme_menu_switches_to_the_lyfe_palette_and_back() {
    let mut h = harness();
    apply(h.state_mut(), vec![Action::Theme(crate::theme::ThemeMode::Lyfe)]);
    h.run_steps(2);
    assert_eq!(h.state().ui.theme, crate::theme::ThemeMode::Lyfe);
    assert_eq!(crate::theme::palette(), crate::theme::Palette::Lyfe);
    assert_eq!(pal().bg, LYFE.bg);
    assert_eq!(crate::theme::Tokens::current().panel_bg, crate::theme::Tokens::LYFE.panel_bg);
    apply(h.state_mut(), vec![Action::Theme(crate::theme::ThemeMode::Light)]);
    h.run_steps(2);
    assert_eq!(pal().bg, LIGHT.bg);
    apply(h.state_mut(), vec![Action::Theme(crate::theme::ThemeMode::Dark)]);
    h.run_steps(2);
    assert_eq!(pal().bg, DARK.bg);
}

#[test]
fn every_palette_keeps_text_readable() {
    fn lum(c: Color32) -> f64 {
        let lin = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
    }
    let contrast = |a: Color32, b: Color32| {
        let (a, b) = (lum(a), lum(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    };
    for (name, p) in [("dark", DARK), ("light", LIGHT), ("lyfe", LYFE)] {
        for (surface, fill) in [("bg", p.bg), ("panel", p.panel), ("card", p.card), ("card_hi", p.card_hi)] {
            let r = contrast(p.text, fill);
            assert!(r >= 7.0, "{name}: text on {surface} is {r:.2}:1");
            let r = contrast(p.dim, fill);
            assert!(r >= 3.0, "{name}: dim text on {surface} is {r:.2}:1");
        }
    }
}

#[test]
fn adding_an_instrument_from_the_browser_adds_a_channel() {
    let mut h = harness();
    let before = beat(&h).channels.len();
    apply(h.state_mut(), vec![Action::Edit("Add Channel", Box::new(|b| add_channel(b, "808 Bass", Sound::Bass808)))]);
    h.run_steps(2);
    let b = beat(&h);
    assert_eq!(b.channels.len(), before + 1);
    assert!(b.channels.iter().any(|c| c.name.starts_with("808 Bass") && matches!(c.sound, Sound::Bass808)));
}

#[test]
fn the_piano_toggle_opens_the_piano_roll_of_a_pitched_channel() {
    let mut h = harness();
    let at = h.get_by_label("Piano").rect().center();
    press(&mut h, at, egui::PointerButton::Primary);
    let v = view(&h);
    let b = beat(&h);
    let id = v.piano.expect("the piano roll is open");
    assert!(b.channel(id).is_some_and(|c| c.sound.pitched()));
    press(&mut h, at, egui::PointerButton::Primary);
    assert!(view(&h).piano.is_none(), "a second click closes it");
}

#[test]
fn the_piano_roll_docks_under_the_playlist_instead_of_covering_the_window() {
    let mut h = harness();
    let at = h.get_by_label("Piano").rect().center();
    press(&mut h, at, egui::PointerButton::Primary);
    h.run_steps(3);
    assert!(view(&h).piano.is_some());
    let roll = h.ctx.data(|d| d.get_temp::<Rect>(piano_rect_id())).expect("piano roll drawn");
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 1000.0));
    // Docked: inside the window, below the playlist, and nowhere near covering everything.
    assert!(screen.contains_rect(roll), "{roll:?}");
    assert!(roll.top() > playlist(&h).top() + 60.0, "{roll:?}");
    assert!(roll.area() < screen.area() * 0.5, "{roll:?}");
    // The rack stays on screen next to it.
    assert!(!view(&h).hide_rack);
}

#[test]
fn the_beat_window_has_pattern_daw_menus() {
    let h = harness();
    for menu in ["File", "Edit", "Add", "View", "Options", "Help"] {
        assert!(h.query_by_label(menu).is_some(), "no {menu} menu");
    }
    assert!(h.query_by_label("AudioSuite").is_none(), "the Studio menus stay in the Studio window");
}

#[test]
fn the_new_instruments_join_the_rack() {
    let mut h = harness();
    let before = beat(&h).channels.len();
    let families = instrument_families();
    let recorded: Vec<(&str, &str)> = families.iter().flat_map(|(_, items)| items.iter().copied()).collect();
    assert!(recorded.len() >= 30, "every recorded instrument is offered, not only a few");
    for &(name, id) in &recorded {
        apply(
            h.state_mut(),
            vec![Action::Edit("Add Channel", Box::new(move |b| add_channel(b, name, Sound::Instrument { id: id.to_string(), note: None })))],
        );
    }
    apply(
        h.state_mut(),
        vec![Action::Edit("Add Channel", Box::new(|b| add_channel(b, "Acoustic Snare", Sound::Instrument { id: KIT.to_string(), note: Some(38) })))],
    );
    h.run_steps(2);
    let b = beat(&h);
    assert_eq!(b.channels.len(), before + recorded.len() + 1);
    for name in ["Grand Piano", "Lofi Piano", "Violin", "Cello Section", "Trumpet", "Tenor Sax", "Marimba"] {
        let c = b.channels.iter().find(|c| c.name == name).unwrap_or_else(|| panic!("{name}"));
        assert!(c.sound.pitched() && c.sound.plugin().starts_with("lyfe_inst_"), "{name} plays its recorded instrument");
    }
    let snare = b.channels.iter().find(|c| c.name == "Acoustic Snare").unwrap();
    assert!(!snare.sound.pitched() && snare.sound.note(5) == 38, "a drum-kit piece always plays its own note");
}

#[test]
fn the_browser_lists_the_recorded_instruments_by_name() {
    let h = harness_sized(1920.0);
    for name in ["Grand Piano", "Lofi Piano", "Upright Piano", "Violin Section", "French Horn", "Flute", "Vibraphone", "Acoustic Kick"] {
        assert!(h.query_by_label(name).is_some(), "{name} is in the browser");
    }
}
