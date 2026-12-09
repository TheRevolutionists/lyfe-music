use super::strip::strip_channels;
use super::{Plugin, Session, TrackId, main_channels};

/// Slot index used for a track's instrument plugin in [`InstanceSpec`] and [`PreparedInstance`]
/// (insert slots use their index).
pub const INSTRUMENT_SLOT: usize = usize::MAX;

/// Hosted third-party plugin ids (CLAP or VST3): created off the audio thread in realtime use.
pub fn is_third_party(id: &str) -> bool {
    id.starts_with(soundcraft_clap_host::ID_PREFIX)
        || id.starts_with(soundcraft_vst3_host::ID_PREFIX)
        || id.starts_with(soundcraft_au_host::ID_PREFIX)
}

/// A third-party plugin instance a session needs: which slot, which plugin, how many channels,
/// and the state to restore.
#[derive(Debug, Clone, PartialEq)]
pub struct InstanceSpec {
    pub track: TrackId,
    /// Insert slot index, or [`INSTRUMENT_SLOT`].
    pub slot: usize,
    pub id: String,
    /// Channel count the instance is prepared for.
    pub ch: usize,
    /// Decoded [`Insert::state`](soundcraft_model::Insert::state).
    pub state: Option<Vec<u8>>,
}

/// A plugin instance created and prepared off the audio thread, handed to [`MixEngine::adopt`].
pub struct PreparedInstance {
    pub track: TrackId,
    pub slot: usize,
    pub id: String,
    pub ch: usize,
    pub plugin: Box<dyn Plugin>,
}

/// Every third-party plugin slot (inserts and instruments) of a session, with the channel count
/// [`MixEngine::sync`] prepares it for. Inactive and master tracks are included (they have strips).
pub fn instance_specs(s: &Session) -> Vec<InstanceSpec> {
    let main_ch = main_channels(s);
    let mut out = Vec::new();
    for t in &s.tracks {
        let ch = strip_channels(t, main_ch);
        for (i, ins) in t.mixer.inserts.iter().enumerate() {
            if let Some(ins) = ins
                && is_third_party(&ins.plugin)
            {
                out.push(InstanceSpec { track: t.id, slot: i, id: ins.plugin.clone(), ch, state: ins.state_bytes() });
            }
        }
        if let Some(ins) = &t.instrument
            && is_third_party(&ins.plugin)
        {
            out.push(InstanceSpec { track: t.id, slot: INSTRUMENT_SLOT, id: ins.plugin.clone(), ch: ch.max(2), state: ins.state_bytes() });
        }
    }
    out
}

/// A plugin made by [`create_instance`].
pub struct NewInstance {
    pub plugin: Box<dyn Plugin>,
    /// The plugin refused the stored state and starts from its defaults.
    pub refused_state: bool,
}

/// Creates a plugin (built-in or hosted), restores `state` (if any) and prepares it. Expensive
/// for third-party plugins: in realtime use, call it on the control thread.
pub fn create_instance(id: &str, state: Option<&[u8]>, sample_rate: f32, max_block: usize, ch: usize) -> Option<NewInstance> {
    create_instance_for(id, state, sample_rate, max_block, ch, false)
}

/// [`create_instance`] for an engine that renders offline (`offline`) or in realtime: the plugin
/// is told which before it is prepared ([`Plugin::set_offline`]).
pub(crate) fn create_instance_for(
    id: &str,
    state: Option<&[u8]>,
    sample_rate: f32,
    max_block: usize,
    ch: usize,
    offline: bool,
) -> Option<NewInstance> {
    let mut plugin = create_plugin(id)?;
    if offline {
        plugin.set_offline(true);
    }
    let refused_state = state.is_some_and(|st| !plugin.load_state(st));
    if refused_state {
        log::warn!("{id}: the plugin did not accept its stored state");
    }
    plugin.prepare(sample_rate, max_block, ch);
    Some(NewInstance { plugin, refused_state })
}

/// How often a strip's plugins were taken out of the signal path for putting out NaN or infinity.
/// Each stays out until the engine is next reset (playback starts or stops).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PluginFailures {
    /// It only grows.
    pub count: u32,
    /// The slot of the latest: an insert index or [`INSTRUMENT_SLOT`].
    pub last: usize,
}

impl PluginFailures {
    pub(crate) fn record(&mut self, slot: usize) {
        self.count = self.count.wrapping_add(1);
        self.last = slot;
    }
}

/// Decodes a recorded instrument's Ogg Vorbis file for [`soundcraft_dsp::library`].
pub(crate) fn decode_instrument(bytes: &[u8]) -> Option<(f32, Vec<Vec<f32>>)> {
    let (_, buffer) = craft_audio::decode(bytes, Some("ogg")).ok()?;
    Some((buffer.sample_rate as f32, buffer.channels))
}

/// A built-in plugin, else a hosted CLAP plugin (`clap:<id>`).
fn create_plugin(id: &str) -> Option<Box<dyn Plugin>> {
    // Tests never load real plug-ins; adopt a fake instead. Scanning the machine's plug-in folders
    // loads every installed plug-in in-process, and some never unload, so a test that reached the
    // real hosts would hang on a developer machine (CI has none installed).
    #[cfg(test)]
    if is_third_party(id) {
        return None;
    }
    soundcraft_dsp::library::set_decoder(decode_instrument);
    soundcraft_dsp::create(id)
        .or_else(|| soundcraft_clap_host::create(id))
        .or_else(|| soundcraft_vst3_host::create(id))
        .or_else(|| soundcraft_au_host::create(id))
}

#[cfg(test)]
mod recorded_instrument_tests {
    use std::time::Duration;

    fn render(name: &str, note: u8, blocks: usize) -> Vec<f32> {
        let mut p = soundcraft_dsp::create(&format!("lyfe_inst_{name}")).unwrap();
        p.set_offline(true);
        p.prepare(48_000.0, 512, 2);
        p.note_on(0, note, 100);
        let mut out = Vec::new();
        for _ in 0..blocks {
            let mut io = vec![vec![0.0; 512], vec![0.0; 512]];
            p.process(&mut io, 512);
            out.extend(io[0].iter().zip(&io[1]).map(|(l, r)| l + r));
        }
        out
    }

    /// The real recordings (built by tools/build_sounds.py) load and play. Skipped when they
    /// haven't been built on this machine.
    #[test]
    fn recorded_instruments_load_from_disk_and_play() {
        soundcraft_dsp::library::set_decoder(super::decode_instrument);
        for name in ["grand_piano", "cello", "drum_kit"] {
            if !soundcraft_dsp::library::available(name) {
                eprintln!("{name}: not built, skipped");
                continue;
            }
            let inst = soundcraft_dsp::library::wait(name, Duration::from_secs(60)).expect("loads");
            assert!(!inst.zones.is_empty(), "{name}");
            let out = render(name, if name == "drum_kit" { 38 } else { 60 }, 40);
            assert!(out.iter().all(|v| v.is_finite()));
            let loudest = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(loudest > 0.02 && loudest < 3.0, "{name} peak {loudest}");
        }
    }

    /// Every recorded instrument plays its notes in the right octave: the note's fundamental is
    /// there and nothing sounds an octave or a fifth below it. (Some timbres have louder upper
    /// harmonics, so the fundamental only has to be within 30 dB of the strongest.)
    #[test]
    fn recorded_instruments_play_in_the_right_octave() {
        soundcraft_dsp::library::set_decoder(super::decode_instrument);
        let mut bad: Vec<String> = Vec::new();
        for info in soundcraft_dsp::plugins::sampled::INFOS {
            let name = soundcraft_dsp::plugins::sampled::folder(info.id).unwrap_or_default();
            // Drums have no pitch; tubular bells (no audible fundamental) and the kalimba (its
            // neighbouring tines ring along) are inharmonic by nature.
            if matches!(name, "drum_kit" | "tubular_bells" | "kalimba") || !soundcraft_dsp::library::available(name) {
                continue;
            }
            let note = match name {
                "double_bass" | "tuba" | "bassoon" | "cello" | "trombone" => 45,
                "glockenspiel" | "xylophone" => 81,
                _ => 69,
            };
            let out = render(name, note, 30);
            let x = &out[4800..14400];
            let want = 440.0 * 2f32.powf((f32::from(note) - 69.0) / 12.0);
            let db = |hz: f32| 20.0 * level(x, hz, 48_000.0).max(1e-9).log10();
            let loudest = (1..=8).map(|k| db(want * k as f32)).fold(f32::MIN, f32::max);
            let (fund, below, fifth) = (db(want) - loudest, db(want / 2.0) - loudest, db(want * 0.75) - loudest);
            eprintln!("{name:16} fundamental {fund:+.0} dB, octave below {below:+.0} dB, fifth below {fifth:+.0} dB");
            if fund < -30.0 || below > -25.0 || fifth > -25.0 {
                bad.push(format!("{name}: fundamental {fund:.0} dB, octave below {below:.0} dB"));
            }
        }
        assert!(bad.is_empty(), "wrong octave: {bad:?}");
    }

    /// The amplitude of `hz` in `x` (Goertzel over a Hann window).
    fn level(x: &[f32], hz: f32, sr: f32) -> f32 {
        let n = x.len() as f32;
        let w = std::f32::consts::TAU * hz / sr;
        let (mut s1, mut s2) = (0.0f32, 0.0f32);
        for (i, v) in x.iter().enumerate() {
            let win = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n).cos();
            let s0 = v * win + 2.0 * w.cos() * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        (s1 * s1 + s2 * s2 - 2.0 * w.cos() * s1 * s2).max(0.0).sqrt() / n
    }
}
