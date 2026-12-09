use super::*;
use soundcraft_time::SampleRate;

fn session() -> Session {
    let mut s = Session::new("Beat test", SampleRate::HZ_48000);
    let _ = s.tempo.set_tempo(0, 120.0);
    s
}

fn channel_tracks(s: &Session, b: &Beat) -> Vec<TrackId> {
    b.channels.iter().filter_map(|c| c.track.map(TrackId)).filter(|t| s.track(*t).is_some()).collect()
}

#[test]
fn starter_beat_makes_tracks_and_clips() {
    let mut s = session();
    edit(&mut s, |_| {});
    let b = load(&s).expect("beat stored");
    assert_eq!(b.channels.len(), 6);
    let tracks = channel_tracks(&s, &b);
    assert_eq!(tracks.len(), 6, "one instrument track per channel");
    for t in &tracks {
        let tr = s.track(*t).expect("track");
        assert_eq!(tr.kind, TrackKind::Instrument);
        assert!(tr.instrument.is_some());
    }
    // Pattern mode: the kick track has the current pattern once, on bar 1.
    let kick = managed_clips(&s, tracks[0]);
    assert_eq!(kick.len(), 1);
    assert_eq!(kick[0].start, 0);
    assert_eq!(clip_notes(kick[0]).len(), 3);
    assert!(s.edit.loop_playback, "pattern mode loops");
}

#[test]
fn store_track_is_hidden_and_round_trips() {
    let mut s = session();
    edit(&mut s, |b| b.swing = 0.5);
    let t = s.tracks.iter().find(|t| t.name == STORE_TRACK).expect("store track");
    assert!(t.hidden && t.inactive);
    let json = serde_json::to_string(&s).expect("session json");
    let back: Session = serde_json::from_str(&json).expect("session back");
    let b = load(&back).expect("beat back");
    assert!((b.swing - 0.5).abs() < 1e-6);
}

#[test]
fn song_mode_writes_every_placement() {
    let mut s = session();
    edit(&mut s, |b| {
        b.song_mode = true;
        let p = b.current;
        b.place(p, 1, 4);
    });
    let b = load(&s).expect("beat");
    assert_eq!(b.placements.len(), 3);
    let kick = channel_tracks(&s, &b)[0];
    let starts: Vec<i64> = managed_clips(&s, kick).iter().map(|c| c.start).collect();
    let bar = bar_range(&s, 0, 1).len();
    assert!(starts.contains(&0) && starts.contains(&bar) && starts.contains(&(4 * bar)), "{starts:?}");
    assert!(!s.edit.loop_playback);
}

#[test]
fn recompiling_replaces_clips_instead_of_stacking() {
    let mut s = session();
    edit(&mut s, |_| {});
    edit(&mut s, |_| {});
    edit(&mut s, |b| {
        let (p, c) = (b.current, b.channels[0].id);
        b.toggle_step(p, c, 1);
    });
    let b = load(&s).expect("beat");
    let kick = channel_tracks(&s, &b)[0];
    let clips = managed_clips(&s, kick);
    assert_eq!(clips.len(), 1);
    assert_eq!(clip_notes(clips[0]).len(), 4, "the toggled step was added");
}

#[test]
fn user_clips_on_channel_tracks_survive() {
    let mut s = session();
    edit(&mut s, |_| {});
    let b = load(&s).expect("beat");
    let kick = channel_tracks(&s, &b)[0];
    let cid = s.new_clip_id();
    crate::edit::place_clip(&mut s, kick, Clip::midi(cid, "Mine", 4 * 48_000, 48_000, Sequence::default()));
    edit(&mut s, |_| {});
    let names: Vec<String> = s.track(kick).expect("kick").playlists[0].clips.iter().map(|c| c.name.clone()).collect();
    assert!(names.iter().any(|n| n == "Mine"), "{names:?}");
}

#[test]
fn deleted_channel_track_is_remade() {
    let mut s = session();
    edit(&mut s, |_| {});
    let b = load(&s).expect("beat");
    let kick = channel_tracks(&s, &b)[0];
    s.tracks.retain(|t| t.id != kick);
    edit(&mut s, |_| {});
    let b = load(&s).expect("beat");
    assert_eq!(channel_tracks(&s, &b).len(), 6);
}

#[test]
fn steps_swing_and_pitch() {
    let mut b = Beat::default();
    let id = b.new_id();
    b.channels.push(Channel { id, name: "Bass".into(), sound: Sound::Synth { root: 36 }, track: None });
    let p = b.add_pattern(None);
    b.set_step(p, id, 1, Step { on: true, vel: 200, pitch: 7, ..Step::default() });
    let pat = b.pattern(p).expect("pattern").clone();
    let notes = channel_notes(&pat, &b.channels[0], 0.0);
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].pitch, 43);
    assert_eq!(notes[0].velocity, 127, "velocity is clamped");
    assert_eq!(notes[0].start, STEP_TICKS);
    let swung = channel_notes(&pat, &b.channels[0], 1.0);
    assert_eq!(swung[0].start, STEP_TICKS + STEP_TICKS / 3, "odd steps are pushed late by swing");
}

#[test]
fn fill_shift_clear_and_length() {
    let mut b = Beat::default();
    let c = b.new_id();
    let p = b.add_pattern(None);
    b.fill(p, c, 4);
    let on: Vec<usize> = (0..16).filter(|&i| b.pattern(p).expect("p").step(c, i).on).collect();
    assert_eq!(on, vec![0, 4, 8, 12]);
    b.shift_row(p, c, 1);
    let on: Vec<usize> = (0..16).filter(|&i| b.pattern(p).expect("p").step(c, i).on).collect();
    assert_eq!(on, vec![1, 5, 9, 13]);
    b.set_steps(p, 32);
    assert_eq!(b.pattern(p).expect("p").bars(), 2);
    b.set_steps(p, 8);
    assert_eq!(b.pattern(p).expect("p").rows[&c].len(), 8);
    b.clear_row(p, c);
    assert!(b.pattern(p).expect("p").is_empty());
}

#[test]
fn placing_over_a_clip_replaces_it() {
    let mut b = Beat::default();
    let p = b.add_pattern(None);
    b.place(p, 0, 0);
    b.place(p, 0, 0);
    b.place(p, 1, 0);
    assert_eq!(b.placements.len(), 2);
    assert_eq!(b.song_bars(), 1);
    assert_eq!(b.lanes(4), 4);
}

#[test]
fn removing_a_pattern_removes_its_clips_but_keeps_one() {
    let mut b = Beat::default();
    let a = b.add_pattern(None);
    let c = b.add_pattern(Some(a));
    b.place(a, 0, 0);
    b.place(c, 0, 1);
    b.remove_pattern(a);
    assert_eq!(b.patterns.len(), 1);
    assert!(b.placements.iter().all(|p| p.pattern == c));
    b.remove_pattern(c);
    assert_eq!(b.patterns.len(), 1, "the last pattern stays");
}

#[test]
fn bad_json_is_not_a_beat() {
    let mut s = session();
    edit(&mut s, |_| {});
    if let Some(t) = s.tracks.iter_mut().find(|t| t.name == STORE_TRACK) {
        t.comments = "{not json".into();
    }
    assert!(load(&s).is_none());
}

#[test]
fn starter_beat_makes_sound_in_both_modes() {
    for song in [false, true] {
        let mut s = session();
        edit(&mut s, |b| b.song_mode = song);
        let r = bar_range(&s, 0, 1);
        let out = soundcraft_mix::render_range(&s, r, 1024);
        let peak = out.iter().flat_map(|c| c.iter()).fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.05, "song_mode {song}: the starter beat should be audible, peak {peak}");
        assert!(peak <= 2.0, "song_mode {song}: wildly clipping, peak {peak}");
    }
}

#[test]
fn muted_channel_is_silent() {
    let mut s = session();
    edit(&mut s, |_| {});
    let b = load(&s).expect("beat");
    for t in channel_tracks(&s, &b) {
        if let Some(tr) = s.track_mut(t) {
            tr.mixer.mute = true;
        }
    }
    let out = soundcraft_mix::render_range(&s, bar_range(&s, 0, 1), 1024);
    let peak = out.iter().flat_map(|c| c.iter()).fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak < 1e-4, "everything muted, peak {peak}");
}

#[test]
fn piano_notes_play_and_grow_the_pattern() {
    let mut b = Beat::default();
    let id = b.new_id();
    b.channels.push(Channel { id, name: "Keys".into(), sound: Sound::Synth { root: 48 }, track: None });
    let p = b.add_pattern(None);
    assert_eq!(b.pattern(p).expect("p").bars(), 1);
    let i = b.add_note(p, id, PNote { start: 0, len: 960, key: 60, vel: 90, slide: false }).expect("added");
    assert_eq!(i, 0);
    // Drawing past the end makes the pattern longer, to the end of that note's bar.
    b.add_note(p, id, PNote { start: BAR_TICKS * 5 + 240, len: 960, key: 64, vel: 90, slide: false }).expect("past the end");
    let pat = b.pattern(p).expect("p").clone();
    assert_eq!(pat.bars(), 6);
    assert_eq!(pat.steps, STEPS_PER_BAR, "the step sequencer keeps its own length");
    assert!(pat.plays(id));
    let notes = channel_notes(&pat, &b.channels[0], 0.0);
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[1].start, i64::from(BAR_TICKS * 5 + 240));
    assert_eq!(notes[1].length, 960);
    // Nothing is placed beyond the furthest bar.
    assert!(b.add_note(p, id, PNote { start: MAX_NOTE_TICKS, len: 10, key: 60, vel: 90, slide: false }).is_none());
    b.set_note(p, id, 0, PNote { start: 240, len: 480, key: 67, vel: 100, slide: false });
    assert_eq!(b.pattern(p).expect("p").notes[&id][0].key, 67);
    // Moving the far note back shrinks the pattern again.
    b.set_note(p, id, 1, PNote { start: BAR_TICKS + 240, len: 480, key: 64, vel: 100, slide: false });
    assert_eq!(b.pattern(p).expect("p").bars(), 2);
    b.remove_note(p, id, 0);
    assert_eq!(b.pattern(p).expect("p").notes[&id].len(), 1);
}

#[test]
fn keys_channels_get_their_instrument_model_and_play() {
    let mut b = Beat::default();
    let id = b.new_id();
    b.channels.push(Channel { id, name: "Violin".into(), sound: Sound::Keys { model: 2 }, track: None });
    let p = b.add_pattern(None);
    b.current = p;
    b.add_note(p, id, PNote { start: 0, len: 1920, key: 67, vel: 110, slide: false });
    let mut s = session();
    compile(&mut s, &mut b);
    let t = TrackId(b.channels[0].track.expect("track"));
    let insert = s.track(t).and_then(|t| t.instrument.as_ref()).expect("instrument");
    assert_eq!(insert.plugin, "lyfe_keys");
    assert_eq!(insert.params.get("model").copied(), Some(2.0));
    // Switching the sound to the guitar updates the same insert.
    b.channels[0].sound = Sound::Keys { model: 3 };
    compile(&mut s, &mut b);
    let insert = s.track(t).and_then(|t| t.instrument.as_ref()).expect("instrument");
    assert_eq!(insert.params.get("model").copied(), Some(3.0));
    store(&mut s, &b);
    let out = soundcraft_mix::render_range(&s, bar_range(&s, 0, 1), 1024);
    let peak = out.iter().flat_map(|c| c.iter()).fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(peak > 0.01, "the guitar should be audible, peak {peak}");
}

#[test]
fn every_template_is_a_playable_eight_bar_loop() {
    for &(name, bpm, _) in TEMPLATES {
        let (mut b, tempo) = template(name).expect(name);
        assert!((tempo - bpm).abs() < 1e-9);
        assert_eq!(b.song_bars(), 8, "{name}");
        let mut s = session();
        let _ = s.tempo.set_tempo(0, tempo);
        b.song_mode = true;
        compile(&mut s, &mut b);
        store(&mut s, &b);
        let out = soundcraft_mix::render_range(&s, bar_range(&s, 0, 1), 1024);
        let peak = out.iter().flat_map(|c| c.iter()).fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.05, "{name} should be audible, peak {peak}");
    }
    assert!(template("Polka").is_none());
}

#[test]
fn step_lengths_and_drawn_slides_survive_save_and_compile() {
    let (mut b, _) = template("Trap").unwrap();
    let bass = b.channels.iter().find(|c| c.sound == Sound::Bass808).unwrap().id;
    let pid = b.current;
    b.clear_row(pid, bass);
    let len = STEP_TICKS as u32 * 2;
    b.set_step(pid, bass, 0, Step { on: true, length: len, ..Step::default() });
    let draw = PNote { start: len * 2, len, key: 43, vel: 92, slide: false };
    b.add_note(pid, bass, draw);
    let mut s = session();
    compile(&mut s, &mut b);
    let notes = channel_notes(b.pattern(pid).unwrap(), b.channel(bass).unwrap(), 0.0);
    assert_eq!(notes[0].length, i64::from(len));
    b.set_note(pid, bass, 0, PNote { slide: true, ..draw });
    store(&mut s, &b);
    let saved = load(&s).unwrap();
    let notes = channel_notes(saved.pattern(pid).unwrap(), saved.channel(bass).unwrap(), 0.0);
    assert!(notes[0].start + notes[0].length > notes[1].start);
    assert_eq!(notes[1].length, i64::from(len));
}
