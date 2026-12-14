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
| 7. Synths | Partly: 808 Bass, subtractive synth, sampler and rack presets. Missing: Flow Synth macro instrument |
| 8. Automation and controllers | Mostly there: automation. Missing: link-to-controller, MPE |
| 9. Plugins and browser | Mostly there: VST3/CLAP/AU hosting. folder-based sample browser with filename key/BPM tags; audio analysis remains open |
| 10. Audio editor and stretch | Partly: time stretch/warp. Missing: pitch correction, Slice Lab |
| 11. Lyfe Synch UI polish | Missing: Beginner/Standard/Pro modes, onboarding, command palette, Lyfe theme |
| 12. Release 1.0 | Later |

## Done: Beat mode (Lyfe Music 0.22)

The Beat window (opens first; F5 from the Mixer; the purple **Beat** button on the menu bar):

- **Channel rack** with a step sequencer: 1–128 steps per pattern, per-step velocity (wheel) and
  pitch (Shift+wheel), paint by dragging, fill every 1/2/4/8 steps, shift, clear, mute (click the
  light) and solo (right-click it), pan and volume knobs, rename, change sound, delete.
- **Sounds**: Drum Synth voices (kick, snare, clap, hats, toms, crash, ride), a synth, and the
  Sampler. Drop audio files on the rack to make sample channels.
- **Piano roll** for synth and sample channels: draw, move, resize and delete notes; note length;
  scale highlighting; chord stamp (major, minor, seventh); the channel's steps shown as ghosts.
- **Patterns**: list, new, clone, rename, colour, delete; Pattern mode loops the one you edit.
- **Playlist**: click to place the current pattern, drag to move, Ctrl+drag to copy,
  right-click to remove, click the ruler to jump there, Ctrl+wheel to zoom; Song mode plays it.
- **Swing**, tempo, a mixer strip per channel with meters, and **Export** (the whole song through
  the Bounce dialog).
- **Templates**: Trap, House, Boom Bap, Lo-fi and Afrobeats starter beats.
- Every edit is one Undo step; beats save and autosave inside the project.

How it works: `crates/engine/src/beat.rs` keeps the beat in the session and writes it as MIDI
clips on one Instrument track per channel, so the mixer, plugins, bounce and recording all apply.
UI: `crates/ui-egui/src/beat_window.rs`. Tests: `beat_tests.rs`, `beat_window_tests.rs`.

## Beat sounds in 0.23

- Choose **Add channel → 808 Bass**, or start a **Trap** template for a bassline with a slide.
- Right-click a step to set its gate length. On an 808 step, **Slide into this step** connects it to the previous note. In the 808 piano roll enable **Draw slide notes**, or Shift-right-click an existing note. Slide notes have a diagonal mark.
- Right-click an 808, synth or drum channel name and choose **Sound presets** to change its tone.
- Open **Sample browser**, choose a sample-pack folder, and click a sound to add it to the rack. Open subfolders or use **Up** to navigate. Type, musical key and BPM are inferred from filenames such as `Kick_F#min_145_BPM.wav`. Untagged tempo and key stay blank.
- (0.23.1) Click **Play** next to a sample to listen before adding it. Click **Stop**, or close the browser, to end the preview. The preview uses its own output stream (`crates/playback/src/preview.rs`) and does not pass through the mixer. Files over 30 MiB are not previewed.

## Drop sounds on patterns, and a clear Snap to scale, in 0.32.1

- Drag a sound from the browser onto the Patterns panel: a new pattern with just it. Instruments open their piano
  roll; drums play once on step 1 and open the rack.
- Drag a sound onto a pattern (in the list, or its clip in the playlist) to add it there, however many instruments
  the pattern has. It used to swap a lone instrument and refuse the rest; swapping is now only on the rack's rows.
- Drag a sound onto a track's name in the playlist: it goes after that track's last clip.
- A pattern started from one sound shows only its own instruments in the rack, with "Show all" for the others
  (`Pattern::only` in `crates/engine/src/beat.rs`).
- Fixed: Snap to scale was a checkbox whose box could not be seen, so off looked like on. It is now a button that
  says On or Off, and the outline in the grid shows the key a note will really land on. Other checkboxes have outlines.

## Instruments that sound real, and effects that work, in 0.32

- Every recorded instrument rebuilt from better recordings (`tools/build_sounds.py`, `tools/sound_dsp.py`): the
  grand piano has 6 strengths of strike, the sound of its keys and dampers coming up, and true sustain;
  neighbouring keys match in loudness and tuning; held notes loop without clicks.
- New: Wurlitzer, Electric Grand, Pianet, Solo Cello, Nylon, Electric and Bass Guitar, Upright Bass, Alto Sax.
- Playing harder is brighter as well as louder. Room and Width on every instrument; vibrato, tremolo, drive, motor
  and key noise where the real thing has them.
- Seven channel effects made for this window (`crates/dsp/src/plugins/fx.rs`): EQ with a DJ filter, Punch,
  Distortion, Chorus, Delay in time with the song, Reverb (room, studio, hall, plate, cathedral) and Loudness.
  Each is heard as soon as it is on; echoes, reverb and chorus are
  added to the instrument instead of turning it down.
- Turning a knob switches its effect on. Effects go in the right order by themselves
  (`crates/engine/src/channel_fx.rs`), and the ones from older projects or the full list show their knobs too.
- A keyboard under the channel settings plays the channel, effects included, without pressing Play; so do the piano
  roll's keys and notes, and a sound is heard once when you pick it (`beat_keys.rs`).
- Stop lets echoes and reverb ring out. Pan keeps a stereo sound's width.

## Click the ruler to play from there, in 0.31.2

- Fixed: clicking the bar numbers above the playlist (or the piano roll) did nothing. A click or drag there now moves the green playhead, and Play starts from that spot.

## Channel settings fit the window, in 0.31.1

- Fixed: the channel settings ran off the screen in one long row. Its boxes now wrap onto new rows inside the window at any size, the sound list stays on the right, and long knob names no longer run together.
- A drum channel shows only its own drum's knobs (a Kick shows Level, Tune and Decay, not every drum's).

## Bring in FL Studio projects, instrument settings, a real mixer, in 0.31

- Drop files on the window: audio on the playlist lands in that cell (anywhere else it becomes a channel), a MIDI file becomes a new pattern (placed where it was dropped), and an FL Studio project (.flp) is rebuilt as the beat. File > Import does the same with a file picker, and File > Open takes .flp and .mid too.
- FL Studio import: channels, patterns (steps stay steps, melodies become piano-roll notes), the playlist and the tempo come across. FL's plugins can't play here, so each instrument gets the closest built-in sound by its name; samples load when their files are found (FL's factory and user folders, or next to the project). Read FL 12 to FL 2024 projects (all 40 FL Studio 2024 demo songs load). One Undo brings the old beat back.
- Clicking a channel in the rack opens its settings: volume and pan, the instrument's own controls in sections (Amp, Filter, ...), quick Delay / Reverb / Chorus / Limiter with on/off switches, and a list of sounds of the same family to switch to (notes stay).
- The mixer: the Master first, then a track per channel; click a track to see its ten effect slots on the right. Click a slot to pick an effect by category, the light switches it on and off, and + opens its knobs.
- Piano roll: a Full screen button (the choice is remembered next time); Ctrl+drag draws a box that selects the notes in it; 30 scales with a root-note picker, and "Snap to scale" so drawn notes land in key.
- Fixed: a symbol that isn't in the app's font would have crashed the new effect slots.

## Swap sounds, select notes, move the playhead, in 0.30

- Drag a sound from the browser onto a channel in the rack: it pulses with "Swap to ...", and letting go swaps the instrument while keeping every step and note.
- Piano roll: Ctrl+A selects every note; Ctrl+click picks notes; dragging one moves (or stretches) the whole selection; Delete removes it; Escape or a click on empty grid lets go.
- Ctrl+mouse wheel zooms the playlist and piano roll (it never actually worked before); pressing the wheel and dragging moves around both.
- Click or drag along the playlist's or piano roll's ruler to put the playhead anywhere; the piano roll shows it while stopped too.
- Fixed: renaming a pattern or channel no longer gets stuck in the name box. Enter or a click elsewhere keeps the name; Escape cancels.

## Saved beats open again, in 0.29.1

- Fixed: a saved project whose beat was bigger than about 4 KB (most real beats) opened as "This project has no beat yet". The file always held the whole beat; it was cut off while being read. Projects saved before the fix open with their beat.
- If a beat ever can't be read, the window now says so instead of offering to start over as if the project were empty.

## Drag from the browser, in 0.29

- Drag any sound or sample from the browser onto the playlist: it gets a channel and a pattern of its own, placed where you let go. Instruments open their piano roll; one-shots play once at the start.
- Drag onto the channel rack to just add a channel. Clicking a sample plays it; clicking a built-in sound still adds it to the rack.
- Clicking a clip or pattern no longer pops up the channel rack: only the Rack button (or F6) does. Double-clicking a clip still opens the piano roll.

## A piano roll you can see, in 0.28

- Bigger notes by default (20 pt rows, 40 pt steps) with Zoom and Rows buttons and Ctrl+wheel zoom.
- Switch the instrument from the top of the piano roll: the ones with notes in this pattern first, then all of them.
- A velocity lane under the grid: click or drag a note's stem to set how hard it plays (a chord moves together).
- Draw, Paint (drag to lay a run of notes) and Delete (click or drag over notes) tools.
- A quiet hint line spells out the chosen scale's notes and names the notes a chord stamp will place; outlines show them under the pointer before you click. Scale keys are tinted on the keyboard too.
- The playlist's track names and bar ruler stay pinned while you scroll; tracks in use get a dot.

## One workspace, FL-style, in 0.27

- Lyfe Music is only the pattern workspace now: the Studio (Edit) and full Mix windows are never
  shown (their code stays for its unit tests).
- The playlist fills the window, with numbered tracks to the bottom, beat lines and shaded
  four-bar groups. The channel rack, piano roll and mixer open as movable windows over it:
  click a clip or pattern for the rack, double-click a clip for its piano roll; F5 playlist,
  F6 rack, F7 piano roll, F8 browser, F9 mixer.
- Four themes: Dark (slate grey), Light, Lyfe Synch Dark (navy, pastel blue and pink) and
  Lyfe Synch Light. Piano-roll notes are solid and named, in the theme's accent.

## Real recorded instruments in 0.26

- 32 multi-sampled instruments recorded from real players (CC0 VCSL and VSCO-2-CE): Grand,
  Upright and Lofi Piano, Electric Piano, Harpsichord, Pipe Organ, Clavinet, solo and section
  strings, pizzicato, harp, brass, woodwinds, sax, harmonica, mallets, bells, kalimba, dulcimer
  and an acoustic drum kit with 23 pieces.
- Each is its own plugin (`lyfe_inst_<name>`), so Studio's instrument picker lists them by family
  and the Beat browser, Add menu and channel Sound menu show every one by name.
- Velocity layers, round robins, sustain loops, the sustain pedal, one-shot ringing and hi-hat
  choke; Tone, Release, Velocity and a Lofi control (tape wobble, hiss, saturation).

## Piano roll, instruments and menus in 0.25

- The piano roll docks under the playlist (drag its top edge to resize) instead of floating over the whole window.
- No last bar: the grid always runs past the pattern's end, and drawing there makes the pattern longer (up to 999 bars). The step sequencer keeps its own length. Sticky keyboard and bar ruler, a playhead, and a pink line where the pattern ends.
- Lyfe Keys, a built-in modelled instrument (no samples): Grand Piano, Lofi Piano, Violin and Nylon Guitar, in the browser, Add menu, + Add channel and the channel's Sound menu.
- The Beat window has its own menu bar: File, Edit, Add, Patterns, View, Options, Help. The Studio window keeps the full studio menus.

## Lyfe look in 0.24

- Lyfe Music always opens in the Beat window. Older settings move to the **Lyfe** palette once (`UiState::lyfe_look`, set in `apps/soundcraft/src/main.rs`).
- Three palettes: **Lyfe** (pastel blue and pink), **Light** and **Dark**, plus System. Pick one from the Theme dropdown in the Beat top bar or in Setup › Preferences › Display. The Studio colours are `Tokens::LYFE` in `theme.rs`; the Beat colours are `Pal` (`DARK`, `LIGHT`, `LYFE`) in `beat_window.rs`.
- The layout follows the classic pattern-DAW layout: top bar (Pattern/Song, transport, BAR and BPM counters, swing, pattern picker) and panel toggles (**Browser**, **Rack**, **Piano**, **Mixer**). Left to right: browser, channel rack, patterns, playlist. The mixer is along the bottom. Each part is a rounded card.
- **Browser** (left): Instruments (click to add a channel), Samples (the sample library, listen with ▶; the folder is remembered in `UiState::sample_folder`), and Starter beats. It opens by itself on windows at least 1700 points wide.
- Lit steps are blue in the blue groups of four and pink in the pink ones. New patterns start Lyfe blue, then pink.

## Next milestones

1. **Playlist+**: audio and automation clips on playlist lanes, clip length (cut a pattern short or
   loop it), markers, multiple arrangements.
2. **Recording**: choosing the audio interface and buffer size, MIDI from a keyboard into patterns.
3. **Lyfe polish**: Beginner/Standard/Pro modes, onboarding ("first beat in 5 minutes"), command
   palette, translations of the Beat window.
