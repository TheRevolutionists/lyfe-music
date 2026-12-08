# Lyfe Music roadmap

Lyfe Music is built on SoundCraft (open source, MIT OR Apache-2.0), which brings a working Rust DAW:
multitrack editing, a mixer with inserts, sends, sidechains and automation, VST3/CLAP/AU plugin hosts,
MIDI editing, recording with take playlists, bounce and freeze, loudness meters, undo and autosave.
SoundCraft works like a linear, Pro Tools–style studio. Lyfe Music's job is to make it the DAW in the
Lyfe Synch DAW Build Spec: pattern-first like FL Studio, a first beat in five minutes, and still
complete enough to finish and master a release.

The 0.3 Lyfe Music (ChatGPT's step sequencer, piano roll, instruments, stems and MIDI export) is kept in
`lyfe-studio/prototypes/lyfe-music-0.3/` as the reference for the beat-making features below.

## Where the spec stands (Lyfe Music 0.21)

| Spec milestone | Status |
|---|---|
| 1. Engine foundation | Mostly there: engine, transport, tempo map, mix graph, metronome, WASAPI output. Missing: choosing the audio interface and buffer size, ASIO |
| 2. Channel Rack and sequencer | **Missing: the main gap.** Port the 0.3 step sequencer as a Channel Rack with patterns |
| 3. Piano roll | Partly: MIDI editor with velocity lane and quantize. Missing: ghost notes, scale highlight, chord stamp, slide notes (port from 0.3) |
| 4. Playlist | Partly: linear tracks, clips, markers, tempo. Missing: pattern clips, multiple arrangements |
| 5. Mixer | Mostly there: inserts, sends, sidechain, metering, effects |
| 6. Recording | Mostly there: audio recording, take playlists. Missing: MIDI recording from a controller |
| 7. Synths | Partly: built-in synths and sampler. Missing: 808 Engine, Flow Synth macro instrument, preset browser |
| 8. Automation and controllers | Mostly there: automation. Missing: link-to-controller, MPE |
| 9. Plugins and browser | Mostly there: VST3/CLAP/AU hosting. Missing: smart sample browser (kicks, 808s, by key/BPM) |
| 10. Audio editor and stretch | Partly: time stretch/warp. Missing: pitch correction, Slice Lab |
| 11. Lyfe Synch UI polish | Missing: Beginner/Standard/Pro modes, onboarding, command palette, Lyfe theme |
| 12. Release 1.0 | Later |

## Next milestone: Beat mode

The first Lyfe-only milestone, and the one that makes this an FL-style DAW:

1. **Channel Rack**: channels (sampler or instrument), volume, pan, mute, solo, mixer routing, colours.
2. **Step sequencer**: 1–64 steps per channel, per-step velocity and pitch, swing, fill and shift tools.
3. **Patterns**: unlimited patterns per project, named and coloured, clone, play in a loop.
4. **Pattern clips**: patterns placed on the existing timeline as clips; editing a pattern updates every clip.
5. **Starter kit**: the 0.3 synthesized drum sounds, so a new project plays a beat immediately.
6. **Beat workspace**: one click switches the window to rack + pattern view.

Engine rule from the spec: nothing on the audio thread allocates, locks, logs or touches disk.
Each feature ships with tests, undo, and project save/load.
