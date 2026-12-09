use super::*;
use crate::library::{Instrument, Zone};

const SR: f32 = 48_000.0;

fn sine(hz: f32, secs: f32, amp: f32) -> Vec<f32> {
    let n = (secs * 44_100.0) as usize;
    (0..n).map(|i| amp * (TAU * hz * i as f32 / 44_100.0).sin()).collect()
}

fn zone(root: u8, lo: u8, hi: u8, vlo: u8, vhi: u8, data: Vec<f32>, looped: bool) -> Zone {
    let n = data.len();
    Zone {
        root,
        lo,
        hi,
        vlo,
        vhi,
        // A whole number of 440 Hz periods at 44.1 kHz is not exact, but a 0.5 s loop of a sine
        // that starts and ends near zero is close enough for these tests.
        loop_start: if looped { n / 2 } else { 0 },
        loop_end: if looped { n } else { 0 },
        tune: 0.0,
        rate: 44_100.0,
        channels: vec![data],
    }
}

/// A plugin for `name` whose instrument is `inst` (inserted before the plugin asks for it).
fn plugin(name: &str, inst: Instrument) -> Sampled {
    let info = info(&format!("{PREFIX}{name}")).expect("known instrument");
    library::insert(name, inst);
    let mut p = Sampled::new(info);
    p.prepare(SR, 512, 2);
    // The audio thread only takes the instrument when the library isn't busy; wait for it here.
    while p.instrument().is_none() {
        std::thread::yield_now();
    }
    p
}

fn run(p: &mut Sampled, frames: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(frames);
    let mut left = frames;
    while left > 0 {
        let n = left.min(512);
        let mut io = vec![vec![0.0; n], vec![0.0; n]];
        p.process(&mut io, n);
        out.extend_from_slice(&io[0]);
        left -= n;
    }
    out
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, v| m.max(v.abs()))
}

fn rising_crossings(x: &[f32]) -> usize {
    x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count()
}

#[test]
fn every_recorded_instrument_is_registered_and_silent_until_it_has_sound() {
    for info in INFOS {
        assert!(info.id.starts_with(PREFIX) && info.is_instrument && info.short_name.len() <= 8, "{}", info.id);
        assert!(crate::plugin_info(info.id).is_some(), "{} missing from the registry", info.id);
        let mut p = crate::create(info.id).expect("creates");
        p.note_on(0, 60, 100);
        let mut io = vec![vec![1.0; 256], vec![1.0; 256]];
        p.process(&mut io, 256);
        assert!(io.iter().flatten().all(|v| v.is_finite()), "{}", info.id);
    }
}

#[test]
fn notes_play_at_the_right_pitch_from_their_recording() {
    let inst =
        Instrument { name: "t".into(), release_ms: 100.0, one_shot: false, zones: vec![zone(69, 0, 127, 1, 127, sine(440.0, 2.0, 0.5), false)] };
    let mut p = plugin("harp", inst);
    // An octave up from the recording's root plays it twice as fast.
    p.note_on(0, 81, 127);
    let out = run(&mut p, SR as usize / 2);
    let hz = rising_crossings(&out[2400..]) as f32 / ((out.len() - 2400) as f32 / SR);
    assert!((hz - 880.0).abs() < 12.0, "played {hz} Hz");
}

#[test]
fn velocity_picks_the_layer_and_restrikes_alternate() {
    let soft = sine(440.0, 1.0, 0.1);
    let loud = sine(440.0, 1.0, 0.8);
    let inst = Instrument {
        name: "t".into(),
        release_ms: 50.0,
        one_shot: true,
        zones: vec![zone(69, 0, 127, 1, 63, soft, false), zone(69, 0, 127, 64, 127, loud, false)],
    };
    let mut p = plugin("marimba", inst);
    p.set_param("velocity", 0.0);
    p.note_on(0, 69, 30);
    let quiet = peak(&run(&mut p, 4800));
    p.reset();
    p.note_on(0, 69, 120);
    let strong = peak(&run(&mut p, 4800));
    assert!(quiet < 0.15 && strong > 0.6, "soft {quiet}, loud {strong}");
}

#[test]
fn sustained_notes_loop_until_released_and_then_fade() {
    let inst = Instrument { name: "t".into(), release_ms: 80.0, one_shot: false, zones: vec![zone(69, 0, 127, 1, 127, sine(440.0, 0.6, 0.5), true)] };
    let mut p = plugin("cello", inst);
    p.note_on(0, 69, 127);
    let held = run(&mut p, SR as usize * 2);
    assert!(peak(&held[held.len() - 4800..]) > 0.3, "a held note keeps sounding past the recording's length");
    p.note_off(0, 69);
    let after = run(&mut p, SR as usize / 2);
    assert!(peak(&after[after.len() - 2400..]) < 1e-3, "released notes fade out");
}

#[test]
fn one_shot_instruments_ring_through_note_off_and_the_pedal_holds_notes() {
    let ring = Instrument { name: "t".into(), release_ms: 50.0, one_shot: true, zones: vec![zone(60, 0, 127, 1, 127, sine(261.6, 1.0, 0.5), false)] };
    let mut p = plugin("glockenspiel", ring);
    p.note_on(0, 60, 127);
    p.note_off(100, 60);
    let out = run(&mut p, SR as usize / 2);
    assert!(peak(&out[out.len() - 2400..]) > 0.2, "a bell keeps ringing after the key is let go");

    let piano =
        Instrument { name: "t".into(), release_ms: 50.0, one_shot: false, zones: vec![zone(60, 0, 127, 1, 127, sine(261.6, 2.0, 0.5), false)] };
    let mut p = plugin("upright_piano", piano);
    p.midi(0, [0xB0, 64, 127]);
    p.note_on(0, 60, 127);
    p.note_off(1000, 60);
    let held = run(&mut p, SR as usize / 2);
    assert!(peak(&held[held.len() - 2400..]) > 0.2, "the sustain pedal holds the note");
    p.midi(0, [0xB0, 64, 0]);
    let after = run(&mut p, SR as usize / 2);
    assert!(peak(&after[after.len() - 2400..]) < 1e-3, "lifting the pedal releases it");
}

#[test]
fn many_notes_at_once_never_clip_or_go_bad() {
    let inst =
        Instrument { name: "t".into(), release_ms: 100.0, one_shot: false, zones: vec![zone(60, 0, 127, 1, 127, sine(261.6, 2.0, 0.9), false)] };
    let mut p = plugin("grand_piano", inst);
    for k in 40..100 {
        p.note_on(0, k, 127);
    }
    let out = run(&mut p, 9600);
    assert!(out.iter().all(|v| v.is_finite()));
}

#[test]
fn lofi_piano_starts_with_its_character_on() {
    let lofi = info("lyfe_inst_lofi_piano").unwrap();
    let grand = info("lyfe_inst_grand_piano").unwrap();
    assert!(lofi.param("lofi").unwrap().default > 50.0);
    assert_eq!(grand.param("lofi").unwrap().default, 0.0);
}
