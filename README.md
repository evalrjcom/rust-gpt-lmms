# Rust GPT LMMS — Hybrid Workstation

Independent Rust + FLTK DAW inspired by LMMS, FL Studio, REAPER and Ableton Live. This is not a port or an affiliated product.

## Download and run
Use the [releases page](https://github.com/evalrjcom/rust-gpt-lmms/releases). Extract the Windows x64 ZIP or Linux x64 tar.gz and run the executable. Linux requires the system audio and graphics libraries listed in the build workflow. The app starts with a demo; choose New for a blank project.

## Workstation
- Arrange/Piano: 16 tracks, 16 reusable one-bar patterns per track (A–P), 32 arrangement bars, 72 pitches (C1–B6). Use track/bar/pitch page selectors. Click steps/notes, drag note bodies or edges, right-click notes/clips to remove. Set velocity and note length before entering notes.
- Session: launch or stop individual clips or scenes, quantized to the next bar. The four visible scene rows come from the selected pattern bank. Select Pattern, Song or Session transport mode before playback.
- Instruments: procedural percussion, oscillators, triple oscillator, FM, ADSR, filter, delay; SF2 bank/preset browser and polyphonic synthesis. Load user-supplied SF2 files up to the documented pool limit.
- Audio editor: up to four clip slots per track, trim/fade, placement, pitched sample playback and offline WSOLA warp to one, two or four bars. Original audio retained when warping. Each source/warp is limited to 30 seconds; the combined embedded audio pool is limited to 240 seconds.
- Mixer: 16 channels, gain/pan/mute/solo, peak meters, two buses, EQ, compressor, reverb sends, master processing, gain/pan automation. WAV and individual stems export.
- MIDI/Record/Compose: MIDI note audition and quantized input capture, first available MIDI device, default microphone capture up to 30 seconds, virtual keyboard, chord detection and three accompaniment templates. MIDI pattern import uses the first bar; song import maps melodic channels and common percussion, quantizes to the grid and deduplicates patterns. Excess notes, tracks or unique bars are reported.
- LMMS import: partial MMP/MMPZ instrument-track note import with tempo, gain, pan and mute/solo. Unsupported instruments use a sine fallback; external assets, plugins, automation and nested beat/bassline structures are not loaded.
- Projects: native RGM, backward migration, embedded PCM and SF2 media (64 MiB SF2 pool; 160 MiB serialized project cap), atomic replacement saves and up to 64 undo edits. New/Open/Demo/Close confirm unsaved edits. A local recovery snapshot is saved every 60 seconds when edits are unsaved and restored only after confirmation. Use one instance at a time; recovery is not a replacement for regular manual saves.

## Build and tests
Install stable Rust, CMake and a C++ toolchain. On Linux install libraries in the GitHub Actions workflow. Run cargo run --release, cargo test --no-default-features and cargo test. On Linux run xvfb-run -a target/release/rust-gpt-lmms --smoke-test to cycle the nine editor views without an audio device. CI builds and packages both operating systems, with checksums.

## Release candidate limitations
Fixed grid and track/pattern bounds, same-track clip movement, offline not real-time warp, no transport-synchronized overdub/input monitoring, limited MIDI controls, no external CLAP/VST3 host, no plugin GUI or state recall. Imports are lossy. No physical audio/MIDI or third-party plugin compatibility certification. See ROADMAP.md for stable 1.0 gates.
