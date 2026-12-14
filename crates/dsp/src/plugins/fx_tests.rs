use super::*;
use crate::util::Rng;

const SR: f32 = 48_000.0;

static ALL: [&PluginInfo; 7] = [&EASY_EQ_INFO, &PUNCH_INFO, &DRIVE_INFO, &CHORUS_INFO, &DELAY_INFO, &REVERB_INFO, &LOUD_INFO];

/// Plucked notes, as loud as the recorded instruments play them.
fn music(secs: f32) -> Vec<[f32; 2]> {
    let mut rng = Rng::new(3);
    (0..(secs * SR) as usize)
        .map(|n| {
            let t = n as f32 / SR;
            let since = t % 0.5;
            let hz = [110.0, 164.8, 220.0, 329.6][(t / 0.5) as usize % 4];
            let tone: f32 = (1..8).map(|k| (TAU * hz * k as f32 * t).sin() / k as f32).sum();
            let v = (0.2 * tone + 0.05 * rng.bipolar() * (-since * 60.0).exp()) * (-since * 5.0).exp();
            [v, 0.9 * v]
        })
        .collect()
}

fn play(id: &str, set: &[(&str, f32)], x: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut p = create(id).unwrap();
    for (k, v) in set {
        assert!(p.set_param(k, *v), "{id} has {k}");
    }
    p.prepare(SR, 512, 2);
    x.chunks(512)
        .flat_map(|c| {
            let mut io = vec![c.iter().map(|f| f[0]).collect::<Vec<_>>(), c.iter().map(|f| f[1]).collect()];
            p.process(&mut io, c.len());
            (0..c.len()).map(|i| [io[0][i], io[1][i]]).collect::<Vec<_>>()
        })
        .collect()
}

fn rms_db(x: &[[f32; 2]]) -> f32 {
    10.0 * (x.iter().map(|f| f[0] * f[0] + f[1] * f[1]).sum::<f32>() / (2 * x.len()) as f32).max(1e-12).log10()
}

fn difference(a: &[[f32; 2]], b: &[[f32; 2]]) -> f32 {
    let d: Vec<[f32; 2]> = a.iter().zip(b).map(|(a, b)| [a[0] - b[0], a[1] - b[1]]).collect();
    rms_db(&d) - rms_db(a)
}

#[test]
fn every_effect_is_heard_as_soon_as_it_is_on() {
    let x = music(3.0);
    for info in ALL.iter().filter(|i| i.id != "lyfe_eq") {
        let d = difference(&x, &play(info.id, &[], &x));
        assert!(d > -18.0, "{} changes the sound by only {d:.0} dB", info.id);
    }
}

#[test]
fn every_knob_is_heard() {
    let x = music(3.0);
    for info in ALL {
        let usual = play(info.id, &[], &x);
        for pi in info.params {
            for far in [pi.min, pi.max] {
                if (far - pi.default).abs() < 0.2 * (pi.max - pi.min) {
                    continue;
                }
                let d = difference(&usual, &play(info.id, &[(pi.id, far)], &x));
                assert!(d > -34.0, "{}: {} at {far} changes only {d:.0} dB", info.id, pi.id);
            }
        }
    }
}

#[test]
fn nothing_gets_out_of_hand_at_any_setting() {
    let x = music(4.0);
    let level = rms_db(&x);
    for info in ALL {
        let extremes = [false, true].map(|hi| info.params.iter().map(|p| (p.id, if hi { p.max } else { p.min })).collect::<Vec<_>>());
        for set in extremes {
            let y = play(info.id, &set, &x);
            assert!(y.iter().flatten().all(|v| v.is_finite() && v.abs() < 8.0), "{} {set:?}", info.id);
            let db = rms_db(&y);
            assert!(db < level + 25.0, "{}: {db:.0} dB from {level:.0}", info.id);
        }
    }
}

#[test]
fn adding_effects_keeps_the_instrument_at_about_its_level() {
    let x = music(4.0);
    for (id, set) in [
        ("lyfe_chorus", vec![]),
        ("lyfe_delay", vec![]),
        ("lyfe_reverb", vec![]),
        ("lyfe_punch", vec![]),
        ("lyfe_drive", vec![]),
        ("lyfe_drive", vec![("amount", 90.0)]),
        ("lyfe_drive", vec![("type", 1.0)]),
        ("lyfe_drive", vec![("type", 2.0)]),
        ("lyfe_drive", vec![("type", 2.0), ("amount", 90.0)]),
        ("lyfe_drive", vec![("type", 3.0)]),
        ("lyfe_punch", vec![("amount", 100.0)]),
    ] {
        let d = rms_db(&play(id, &set, &x)) - rms_db(&x);
        assert!((-3.5..7.0).contains(&d), "{id} {set:?} changes the level by {d:.1} dB");
    }
}

#[test]
fn the_delay_repeats_in_time_with_the_song() {
    let mut p = create("lyfe_delay").unwrap();
    p.set_param("time", 5.0);
    p.prepare(SR, 512, 2);
    let at = |p: &mut Box<dyn Plugin>, tempo: f64| {
        p.reset();
        p.set_transport(&Transport {
            playing: true,
            recording: false,
            tempo,
            numerator: 4,
            denominator: 4,
            samples: 0,
            seconds: 0.0,
            quarters: 0.0,
            bar_start: 0.0,
            bar: 0,
        });
        p.reset();
        let mut io = vec![vec![0.0; 48_000]; 2];
        (io[0][0], io[1][0]) = (1.0, 1.0);
        p.process(&mut io, 48_000);
        (0..48_000).skip(100).max_by(|&a, &b| io[0][a].abs().total_cmp(&io[0][b].abs())).unwrap() as f32 / SR
    };
    // An eighth at 120 is a quarter of a second; at 90 a third.
    assert!((at(&mut p, 120.0) - 0.25).abs() < 0.002);
    assert!((at(&mut p, 90.0) - 1.0 / 3.0).abs() < 0.002);
}

#[test]
fn turning_knobs_while_it_plays_never_clicks() {
    // A pure tone makes any jump stand out.
    let x: Vec<[f32; 2]> = (0..SR as usize).map(|n| [0.2 * (TAU * 220.0 * n as f32 / SR).sin(); 2]).collect();
    let steepest = |y: &[[f32; 2]]| y.windows(3).map(|w| (w[2][0] - 2.0 * w[1][0] + w[0][0]).abs()).fold(0.0, f32::max);
    for (id, knob, a, b) in [
        ("lyfe_eq", "low", 0.0, 12.0),
        ("lyfe_eq", "sweep", 0.0, -70.0),
        ("lyfe_punch", "amount", 0.0, 100.0),
        ("lyfe_chorus", "amount", 0.0, 100.0),
        ("lyfe_delay", "time", 5.0, 8.0),
        ("lyfe_reverb", "type", 0.0, 4.0),
        ("lyfe_reverb", "amount", 0.0, 80.0),
    ] {
        let mut p = create(id).unwrap();
        p.set_param(knob, a);
        p.prepare(SR, 512, 2);
        let mut out = Vec::new();
        for (i, c) in x.chunks(480).enumerate() {
            if i == 50 {
                p.set_param(knob, b);
            }
            let mut io = vec![c.iter().map(|f| f[0]).collect::<Vec<_>>(), c.iter().map(|f| f[1]).collect()];
            p.process(&mut io, c.len());
            out.extend((0..c.len()).map(|i| [io[0][i], io[1][i]]));
        }
        let (before, after) = (steepest(&out[12_000..24_000]), steepest(&out[24_000..30_000]));
        assert!(after < 4.0 * before + 0.003, "{id} {knob}: {after} against {before}");
    }
}

#[test]
fn mono_tracks_are_processed_too() {
    for info in ALL.iter().filter(|i| i.id != "lyfe_eq") {
        let mut p = create(info.id).unwrap();
        p.prepare(SR, 512, 1);
        let x = music(1.0);
        let mut io = vec![x.iter().map(|f| f[0]).collect::<Vec<_>>()];
        p.process(&mut io, x.len());
        let d = x.iter().zip(&io[0]).map(|(a, b)| (a[0] - b).abs()).fold(0.0, f32::max);
        assert!(d > 0.005, "{}", info.id);
    }
}
