use super::*;
use crate::MainWindow;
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

/// Closes the channel rack window, which opens over the playlist at start.
fn close_rack(h: &mut Harness<'_, SoundApp>) {
    h.ctx.data_mut(|d| {
        let mut v: View = d.get_temp(view_id()).expect("view stored");
        v.hide_rack = true;
        d.insert_temp(view_id(), v);
    });
    h.run_steps(2);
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
    close_rack(&mut h);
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
    close_rack(&mut h);
    let r = playlist(&h);
    let at = r.min + vec2(LANE_HEAD_W + 1.5 * 96.0, RULER_H + 0.5 * LANE_H);
    press(&mut h, at, egui::PointerButton::Secondary);
    assert_eq!(beat(&h).placements.len(), 1);
    assert!(h.state().engine.can_undo());
}

#[test]
fn clicking_a_clip_selects_it_without_popping_up_the_rack() {
    let mut h = harness();
    assert!(!view(&h).hide_rack, "the channel rack is open at start");
    assert!(view(&h).piano.is_none() && !view(&h).show_mixer);
    close_rack(&mut h);
    let r = playlist(&h);
    // The starter beat has a clip at bar 1 on Track 1.
    press(&mut h, r.min + vec2(LANE_HEAD_W + 0.5 * 96.0, RULER_H + 0.5 * LANE_H), egui::PointerButton::Primary);
    assert!(view(&h).hide_rack, "only the Rack button (or F6) opens the channel rack");
    assert_eq!(beat(&h).placements.len(), 2, "clicking a clip doesn't place another one");
}

#[test]
fn dropping_a_sound_on_the_playlist_gives_it_a_pattern_there() {
    let mut h = harness();
    close_rack(&mut h);
    let channels = beat(&h).channels.len();
    let patterns = beat(&h).patterns.len();
    apply(h.state_mut(), vec![Action::DropOnPlaylist(BrowserItem::Sound("Clap".into(), Sound::Drum { note: 39 }), 2, 3)]);
    h.run_steps(2);
    let b = beat(&h);
    assert_eq!(b.channels.len(), channels + 1);
    assert_eq!(b.patterns.len(), patterns + 1);
    let p = b.pattern(b.current).unwrap();
    assert!(p.name.starts_with("Clap"), "the pattern is named after the sound");
    let cid = b.channels.last().unwrap().id;
    assert!(p.step(cid, 0).on, "a one-shot plays once at the pattern's start");
    assert!(b.placements.iter().any(|pl| pl.pattern == p.id && pl.lane == 2 && pl.bar == 3), "placed where it was dropped");
    assert!(view(&h).piano.is_none(), "a drum doesn't open the piano roll");
    // An instrument opens its piano roll, ready for notes.
    apply(h.state_mut(), vec![Action::DropOnPlaylist(BrowserItem::Sound("Synth".into(), Sound::Synth { root: 48 }), 3, 0)]);
    h.run_steps(2);
    let cid = beat(&h).channels.last().unwrap().id;
    assert_eq!(view(&h).piano, Some(cid));
    assert!(h.state().engine.can_undo());
}

#[test]
fn dragging_from_the_browser_onto_the_playlist_places_it() {
    let mut h = harness_sized(1900.0);
    close_rack(&mut h);
    let row = h.get_by_label("Clap").rect();
    let target = playlist(&h).min + vec2(LANE_HEAD_W + 4.5 * 96.0, RULER_H + 3.5 * LANE_H);
    drag(&mut h, row.center(), target, egui::Modifiers::NONE);
    let b = beat(&h);
    assert!(b.placements.iter().any(|pl| pl.lane == 3 && pl.bar == 4), "a clip landed at bar 5, track 4");
}

#[test]
fn double_clicking_a_clip_opens_the_piano_roll() {
    let mut h = harness();
    close_rack(&mut h);
    let at = playlist(&h).min + vec2(LANE_HEAD_W + 0.5 * 96.0, RULER_H + 0.5 * LANE_H);
    h.hover_at(at);
    h.step();
    for _ in 0..2 {
        h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE });
        h.step();
        h.event(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE });
        h.step();
    }
    h.run_steps(3);
    let id = view(&h).piano.expect("the piano roll opened");
    assert!(beat(&h).channel(id).is_some_and(|c| c.sound.pitched()));
}

#[test]
fn the_f_keys_open_and_close_the_panels() {
    let mut h = harness();
    for (key, check) in [
        (egui::Key::F9, (|v: &View| v.show_mixer) as fn(&View) -> bool),
        (egui::Key::F7, |v: &View| v.piano.is_some()),
        (egui::Key::F6, |v: &View| v.hide_rack),
        (egui::Key::F8, |v: &View| !v.hide_browser),
    ] {
        let before = check(&view(&h));
        h.key_press(key);
        h.run_steps(2);
        assert_ne!(check(&view(&h)), before, "{key:?} toggles its panel");
    }
    // F5 goes back to the playlist alone.
    h.key_press(egui::Key::F5);
    h.run_steps(2);
    let v = view(&h);
    assert!(v.hide_rack && v.piano.is_none() && !v.show_mixer);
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
    close_rack(&mut h);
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
    for (name, p) in [("dark", DARK), ("light", LIGHT), ("lyfe", LYFE), ("lyfe dark", LYFE_DARK)] {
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

/// Opens the piano roll on the first pitched channel with one note at the pattern's start.
fn piano_with_a_note(h: &mut Harness<'_, SoundApp>, vel: u8) -> u64 {
    close_rack(h);
    let b = beat(h);
    let (pattern, bass) = (b.current, b.channels.iter().find(|c| c.sound.pitched()).unwrap().id);
    apply(
        h.state_mut(),
        vec![Action::Edit(
            "Note",
            Box::new(move |b| {
                b.add_note(pattern, bass, PNote { start: 0, len: 480, key: 60, vel, slide: false });
            }),
        )],
    );
    h.ctx.data_mut(|d| {
        let mut v: View = d.get_temp(view_id()).unwrap();
        v.piano = Some(bass);
        d.insert_temp(view_id(), v);
    });
    h.run_steps(4);
    bass
}

#[test]
fn the_velocity_lane_sets_how_hard_a_note_plays() {
    let mut h = harness();
    let bass = piano_with_a_note(&mut h, 40);
    let lane = h.ctx.data(|d| d.get_temp::<Rect>(velocity_rect_id())).expect("velocity lane drawn");
    // The note starts at the grid's left edge: click its stem near the top.
    press(&mut h, pos2(lane.left() + PR_KEYS_W + 6.0, lane.top() + 12.0), egui::PointerButton::Primary);
    let b = beat(&h);
    let vel = b.pattern(b.current).unwrap().notes[&bass][0].vel;
    assert!(vel > 110, "velocity is now {vel}");
    assert!(h.state().engine.can_undo(), "the change can be undone");
}

#[test]
fn the_piano_roll_names_the_chord_a_click_will_place() {
    assert_eq!(chord_keys(60, 2), vec![60, 63, 67], "minor: root, +3, +7");
    assert_eq!(chord_keys(60, 5), vec![60, 67, 72], "power chord: root, fifth, octave");
    assert_eq!(note_name(63), "D#4");
    let mut h = harness();
    piano_with_a_note(&mut h, 100);
    h.ctx.data_mut(|d| {
        let mut v: View = d.get_temp(view_id()).unwrap();
        v.chord = 1;
        v.scale = (0, 1);
        d.insert_temp(view_id(), v);
    });
    h.run_steps(3);
    assert!(h.query_by_label_contains("C major: C · D · E · F · G · A · B").is_some(), "the scale's notes are spelled out");
    assert!(h.query_by_label_contains("C4 · E4 · G4").is_some(), "the chord's notes are named");
    // The instrument can be switched from the piano roll itself.
    assert!(h.query_by_label("Instrument").is_some());
}

#[test]
fn renaming_a_pattern_finishes_when_you_click_elsewhere() {
    let mut h = harness();
    close_rack(&mut h);
    let id = beat(&h).current;
    h.ctx.data_mut(|d| {
        let mut v: View = d.get_temp(view_id()).unwrap();
        v.rename_pattern = Some((id, "Drums".into()));
        d.insert_temp(view_id(), v);
    });
    h.run_steps(3);
    // A click out in the playlist's empty lanes.
    let r = playlist(&h);
    press(&mut h, r.min + vec2(LANE_HEAD_W + 20.5 * 96.0, RULER_H + 10.5 * LANE_H), egui::PointerButton::Primary);
    assert!(view(&h).rename_pattern.is_none(), "the name field doesn't get stuck");
    assert_eq!(beat(&h).pattern(id).unwrap().name, "Drums");
}

#[test]
fn ctrl_a_selects_every_note_and_delete_removes_them() {
    let mut h = harness();
    let bass = piano_with_a_note(&mut h, 100);
    let pattern = beat(&h).current;
    apply(
        h.state_mut(),
        vec![Action::Edit(
            "Note",
            Box::new(move |b| {
                b.add_note(pattern, bass, PNote { start: 960, len: 480, key: 64, vel: 100, slide: false });
            }),
        )],
    );
    h.run_steps(2);
    h.event(egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND });
    h.run_steps(2);
    assert_eq!(view(&h).pr_sel.len(), 2, "Ctrl+A selects both notes");
    h.event(egui::Event::Key { key: egui::Key::Delete, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE });
    h.run_steps(2);
    let b = beat(&h);
    assert!(b.pattern(pattern).unwrap().notes.get(&bass).is_none_or(Vec::is_empty), "Delete removes the selection");
}

#[test]
fn moving_a_selection_moves_every_note_the_same_way() {
    let a = PNote { start: 0, len: 240, key: 60, vel: 100, slide: false };
    let moved = PNote { start: 480, key: 62, ..a };
    let d = note_delta(a, moved);
    let b = PNote { start: 960, len: 240, key: 67, vel: 90, slide: false };
    assert_eq!(shift_note(b, d), PNote { start: 1440, key: 69, ..b });
    assert_eq!(shift_note(PNote { key: 127, ..b }, d).key, 127, "kept on the keyboard");
}

#[test]
fn ctrl_wheel_zooms_the_playlist() {
    let mut h = harness();
    close_rack(&mut h);
    let before = view(&h).bar_px;
    let at = playlist(&h).min + vec2(LANE_HEAD_W + 300.0, RULER_H + 200.0);
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::COMMAND));
    h.hover_at(at);
    h.step();
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: vec2(0.0, 3.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: egui::Modifiers::COMMAND,
    });
    h.run_steps(4);
    assert!(view(&h).bar_px > before, "zoomed in from {before} to {}", view(&h).bar_px);
}

#[test]
fn dropping_a_sound_on_a_channel_swaps_it_and_keeps_its_notes() {
    let mut h = harness();
    let bass = piano_with_a_note(&mut h, 100);
    let pattern = beat(&h).current;
    apply(
        h.state_mut(),
        vec![Action::SwapSound(bass, BrowserItem::Sound("Grand Piano".into(), Sound::Instrument { id: "lyfe_inst_grand_piano".into(), note: None }))],
    );
    h.run_steps(2);
    let b = beat(&h);
    let c = b.channel(bass).unwrap();
    assert_eq!(c.name, "Grand Piano");
    assert!(matches!(c.sound, Sound::Instrument { .. }));
    assert_eq!(b.pattern(pattern).unwrap().notes[&bass].len(), 1, "the melody stays");
    assert!(h.state().engine.can_undo());
}

#[test]
fn the_playhead_can_go_anywhere_in_the_song() {
    let h = harness();
    let s = h.state().engine.session();
    assert_eq!(beat::tick_position(s, i64::from(beat::BAR_TICKS) * 3), beat::bar_range(s, 3, 1).start);
    let half = beat::tick_position(s, i64::from(beat::BAR_TICKS) * 3 + i64::from(beat::BAR_TICKS) / 2);
    let bar = beat::bar_range(s, 3, 1);
    assert_eq!(half, bar.start + (bar.end - bar.start) / 2, "half way through bar 4");
}

#[test]
fn clicking_the_ruler_moves_where_play_starts() {
    let mut h = harness();
    h.run_steps(2);
    let rect: Rect = h.ctx.data(|d| d.get_temp(playlist_rect_id())).unwrap();
    let view: View = h.ctx.data(|d| d.get_temp(view_id())).unwrap();
    // Click the ruler half way into bar 3.
    let at = pos2(rect.left() + LANE_HEAD_W + 2.5 * view.bar_px, rect.top() + RULER_H / 2.0);
    press(&mut h, at, egui::PointerButton::Primary);
    let bar3 = beat::bar_range(h.state().engine.session(), 2, 1).start;
    let half = beat::tick_position(h.state().engine.session(), i64::from(beat::BAR_TICKS) * 5 / 2);
    assert_eq!(h.state().engine.transport.position, half, "the playhead moved (bar 3 starts at {bar3})");
    assert_eq!(h.state().engine.session().edit.selection.start, half, "and Play starts there");
    assert!(beat(&h).song_mode);
}

/// Renders the window to PNGs in `LYFE_SHOTS` (a folder) for a look at the design, in every
/// theme and with the piano roll open:
/// `LYFE_SHOTS=dir cargo test -p soundcraft-ui-egui --lib beat_window::tests::shots -- --ignored`
#[test]
#[ignore = "writes screenshots; run by hand"]
fn shots() {
    let Some(dir) = std::env::var_os("LYFE_SHOTS").map(std::path::PathBuf::from) else { return };
    std::fs::create_dir_all(&dir).unwrap();
    let _palette = crate::theme::lock_test_palette();
    let mut h = harness_sized(1600.0);
    h.set_size(vec2(1600.0, 900.0));
    for mode in crate::theme::ThemeMode::ALL {
        apply(h.state_mut(), vec![Action::Theme(mode)]);
        h.run_steps(4);
        h.render().unwrap().save(dir.join(format!("beat-{}.png", mode.id()))).unwrap();
    }
    apply(h.state_mut(), vec![Action::Theme(crate::theme::ThemeMode::Dark)]);
    let b = beat(&h);
    let bass = b.channels.iter().find(|c| c.sound.pitched()).unwrap().id;
    let pattern = b.current;
    apply(
        h.state_mut(),
        vec![Action::Edit(
            "Notes",
            Box::new(move |b| {
                let notes = (0..8u8).map(|i| PNote {
                    start: u32::from(i) * 480,
                    len: 480,
                    key: 51 + [0, 2, 3, 5, 7, 8, 10, 12][usize::from(i)],
                    vel: 100,
                    slide: false,
                });
                if let Some(p) = b.pattern_mut(pattern) {
                    p.notes.insert(bass, notes.collect());
                }
            }),
        )],
    );
    h.ctx.data_mut(|d| {
        let mut v: View = d.get_temp(view_id()).unwrap();
        v.piano = Some(bass);
        v.hide_rack = true;
        v.scale = (3, 2);
        v.chord = 2;
        d.insert_temp(view_id(), v);
    });
    h.run_steps(4);
    let area = h.ctx.data(|d| d.get_temp::<Rect>(piano_rect_id())).unwrap();
    h.hover_at(area.center() + vec2(120.0, 40.0));
    h.run_steps(4);
    h.render().unwrap().save(dir.join("beat-piano.png")).unwrap();
    for (width, id) in [(1600.0, "lyfe_inst_grand_piano"), (1280.0, "lyfe_inst_electric_guitar")] {
        let (mut h, _, t) = instrument_settings(width, id);
        apply(h.state_mut(), vec![Action::Fx(t, FxChange::On(&fx::QUICK_FX[5])), Action::Fx(t, FxChange::On(&fx::QUICK_FX[0])), Action::EndStroke]);
        h.run_steps(6);
        h.render().unwrap().save(dir.join(format!("beat-settings-{width}.png"))).unwrap();
    }
}

#[test]
fn ctrl_dragging_a_box_selects_the_notes_in_it_without_drawing() {
    let mut h = harness();
    let bass = piano_with_a_note(&mut h, 100);
    let lane = h.ctx.data(|d| d.get_temp::<Rect>(velocity_rect_id())).expect("velocity lane drawn");
    let area = h.ctx.data(|d| d.get_temp::<Rect>(piano_rect_id())).expect("piano roll drawn");
    let from = pos2(lane.left() + PR_KEYS_W + 300.0, lane.top() - 40.0);
    let to = pos2(lane.left() + PR_KEYS_W + 1.0, area.top() + 120.0);
    drag(&mut h, from, to, egui::Modifiers::COMMAND);
    assert_eq!(view(&h).pr_sel, vec![0], "the box picks out the note");
    let b = beat(&h);
    assert_eq!(b.pattern(b.current).unwrap().notes[&bass].len(), 1, "Ctrl+drag draws nothing");
}

#[test]
fn scales_snap_drawn_notes_to_the_nearest_key_in_them() {
    assert_eq!(scale_name((9, 2)), "A minor");
    assert_eq!(scale_name((6, 7)), "F# blues");
    assert_eq!(snap_to_scale(61, (0, 1)), 60, "C# isn't in C major: down to C");
    assert_eq!(snap_to_scale(66, (0, 6)), 65, "F# in C minor pentatonic: F and G are as near; the lower wins");
    assert_eq!(snap_to_scale(61, (0, 0)), 61, "no scale, no snapping");
    assert!(SCALES.len() > 25 && SCALES.iter().all(|(_, s)| s.first().is_none_or(|f| *f == 0)));
}

#[test]
fn the_piano_roll_full_screen_choice_is_remembered() {
    let mut h = harness();
    piano_with_a_note(&mut h, 100);
    let floating = h.ctx.data(|d| d.get_temp::<Rect>(piano_rect_id())).unwrap();
    h.get_by_label("Full screen").click();
    h.run_steps(4);
    assert!(h.state().ui.piano_full, "the choice is kept in the settings");
    let full = h.ctx.data(|d| d.get_temp::<Rect>(piano_rect_id())).unwrap();
    assert!(full.width() > floating.width() + 150.0 && full.height() > floating.height() + 100.0, "{floating:?} -> {full:?}");
    // Closing and opening it again keeps it full screen.
    h.ctx.data_mut(|d| {
        let mut v: View = d.get_temp(view_id()).unwrap();
        let open = v.piano.take();
        d.insert_temp(view_id(), v);
        let _ = open;
    });
    h.run_steps(2);
    piano_with_a_note(&mut h, 100);
    assert_eq!(h.ctx.data(|d| d.get_temp::<Rect>(piano_rect_id())).unwrap(), full);
    h.get_by_label("Exit full screen").click();
    h.run_steps(3);
    assert!(!h.state().ui.piano_full);
}

#[test]
fn a_channel_opens_its_settings_with_the_instruments_controls() {
    let mut h = harness();
    close_rack(&mut h);
    let b = beat(&h);
    let synth = b.channels.iter().find(|c| matches!(c.sound, Sound::Synth { .. })).unwrap().clone();
    h.ctx.data_mut(|d| {
        let mut v: View = d.get_temp(view_id()).unwrap();
        v.settings = Some(synth.id);
        d.insert_temp(view_id(), v);
    });
    h.run_steps(3);
    assert!(h.query_by_label("CHANNEL").is_some(), "volume and pan");
    assert!(h.query_by_label("AMP").is_some() && h.query_by_label("FILTER").is_some(), "the synth's envelopes, in sections");
    assert!(h.query_by_label("REVERB").is_some(), "quick effects");
    // Switching on the reverb puts it in a free effect slot; the light switches it off again.
    let t = TrackId(synth.track.unwrap());
    apply(h.state_mut(), vec![Action::Fx(t, FxChange::Add(0, "room_reverb"))]);
    apply(h.state_mut(), vec![Action::Fx(t, FxChange::Param(0, "mix".into(), 60.0)), Action::EndStroke]);
    apply(h.state_mut(), vec![Action::Fx(t, FxChange::Inst("cutoff".into(), 800.0)), Action::EndStroke]);
    let tr = h.state().engine.session().track(t).unwrap().clone();
    let slot = tr.mixer.inserts[0].as_ref().expect("reverb in slot 1");
    assert_eq!((slot.plugin.as_str(), slot.params["mix"]), ("room_reverb", 60.0));
    assert_eq!(tr.instrument.unwrap().params["cutoff"], 800.0);
    apply(h.state_mut(), vec![Action::Fx(t, FxChange::Bypass(0, true))]);
    assert!(h.state().engine.session().track(t).unwrap().mixer.inserts[0].as_ref().unwrap().bypass);
    assert!(h.state().engine.can_undo());
}

#[test]
fn the_mixer_shows_the_master_first_and_the_selected_tracks_effect_slots() {
    let mut h = harness();
    close_rack(&mut h);
    h.ctx.data_mut(|d| {
        let mut v: View = d.get_temp(view_id()).unwrap();
        v.show_mixer = true;
        d.insert_temp(view_id(), v);
    });
    h.run_steps(3);
    assert!(h.query_by_label("Mixer \u{00B7} Master").is_some(), "the Master is selected first");
    assert!(h.query_by_label("Slot 1").is_some() && h.query_by_label("Slot 2").is_some(), "empty effect slots, ready to fill");
}

#[test]
fn a_midi_file_becomes_a_pattern_where_it_was_dropped() {
    let dir = std::env::temp_dir().join(format!("lyfe-midi-drop-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Riff.mid");
    // One track at 96 ticks a quarter: C4 then E4, a quarter each.
    let track: Vec<u8> = vec![0x00, 0x90, 60, 100, 0x60, 0x80, 60, 64, 0x00, 0x90, 64, 90, 0x60, 0x80, 64, 64, 0x00, 0xFF, 0x2F, 0x00];
    let mut smf = b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk".to_vec();
    smf.extend_from_slice(&(track.len() as u32).to_be_bytes());
    smf.extend(track);
    std::fs::write(&path, smf).unwrap();
    let mut h = harness();
    let before = beat(&h).patterns.len();
    import_midi(h.state_mut(), path.to_str().unwrap(), Some((3, 4)));
    let b = beat(&h);
    assert_eq!(b.patterns.len(), before + 1);
    let p = b.patterns.last().unwrap();
    assert_eq!(p.name, "Riff");
    assert!(b.placements.iter().any(|pl| pl.pattern == p.id && pl.lane == 3 && pl.bar == 4));
    let notes: Vec<(u32, u8)> = p.notes.values().flatten().map(|n| (n.start, n.key)).collect();
    assert_eq!(notes, [(0, 60), (960, 64)]);
    assert_eq!(drop_kind(std::path::Path::new("x.flp")), Some(DropKind::FlStudio));
    assert_eq!(drop_kind(std::path::Path::new("x.MID")), Some(DropKind::Midi));
    assert_eq!(drop_kind(std::path::Path::new("x.wav")), Some(DropKind::Audio));
    assert_eq!(drop_kind(std::path::Path::new("x.scraft")), None, "projects are left for the window to open");
    let _ = std::fs::remove_dir_all(dir);
}

/// Opens the settings of the channel `pick` chooses in a window `width` wide.
fn settings_rect(width: f32, pick: impl Fn(&Channel) -> bool) -> (Harness<'static, SoundApp>, Rect) {
    let mut h = harness_sized(width);
    close_rack(&mut h);
    let id = beat(&h).channels.iter().find(|c| pick(c)).unwrap().id;
    h.ctx.data_mut(|d| {
        let mut v: View = d.get_temp(view_id()).unwrap();
        v.settings = Some(id);
        d.insert_temp(view_id(), v);
    });
    h.run_steps(6);
    let r = h.ctx.memory(|m| m.area_rect(egui::Id::unique("beat_channel_settings"))).expect("settings window shown");
    (h, r)
}

#[test]
fn channel_settings_fit_in_the_window_at_any_size() {
    for width in [1000.0, 1280.0, 1600.0, 1920.0] {
        for drum in [true, false] {
            let (h, r) = settings_rect(width, |c| matches!(c.sound, Sound::Drum { .. }) == drum);
            let screen = h.ctx.content_rect();
            assert!(screen.contains_rect(r), "{width} wide, drum {drum}: settings {r:?} outside {screen:?}");
            assert!(r.width() <= width - 150.0, "{width}: the window is {} wide", r.width());
        }
    }
}

#[test]
fn a_drum_channels_settings_show_only_its_own_drums_knobs() {
    let kick = Sound::Drum { note: 36 };
    assert!(fx::plays_on(&kick, "kick_tune") && fx::plays_on(&kick, "level"));
    assert!(!fx::plays_on(&kick, "snare_tune") && !fx::plays_on(&kick, "tom_decay"));
    let hat = Sound::Drum { note: 42 };
    assert!(fx::plays_on(&hat, "hat_decay") && !fx::plays_on(&hat, "open_hat_decay"));
    assert!(fx::plays_on(&Sound::Synth { root: 48 }, "cutoff"), "other sounds show everything");
    // The kick's window is narrow: one small section of drum knobs, not ten.
    let (_, kick_r) = settings_rect(1600.0, |c| c.sound == kick);
    assert!(kick_r.width() < 1100.0, "{kick_r:?}");
}

/// A channel with a recorded instrument, its settings open.
fn instrument_settings(width: f32, id: &str) -> (Harness<'static, SoundApp>, u64, TrackId) {
    let mut h = harness_sized(width);
    close_rack(&mut h);
    let id = id.to_string();
    apply(h.state_mut(), vec![Action::Edit("Add Channel", Box::new(move |b| add_channel(b, "Test", Sound::Instrument { id, note: None })))]);
    h.run_steps(2);
    let c = beat(&h).channels.last().unwrap().clone();
    h.ctx.data_mut(|d| {
        let mut v: View = d.get_temp(view_id()).unwrap();
        v.settings = Some(c.id);
        d.insert_temp(view_id(), v);
    });
    h.run_steps(6);
    (h, c.id, TrackId(c.track.unwrap()))
}

fn chain(h: &Harness<'_, SoundApp>, t: TrackId) -> Vec<(String, bool)> {
    h.state().engine.session().track(t).unwrap().mixer.inserts.iter().flatten().map(|i| (i.plugin.clone(), !i.bypass)).collect()
}

#[test]
fn turning_an_effects_knob_switches_it_on_in_one_undo_step() {
    let (mut h, _, t) = instrument_settings(1600.0, "lyfe_inst_grand_piano");
    assert!(chain(&h, t).is_empty());
    let reverb = &fx::QUICK_FX[5];
    for v in [40.0, 50.0, 60.0] {
        apply(h.state_mut(), vec![Action::Fx(t, FxChange::Turn(reverb, "amount".into(), v))]);
    }
    apply(h.state_mut(), vec![Action::EndStroke]);
    assert_eq!(chain(&h, t), [("lyfe_reverb".to_string(), true)]);
    let amount = |h: &Harness<'_, SoundApp>| h.state().engine.session().track(t).unwrap().mixer.inserts[0].as_ref().unwrap().params["amount"];
    assert_eq!(amount(&h), 60.0);
    // Off, then its knob turned again: on.
    apply(h.state_mut(), vec![Action::Fx(t, FxChange::Bypass(0, true))]);
    apply(h.state_mut(), vec![Action::Fx(t, FxChange::Turn(reverb, "amount".into(), 20.0)), Action::EndStroke]);
    assert_eq!(chain(&h, t), [("lyfe_reverb".to_string(), true)]);
    for _ in 0..3 {
        let _ = h.state_mut().run("edit.undo", json!({}));
    }
    assert!(chain(&h, t).is_empty(), "three undos: the turn, the switch off, the first drag");
}

#[test]
fn clicking_each_effects_name_switches_it_on_and_off() {
    let (mut h, _, t) = instrument_settings(1600.0, "lyfe_inst_grand_piano");
    // From the last to the first: they still end up in the order sound goes through them.
    for q in fx::QUICK_FX.iter().rev() {
        let name = q.title.to_uppercase();
        h.get_by_label(&name).scroll_to_me();
        h.run_steps(8);
        let at = h.get_by_label(&name).rect().center();
        press(&mut h, at, egui::PointerButton::Primary);
        assert!(chain(&h, t).contains(&(q.plugin.to_string(), true)), "{name} is on: {:?}", chain(&h, t));
    }
    let on: Vec<String> = chain(&h, t).into_iter().map(|c| c.0).collect();
    assert_eq!(on, soundcraft_engine::channel_fx::CHAIN);
    let at = h.get_by_label("EQ").rect().center();
    press(&mut h, at, egui::PointerButton::Primary);
    assert_eq!(chain(&h, t)[0], ("lyfe_eq".to_string(), false));
}

#[test]
fn effects_from_older_projects_show_their_controls_too() {
    let (mut h, _, t) = instrument_settings(1600.0, "lyfe_inst_grand_piano");
    apply(h.state_mut(), vec![Action::Fx(t, FxChange::Add(0, "room_reverb"))]);
    h.run_steps(3);
    let name = soundcraft_dsp::plugin_info("room_reverb").unwrap().name.to_uppercase();
    assert!(h.query_by_label(&name).is_some(), "{name}");
    apply(h.state_mut(), vec![Action::Fx(t, FxChange::AddInOrder("flanger")), Action::EndStroke]);
    let on: Vec<String> = chain(&h, t).into_iter().map(|c| c.0).collect();
    assert_eq!(on, ["flanger", "room_reverb"], "added where it belongs");
}

#[test]
fn the_keyboard_under_the_settings_plays_the_channel() {
    let (mut h, _, t) = instrument_settings(1600.0, "lyfe_inst_grand_piano");
    let r = h.ctx.data(|d| d.get_temp::<Rect>(keys::rect_id())).expect("keyboard shown");
    let sent = |h: &Harness<'_, SoundApp>| view(h).keys.sent;
    // The first key is a C, two octaves under the middle one; its lower edge is loud.
    h.hover_at(pos2(r.left() + 4.0, r.bottom() - 3.0));
    h.step();
    let press = |pos: Pos2, pressed: bool| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.event(press(pos2(r.left() + 4.0, r.bottom() - 3.0), true));
    h.run_steps(3);
    let now = sent(&h);
    assert_eq!(now.len(), 1, "struck once, and held: {now:?}");
    assert_eq!((now[0].0, now[0].1), (t.0, 48));
    assert!(now[0].2 > 110);
    // Sliding along plays the next keys; letting go stops them.
    h.hover_at(pos2(r.left() + 30.0, r.bottom() - 3.0));
    h.run_steps(2);
    h.event(press(pos2(r.left() + 30.0, r.bottom() - 3.0), false));
    h.run_steps(20);
    let tail: Vec<(u8, bool)> = sent(&h).iter().map(|s| (s.1, s.2 > 0)).collect();
    assert_eq!(tail, [(48, true), (50, true), (48, false), (50, false)], "each for a moment at least");
}

#[test]
fn a_sound_just_picked_is_heard_once() {
    let mut h = harness();
    let before = beat(&h).channels.len();
    // Picked the way the menus do it: an action among the frame's.
    let synth = beat(&h).channels.iter().find(|c| matches!(c.sound, Sound::Synth { .. })).unwrap().clone();
    let old: Vec<(u64, Sound)> = beat(&h).channels.into_iter().map(|c| (c.id, c.sound)).collect();
    apply(h.state_mut(), vec![Action::SwapSound(synth.id, BrowserItem::Sound("808 Bass".into(), Sound::Bass808))]);
    let id = keys::changed(&old, &beat(&h)).expect("one channel changed");
    assert_eq!(id, synth.id);
    h.ctx.data_mut(|d| {
        let mut v: View = d.get_temp(view_id()).unwrap();
        v.keys.hear(id, 0.0);
        d.insert_temp(view_id(), v);
    });
    h.run_steps(60);
    let sent: Vec<(u8, bool)> = view(&h).keys.sent.iter().map(|s| (s.1, s.2 > 0)).collect();
    assert_eq!(sent, [(36, true), (36, false)]);
    assert_eq!(beat(&h).channels.len(), before);
}

#[test]
fn piano_roll_keys_and_drawn_notes_are_heard() {
    let mut h = harness_sized(1600.0);
    piano_with_a_note(&mut h, 100);
    let r = h.ctx.data(|d| d.get_temp::<Rect>(piano_rect_id())).unwrap();
    press(&mut h, pos2(r.left() + 20.0, r.center().y), egui::PointerButton::Primary);
    h.run_steps(20);
    let sent = view(&h).keys.sent;
    assert!(sent.len() >= 2 && sent[0].2 > 0 && sent.last().unwrap().2 == 0, "the key sounds while pressed: {sent:?}");
}

#[test]
fn panning_a_stereo_channel_keeps_both_its_sides() {
    let (mut h, _, t) = instrument_settings(1600.0, "lyfe_inst_grand_piano");
    let pan = |h: &Harness<'_, SoundApp>| h.state().engine.session().track(t).unwrap().mixer.pan.to_vec();
    assert_eq!(pan(&h), [-1.0, 1.0]);
    assert_eq!(pan_of(&pan(&h)), 0.0, "a new channel shows as centred");
    for (p, sides) in [(0.5, [0.0, 1.0]), (-0.5, [-1.0, 0.0]), (1.0, [1.0, 1.0]), (0.0, [-1.0, 1.0])] {
        apply(h.state_mut(), vec![Action::Mixer(t, MixerChange::Pan(p)), Action::EndStroke]);
        assert_eq!(pan(&h), sides);
        assert_eq!(pan_of(&pan(&h)), p);
    }
}

#[test]
fn clicking_a_sound_in_the_list_switches_to_it() {
    let (mut h, id, t) = instrument_settings(1600.0, "lyfe_inst_grand_piano");
    let sound = |h: &Harness<'_, SoundApp>| beat(h).channel(id).unwrap().sound.plugin();
    // With an effect on and the keyboard used first, as you would.
    apply(h.state_mut(), vec![Action::Fx(t, FxChange::On(&fx::QUICK_FX[4])), Action::EndStroke]);
    let keys = h.ctx.data(|d| d.get_temp::<Rect>(keys::rect_id())).unwrap();
    press(&mut h, keys.center_bottom() - vec2(0.0, 4.0), egui::PointerButton::Primary);
    for (name, plugin) in [("Upright Piano", "lyfe_inst_upright_piano"), ("Wurlitzer", "lyfe_inst_wurlitzer")] {
        let at = h.get_by_label(name).rect().center();
        press(&mut h, at, egui::PointerButton::Primary);
        assert_eq!(sound(&h), plugin);
    }
}

/// The pattern list's row for a pattern (rows are painted, not labelled).
fn pattern_row(h: &Harness<'_, SoundApp>, i: usize) -> Pos2 {
    let top = h.get_by_label_contains("Click to open it").rect();
    pos2(top.left() + 40.0, top.bottom() + 24.0 + i as f32 * 33.0)
}

/// The names of the channels the rack shows for the open pattern.
fn rack(h: &Harness<'_, SoundApp>) -> Vec<String> {
    let b = beat(h);
    let p = b.pattern(b.current).unwrap();
    b.channels.iter().filter(|c| p.shows(c.id)).map(|c| c.name.clone()).collect()
}

#[test]
fn dragging_an_instrument_onto_patterns_makes_a_pattern_with_just_it() {
    for (sound, at) in [("Grand Piano", 0.0), ("Upright Piano", 300.0), ("Clap", 300.0)] {
        let mut h = harness_sized(1900.0);
        close_rack(&mut h);
        let before = beat(&h);
        let from = h.get_by_label(sound).rect().center();
        // On the panel's heading, or the empty space under the patterns.
        let to = if at == 0.0 { h.get_by_label_contains("Click to open it").rect().center() } else { pattern_row(&h, 1) + vec2(0.0, at) };
        drag(&mut h, from, to, egui::Modifiers::NONE);
        let b = beat(&h);
        assert_eq!(b.patterns.len(), before.patterns.len() + 1, "{sound}: one new pattern");
        assert_eq!(b.placements, before.placements, "the song isn't touched");
        let p = b.pattern(b.current).unwrap();
        assert!(p.name.starts_with(sound), "named after it: {}", p.name);
        let c = b.channels.last().unwrap();
        assert_eq!(p.only, Some(vec![c.id]));
        assert_eq!(rack(&h), vec![c.name.clone()], "just that instrument");
        let pitched = c.sound.pitched();
        assert_eq!(view(&h).piano, pitched.then_some(c.id), "an instrument opens its piano roll");
        assert_eq!(view(&h).hide_rack, pitched, "a drum opens the rack");
        assert!(!b.song_mode, "Play plays the new pattern");
        // "Show all" brings the other channels back; one Undo takes the pattern away again.
        h.state_mut().run("edit.undo", json!({})).unwrap();
        assert_eq!(beat(&h).patterns.len(), before.patterns.len());
    }
}

#[test]
fn dragging_an_instrument_onto_a_pattern_adds_it_to_that_pattern() {
    let mut h = harness_sized(1900.0);
    close_rack(&mut h);
    // A pattern with only a piano, placed on track 4, and another one open.
    let piano = BrowserItem::Sound("Grand Piano".into(), Sound::Instrument { id: "lyfe_inst_grand_piano".into(), note: None });
    apply(h.state_mut(), vec![Action::DropOnPlaylist(piano, 3, 2)]);
    h.run_steps(2);
    let pid = beat(&h).current;
    let first = beat(&h).patterns[0].id;
    let open_first = move |h: &mut Harness<'_, SoundApp>| {
        apply(h.state_mut(), vec![Action::Edit("Select", Box::new(move |b| b.current = first))]);
        h.ctx.data_mut(|d| {
            let mut v: View = d.get_temp(view_id()).unwrap();
            v.piano = None;
            v.hide_rack = true;
            d.insert_temp(view_id(), v);
        });
        h.run_steps(3);
    };
    open_first(&mut h);
    // Onto its row in the list: it joins, and nothing is swapped or lost.
    let (from, to) = (h.get_by_label("Upright Piano").rect().center(), pattern_row(&h, 1));
    drag(&mut h, from, to, egui::Modifiers::NONE);
    assert_eq!(beat(&h).current, pid, "the pattern it was dropped on opens");
    assert_eq!(rack(&h), vec!["Grand Piano", "Upright Piano"]);
    assert_eq!(beat(&h).patterns.len(), 2, "no extra pattern");
    assert_eq!(view(&h).piano, Some(beat(&h).channels.last().unwrap().id));
    open_first(&mut h);
    // Onto its clip in the playlist.
    let from = h.get_by_label("Clap").rect().center();
    let clip = playlist(&h).min + vec2(LANE_HEAD_W + 2.5 * 96.0, RULER_H + 3.5 * LANE_H);
    drag(&mut h, from, clip, egui::Modifiers::NONE);
    assert_eq!(rack(&h), vec!["Grand Piano", "Upright Piano", "Clap 2"]);
    assert!(!view(&h).hide_rack, "a drum's steps are in the rack");
    open_first(&mut h);
    // Onto a pattern that already has several instruments, which used to refuse.
    let (from, to) = (h.get_by_label("Wurlitzer").rect().center(), pattern_row(&h, 0));
    drag(&mut h, from, to, egui::Modifiers::NONE);
    assert_eq!(beat(&h).current, first);
    assert_eq!(rack(&h).last().map(String::as_str), Some("Wurlitzer"));
}

#[test]
fn dragging_an_instrument_onto_a_track_name_puts_it_after_that_tracks_clips() {
    let mut h = harness_sized(1900.0);
    close_rack(&mut h);
    let from = h.get_by_label("Grand Piano").rect().center();
    let to = playlist(&h).min + vec2(30.0, RULER_H + 0.5 * LANE_H);
    drag(&mut h, from, to, egui::Modifiers::NONE);
    let b = beat(&h);
    let new = b.placements.iter().find(|p| p.pattern == b.current).expect("placed");
    assert_eq!((new.lane, new.bar), (0, 2), "track 1 has clips in its first two bars");
}

#[test]
fn a_pattern_of_one_instrument_keeps_what_you_add_and_can_show_everything() {
    let mut h = harness();
    apply(h.state_mut(), vec![Action::DropOnPatterns(BrowserItem::Sound("Synth".into(), Sound::Synth { root: 48 }))]);
    apply(h.state_mut(), vec![Action::Edit("Add Channel", Box::new(|b| add_channel(b, "808 Bass", Sound::Bass808)))]);
    h.ctx.data_mut(|d| {
        let mut v: View = d.get_temp(view_id()).unwrap();
        v.hide_rack = false;
        d.insert_temp(view_id(), v);
    });
    h.run_steps(3);
    assert_eq!(rack(&h), vec!["Synth", "808 Bass"], "a channel added while it is open belongs to it");
    let reopened: Beat = serde_json::from_str(&serde_json::to_string(&beat(&h)).unwrap()).unwrap();
    assert_eq!(reopened, beat(&h), "it is saved with the project");
    let cid = beat(&h).channels.last().unwrap().id;
    apply(h.state_mut(), vec![Action::Edit("Delete", Box::new(move |b| delete_channel(b, cid)))]);
    assert_eq!(rack(&h), vec!["Synth"]);
    h.ctx.data_mut(|d| {
        let mut v: View = d.get_temp(view_id()).unwrap();
        v.piano = None;
        d.insert_temp(view_id(), v);
    });
    h.run_steps(3);
    let all = h.get_by_label_contains("Show all (").rect().center();
    press(&mut h, all, egui::PointerButton::Primary);
    assert_eq!(rack(&h).len(), beat(&h).channels.len());
}

#[test]
fn snap_to_scale_says_whether_it_is_on_and_off_means_off() {
    let mut h = harness();
    let bass = piano_with_a_note(&mut h, 100);
    assert!(h.query_by_label("Snap to scale: Off").is_some());
    h.ctx.data_mut(|d| {
        let mut v: View = d.get_temp(view_id()).unwrap();
        v.scale = (0, 1);
        d.insert_temp(view_id(), v);
    });
    h.run_steps(3);
    let area = h.ctx.data(|d| d.get_temp::<Rect>(piano_rect_id())).unwrap();
    for (label, next) in [("Snap to scale: Off", false), ("Snap to scale: On", true), ("Snap to scale: Off", false)] {
        if h.query_by_label(label).is_none() {
            let other = if next { "Snap to scale: Off" } else { "Snap to scale: On" };
            let at = h.get_by_label(other).rect().center();
            press(&mut h, at, egui::PointerButton::Primary);
        }
        assert!(h.query_by_label(label).is_some(), "the button says {label}");
        for tool in [TOOL_DRAW, TOOL_PAINT] {
            h.ctx.data_mut(|d| {
                let mut v: View = d.get_temp(view_id()).unwrap();
                v.pr_tool = tool;
                d.insert_temp(view_id(), v);
            });
            let mut drawn = Vec::new();
            for i in 0..12 {
                let at = area.center() + vec2(60.0, f32::from(i as u8) * KEY_H_DEFAULT - 100.0);
                h.hover_at(at);
                h.run_steps(2);
                let shown = view(&h).pr_hover_key.expect("an outline shows where it lands");
                press(&mut h, at, egui::PointerButton::Primary);
                let b = beat(&h);
                let notes = &b.pattern(b.current).unwrap().notes[&bass];
                assert!(notes.iter().any(|n| n.key == shown && n.start > 0), "it lands where the outline was");
                drawn.push(shown);
                apply(
                    h.state_mut(),
                    vec![
                        Action::EndStroke,
                        Action::Edit("Clear", Box::new(move |b| b.current_mut().notes.get_mut(&bass).unwrap().retain(|n| n.start == 0))),
                    ],
                );
                h.run_steps(2);
            }
            let off_scale = drawn.iter().filter(|k| !in_scale(**k, (0, 1))).count();
            assert_eq!(off_scale, if next { 0 } else { 5 }, "{label}: {drawn:?}");
        }
    }
}
