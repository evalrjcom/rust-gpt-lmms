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
- MIDI/Record/Compose: MIDI note audition and quantized input capture, first available MIDI device, default microphone capture up to 30 seconds, next-bar overdub arming in running Song mode, optional low-volume headphone monitoring, virtual keyboard, chord detection and three accompaniment templates. MIDI pattern import uses the first bar; song import maps melodic channels and common percussion, quantizes to the grid and deduplicates patterns. Excess notes, tracks or unique bars are reported.
- LMMS import: partial MMP/MMPZ instrument-track note import with tempo, gain, pan and mute/solo. Unsupported instruments use a sine fallback; external assets, plugins, automation and nested beat/bassline structures are not loaded.
- Projects: native RGM, backward migration, embedded PCM and SF2 media (64 MiB SF2 pool; 160 MiB serialized project cap), atomic replacement saves and up to 64 undo edits. New/Open/Demo/Close confirm unsaved edits. A local recovery snapshot is saved every 60 seconds when edits are unsaved and restored only after confirmation. Use one instance at a time; recovery is not a replacement for regular manual saves.

## Build and tests
Install stable Rust, CMake and a C++ toolchain. On Linux install libraries in the GitHub Actions workflow. Run cargo run --release, cargo test --no-default-features and cargo test. On Linux run xvfb-run -a target/release/rust-gpt-lmms --smoke-test to cycle the nine editor views without an audio device. CI builds and packages both operating systems, with checksums.

## Release candidate limitations
Fixed grid and track/pattern bounds, same-track clip movement, offline not real-time warp, bar-boundary capture is not calibrated for device latency or clock drift; no punch-in/out or take lanes, limited MIDI controls, no external CLAP/VST3 host, no plugin GUI or state recall. Imports are lossy. No physical audio/MIDI or third-party plugin compatibility certification. See ROADMAP.md for stable 1.0 gates.

## Recording in RC3
Choose an empty audio clip slot on the desired track. In Song mode start playback, then Record microphone to arm the next bar. The audio render clock triggers capture; the resulting clip is placed at that bar. With playback stopped, recording begins immediately at the first bar of the visible page. Stop recording or Stop transport to finish; a full 30-second take finishes automatically. Enable headphone monitoring explicitly before arming (default off, fixed 20% volume). Do not monitor with speakers. The queue is bounded and resampled by Rodio; dropouts or physical input/output latency and independent hardware clock drift are not compensated. Bar alignment is approximate to the input callback and output buffering; verify with a hardware loopback before relying on phase-accurate overdubs. No input device is accessed until Record is pressed.

## RC4 release verification
The Linux CI virtual audio smoke test drives the actual Rodio output path with an ALSA null device and checks signal, transport, capture arming and pause/resume/stop. Integration tests exercise expanded project save/load, embedded/warped PCM, automation and routing, deterministic render, WAV metadata, stem duration and overwrite protection, and MIDI interchange on the last arrangement bar. These checks are not substitutes for physical audio-device or MIDI-controller tests.

## RC5 experimental offline CLAP effects
In Audio editor, select an existing clip and choose Process clip with CLAP effect. Explicitly choose a trusted .clap file and approve loading. The app scans in a separate worker process and renders one selected default-parameter stereo effect at 44.1 kHz, then replaces the selected clip with the rendered PCM; Undo restores the original. No plugin loads from project files, no automatic directory scanning, no native editor, no plugin parameters/state, no latency/tail compensation, no realtime inserts or plugin instruments. A worker timeout or failure leaves the clip unchanged. A worker process is **not** a security sandbox; native plugins have the same permissions as the user. Only use trusted installed plugins. A repository-owned half-gain fixture tests the lifecycle and sample output on Windows and Linux; do not interpret the fixture as third-party compatibility validation.

## RC6 export and release verification
WAV export now streams to an adjacent temporary file and atomically installs the completed output, rather than holding a full-song float buffer. Failed exports retain any existing destination; stem files use no-clobber installation. A dense 16-track, two-bar render stress check runs on both platforms, verifying sample bounds and duration, and reports render speed on Linux. This measures offline rendering, not calibrated real-time device latency. CI uploads a combined checksummed release bundle as an Actions artifact before attempting to publish a GitHub release. If publication is denied, download the verified-release-bundle artifact from the successful build jobs/publish run; repository release permissions may need attention. Do not interpret a 403 as a compiler failure.

## RC7 CLAP parameters and presets
The offline effect dialog enumerates up to 256 writable, visible parameters (first 24 shown), accepts ID=value overrides, validates ranges and stepped values, and mixes dry/wet audio. Save/load a .rgpreset containing the plugin ID, parameter values and wet mix. Presets do not store executable paths; explicitly select and trust the plugin first. These are parameter presets, not opaque native plugin state or real-time automation. The fixture verifies parameter delivery, wet mixing and invalid-value rejection. No third-party plugin compatibility is implied.
