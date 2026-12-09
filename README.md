# Rust GPT LMMS

An independent, original Rust + FLTK music workstation inspired by the LMMS pattern-oriented workflow. Version 0.1.0 is a functional prototype, not a port or a feature-complete LMMS replacement. No upstream LMMS source, assets, or trademarked branding are bundled.

## Quick start

1. Download the desktop artifact from a successful [GitHub Actions build](https://github.com/evalrjcom/rust-gpt-lmms/actions), extract it and run the executable.
2. The app opens a built-in demo. Choose **Pattern** or **Song**, then **Play**.
3. Click beat cells to toggle triggers. Click a track name to select it, and click piano-roll cells to add/remove notes on melodic tracks.
4. Toggle song-editor cells to place each track's repeating pattern across eight bars.
5. Select instrument, gain, pan, mute or solo for the selected track. Click Play again to apply changes to the audio snapshot.
6. Save/load native .rgm JSON projects, or export the chosen mode as a 44.1 kHz stereo 16-bit WAV.

## Build from source

Install stable Rust, CMake, and a C++ toolchain. On Windows use Visual Studio Build Tools with the Desktop Development with C++ workload. On Debian/Ubuntu install the system packages listed in .github/workflows/build.yml.

    cargo run --release
    cargo test --no-default-features
    cargo test

## Architecture

- src/lib.rs: bounded, versioned project model, deterministic synthesis, pattern and arrangement renderer, equal-power stereo panning, solo/mute, WAV export, unit tests.
- src/main.rs: FLTK desktop UI and Rodio playback; editing state stays on the UI thread, audio playback consumes a rendered snapshot.
- .github/workflows/build.yml: core tests and Windows/Linux desktop builds with downloadable artifacts.

## Implemented scope

Eight instrument tracks, four synthesized percussion voices (kick, snare, hat, clap), four melodic oscillators (sine, triangle, saw, square), 16-step sequencer, 24-pitch polyphonic grid, eight-bar pattern arrangement, per-track gain/pan/mute/solo, master gain, BPM, pattern/song loop and pause/resume, demo, project persistence, and WAV export.

## Known limitations and next milestones

Playback renders a snapshot on the UI thread; edits, tempo and mixer changes require restarting Play. Large dense arrangements may render slowly. Notes are fixed sixteenth-note cells, not draggable variable-length events. Each track has one reusable pattern; no audio recording, MIDI I/O/import, LMMS file compatibility, sample import, automation, plugin hosting, effects, or advanced mixer routing yet. New/Open/Demo replace the current project without an unsaved-change prompt. Windows/Linux GUI and audio device behavior must be validated on actual machines. The Linux executable depends on system libraries. This is original source; dependencies retain their own licenses.

See ROADMAP.md for planned development.
