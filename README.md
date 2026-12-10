# Rust GPT LMMS — Hybrid Workstation

Independent Rust + FLTK music workstation combining pattern-based sequencing, linear clip arrangement, live session launching and a channel mixer. Inspired by LMMS, FL Studio, REAPER and Ableton Live; not affiliated with or a port of any of them.

## Quick start
Download the latest successful prerelease from [Releases](https://github.com/evalrjcom/rust-gpt-lmms/releases). The demo opens automatically.

- Arrange / Piano: choose pattern A–D, edit the channel rack and piano roll; select a track by name. Place a pattern on the song timeline with a click; drag an occupied clip to an empty bar in the same track. Right-click occupied clips to remove them.
- Piano roll: set note length in sixteenth-note steps and velocity before creating notes. Drag a note's starting cell to move it. Right-click starting cell to erase. Notes cannot extend beyond the pattern. Copy to next replaces the next pattern on the selected track (undoable).
- Pattern mode plays the selected pattern bank across tracks. Song mode plays individual placed clips. Session mode plays queued clips; choose Session in transport, enable Loop and Play, then use Session clips view to launch/stop individual clips or whole scenes. Launch requests apply on the next bar; stopping transport stops all sound.
- Mixer: eight channels with live pre-master voice peak indicators, gain, pan, mute and solo. Master controls remain on top. Instruments include original percussion, four basic oscillators, triple oscillator and FM.
- New/Open/Save use native .rgm JSON projects; old projects load as pattern A. Export WAV renders the chosen mode (one bar for pattern/session or full song). Undo/redo up to 64 edits.

## Build
Install stable Rust, CMake and a C++ toolchain. On Linux install the system dependencies in the CI workflow. Run `cargo run --release`, `cargo test --no-default-features` and `cargo test`. Windows and Linux packages are created by GitHub Actions after both builds and core tests pass.

## Scope and limitations
Eight tracks, four one-bar patterns per track, eight-bar arrangement, 24 pitches and sixteenth-note resolution. The triple oscillator and FM are fixed timbres rather than full editable instrument panels. Meters display peak individual voice contribution, not calibrated channel-summed RMS. Clip moves are within one track, no cross-track routing or drag-copy yet. Session launch is bar-quantized; transport mode/loop changes require restarting playback. WAV export is synchronous, no audio clips/recording, sample import, MIDI hardware, time-stretching, automation, plugin hosting or compatibility with other DAW projects yet. No hardware audio validation is claimed. New/Open replace unsaved changes without a confirmation dialog. See ROADMAP.md.

## v0.4 audio and instruments
Select a track, Import WAV, then Audio editor. One embedded mono/stereo WAV up to 30 seconds per track, resampled to stereo 44.1 kHz. Click a timeline cell to place the clip in Song mode; edit non-destructive trim and fades or toggle sample instrument for pattern triggering (one-shot, fixed pitch). Instrument FX exposes ADSR for melodic synths, a one-pole low-pass and 300ms feedback delay per channel. Export stems writes eight individual WAVs to a chosen empty destination (existing files are not overwritten). Song length includes audio placement but remains capped at eight bars; longer audio is truncated at the song boundary. Existing clips are latched until the next launch. Stem sums are not identical to the saturated master. WAV import/export is synchronous. Projects embed PCM and can be large. Microphone recording and MIDI are not in this release.

## v0.5 MIDI, recording and composition
Open MIDI - Record - Compose. Import a standard MIDI file into the selected melodic track/pattern (first bar only, 16th-note quantization, C3–B4; percussion ignored). Export MIDI for Pattern, Song or Session. Connect MIDI input toggles the first available hardware port. Incoming notes audition the selected synth; armed MIDI capture writes note starts at the playhead with the selected note length, not performed release durations. Pitch bend changes audition pitch ±2 semitones; CC1 is mapped to audition attenuation, not vibrato. The virtual keyboard auditions synths. Record microphone starts the default input and stops at 30 seconds of captured data; click Stop recording to embed the clip on the originally selected channel, at bar one. No live input monitoring or transport-synchronized recording yet. Three original progression/groove templates generate eight-bar songs in a selected key; Undo restores the prior project. Save uses a temporary file and replacement in the destination directory.
