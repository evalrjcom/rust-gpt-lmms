# Changelog

## 1.0.0-rc.31 — consolidated corrective audit candidate
- Allocate distinct melodic MIDI channels, reject excess active melodic tracks and sequential MIDI format 2, bound input reads and atomically install MIDI exports.
- Prevent invalid clip trim ranges and nonfinite sample positions from causing panic or invalid audio; reject incomplete/unsupported PCM and define the single-window stretch case.
- Require all selected independent plugin processing checks and reject ambiguous native identities in CI; add regression tests for qualification, MIDI and audio media.
- Add package-bound physical hardware acceptance reporting; no physical results claimed. Candidate requires new CI and physical qualification before stable publication.

## 1.0.0-rc.30 — consolidated cross-platform qualification
- Require all six independent processing and native editor/preset recall checks on Windows as well as Linux.
- Use the fixed upstream DISTRHO v1.7 Windows x64 archive, log its SHA-256, and select only the named test plugins.
- Include distinct platform-specific qualification reports in both packages.


## 1.0.0-rc.29 — VST3 messaging and strict native editor qualification
- Host-created VST3 message/attribute objects with bounded payloads and ownership tests.
- Preserve explicit edits without reapplying untouched controller parameters.
- Require all named independent plugin editor configurations to pass.


## 1.0.0-rc.28 — consolidated native editor qualification
- Embedded CLAP fallback and Linux POSIX FD service.
- VST3 frame resize and bounded Linux run-loop callbacks.
- Independent native editor lifecycle and preset recall qualification.


## 1.0.0-rc.27 — consolidated independent instrument corrections
- Mono/stereo instrument negotiation and dual-mono routing in CLAP/VST3.
- CLAP MIDI 1.0 note dialect with preserved offsets.
- Require independent instrument processing in both formats; report identity collisions and fail closed on mismatched relink names.


## 1.0.0-rc.26 — independent compatibility qualification
- Bounded native third-party effect render/stream and instrument stream qualification with per-class diagnostics.
- Require independent CLAP and VST3 effect success on Linux; preserve exact compatibility evidence with packages.


## 1.0.0-rc.25 — consolidated device and release reliability
- Explicit input/output device selection with calibration and monitor reset.
- Raw clip source WAV export and no-clobber PCM round-trip regression.
- MIDI all-notes-off/reset and note-off cleanup across track switches.
- Shared per-candidate dependency lock, packaged Cargo.lock and tested SHA verification.


## 1.0.0-rc.24 — consolidated qualification tools
- Generate a no-clobber calibration click WAV and estimate signed loopback offsets from two aligned WAV files; explicit correction.
- Select MIDI input port; release held notes on manual disconnect.
- Mixed CLAP/VST3 rack persistence and automated full-mix integration test on both platforms.


## 1.0.0-rc.23 — consolidated automation and recording correction
- CLAP sample-offset parameter events in effect and instrument streams, and offline clip render.
- Graphical native automation point editor for CLAP and VST3.
- Manual signed overdub correction, exact sample-offset and correction regressions.


## 1.0.0-rc.22 — consolidated VST3 controller/editor and qualification
- VST3 controller discovery, initialization and connections; normalized parameter queues and bounded combined preset state.
- Stopped-transport generic and experimental fixed-size native editor; apply/cancel project settings.
- Native controller round-trip and parameter delivery fixture; packaged hardware acceptance protocol.


## 1.0.0-rc.21 — combined VST3 rack
- Correct interface ID pointer signedness and fixture identity comparison.
- Persistent VST3 effect and instrument workers with sample-offset events, shared latency-aligned native rack and export.
- Saved format-aware rack and trusted relinking, bounded component state restoration.
- Cross-platform effect, instrument, state, live and full mix fixtures.


## 1.0.0-rc.20 — experimental VST3 offline effect
- Trusted VST3 binary/bundle scan and class identity validation using pinned Rust bindings.
- Offline stereo processing, bounded fixed latency compensation, wet mix and undoable clip render.
- Original native VST3 fixture and cross-platform worker integration regression.


## 1.0.0-rc.19 — native floating editor
- Stopped-transport floating CLAP GUI worker, timer/main-thread callbacks and parameter flush.
- Apply/cancel native editor state into portable saved rack; failure leaves prior settings.
- Deterministic native GUI ABI fixture and state regression.


## 1.0.0-rc.18 — portable saved native rack
- Save native rack identity, routing, bypass and bounded presets with project/recovery; never save executable paths.
- Explicit trusted relink, ID verification and unresolved-plugin playback/export protection.
- Legacy migration, undo/redo compatibility and project round-trip/validation tests.


## 1.0.0-rc.17 — responsive export jobs
- Run WAV and stem exports off the GUI thread using immutable snapshots and parent-owned staging.
- Single export job, elapsed-time cancel button, bounded worker timeout and reaping.
- Atomic WAV installation, no-clobber stem publication and cancellation regression tests.


## 1.0.0-rc.16 — native instrument rack and stems
- Independent native instrument key gates across channel targets.
- Trusted native instrument state and parameter presets, inactive parameter flush.
- Plugin-inclusive track stems, staged rendering and atomic no-clobber publication.
- Two-instrument, preset and stem sample regression tests.


## 1.0.0-rc.15 — native instrument full mix
- Persistent instrument blocks shared by playback and latency-aligned rack export.
- Direct MIDI and virtual keyboard note input during playback; held-note cleanup.
- Native fixture full-mix sample comparison.


## 1.0.0-rc.14 — sequenced live CLAP instrument
- Session-only native instrument target, persistent sample-offset polyphonic note stream and latency-aligned built-in fallback.
- Channel gain/pan and bus routing preserved; explicit export rejection while live native instruments are enabled.
- Native fixture note stream regression across blocks.


## 1.0.0-rc.13 — multiple native inserts
- Dedicated Windows export worker stack; up to four simultaneous native inserts with independent bypass and latency alignment.
- Multi-channel/master float streaming export with temporary files and atomic failure protection.
- Regression test for multi-channel/master rack processing and duplicate target rejection.


## 1.0.0-rc.12 — aligned channel insert
- Fix RC11 preset dialog return type.
- Split post-fader channel rendering and final mix; delay routing and automation metadata alongside audio.
- Select a native effect on a channel or master; latency-aligned live and stereo export routing.
- Regression coverage for unaffected channels, buses, sends and channel output length.


## 1.0.0-rc.11 — live preset recall and master export
- Load path-free CLAP parameter/native state presets into the explicitly authorized master worker.
- Wet mix and stereo WAV master export share the persistent float processing path; fixed latency compensation, streamed samples and atomic destination install.
- Native fixture checks sample-equivalent export and failure preservation.


## 1.0.0-rc.10 — experimental live master CLAP insert
- Persistent stereo CLAP worker, fixed-size float protocol, bounded nonblocking audio queues.
- Latency-aligned dry bypass/fallback and worker timeout/reaping; session-only master preview.
- Persistent native fixture stream, full parent/worker pipeline fixture and queue deadline tests; independent failure flags for restarted workers.


## 1.0.0-rc.9 — offline CLAP instruments
- Render selected patterns through a trusted stereo CLAP instrument into an undoable audio clip.
- Sample-offset note events, note length, velocity, swing, and fixed latency alignment.
- Original instrument fixture and timing/polyphony regression tests.


## 1.0.0-rc.8 — native CLAP state and fixed latency
- Bounded native state save/load, backward-compatible presets and explicit state trust confirmation.
- Offline fixed latency compensation for wet/dry processing; reject changing or excessive latency.
- Delayed gain fixture tests sample alignment and native state recall.


## 1.0.0-rc.7 — CLAP parameter presets
- Enumerate visible writable parameters; validate ID, range and stepped values.
- Deliver parameter events, dry/wet mixing and reusable path-free parameter presets.
- Extend native fixture test for parameter delivery, wet mix and invalid values.


## 1.0.0-rc.6 — streaming export and release reliability
- Atomic streamed WAV export, no-clobber stems, failure preservation and sample-equivalence tests.
- Cross-platform dense 16-track offline render stress check.
- Independently preserved checksummed release bundle for publication failures.


## 1.0.0-rc.5 — experimental CLAP offline processing
- Explicit trust prompt, per-file descriptor scan and separate worker for default-parameter stereo effect rendering.
- Bounded PCM, timeout, finite-output validation, lifecycle cleanup, undoable clip replacement.
- Original native CLAP test fixture and cross-platform worker integration tests.
- No realtime inserts, VST3, plugin GUI, state recall or latency/tail compensation yet.


## 1.0.0-rc.4 — integration and release verification
- Idempotent queued capture completion avoids inadvertent microphone restart.
- Linux virtual output smoke test verifies actual output stream, meter, clock, next-bar gate and transport controls.
- Integration tests for persisted audio and routing, deterministic rendering, WAV/stems and MIDI song interchange.


## 1.0.0-rc.3 — recording and monitoring
- Next-bar capture arming from the Song render clock, correct take placement and automatic 30-second completion.
- Explicit opt-in headphone monitoring with bounded stereo queue, silence on underrun and fixed low gain.
- Prevent conflicting transport/project operations while capture is armed; confirm replacement of occupied clip slots.
- Three desktop unit tests for arming, bounded capture and monitor queue behavior. Physical latency and clock drift are not calibrated.


## 1.0.0-rc.2 — recovery safety
- Exit without touching an existing recovery snapshot if recovery is cancelled or cannot be parsed.
- Release the shared playback mutex before writing the autosave snapshot.
- Add round-trip and invalid-snapshot regression coverage.

## 1.0.0-rc.1 — release candidate
- Scrollable resizable desktop viewport, unsaved-change confirmation and local 60-second recovery snapshots.
- Validated immutable playback updates; no project-wide validation on the audio callback.
- Bounded LMMS integer parsing and an extreme-input regression test.
- Automated Linux virtual-display startup and nine-view smoke test.
- This is a candidate, not stable 1.0; native plugins, hardware testing and remaining release gates are tracked in ROADMAP.md.

## 0.9.0 — expanded arrangement and interchange
- 16 tracks, 16 patterns, 72 pitches and paged editors, track names.
- Migration of old tracks, pattern banks and pitch matrices.
- Whole-song MIDI import and bounded partial LMMS MMP/MMPZ import.
- Immutable shared playback snapshots and optimized SoundFont note-off checks.


## 0.8.0 — SoundFont and mixer FX
- RustySynth SF2 playback, bank/program browser, embedded SF2 media, note scheduling and audition.
- Channel bass/treble EQ, compression, reverb send; two group buses and master dynamics.
- Preallocated effect state and bounded SoundFont pool.
- Three new DSP and malformed-SF2 tests.


## 0.7.0 — multiclip audio and offline warp
- Four independent audio slots per channel, layered waveforms, overlapping arrangement playback.
- Pitch-shifted polyphonic sample triggering.
- Non-destructive WSOLA offline stretch and reset, bounded audio pool and edit validation.
- Three new regression tests for multiple clips, warp duration and approximate pitch preservation.


## 0.6.0 — expanded arrangement and automation
- 32-bar paged timeline, backward-compatible eight-bar project loading.
- Gain and pan automation with interpolated bar keyframes, swing and metronome.
- Piano roll note-edge resizing, drag previews and playhead chord detection.
- Four new arrangement and transport tests.


## 0.5.0 — MIDI, recording, composition
- Standard MIDI import/export, default MIDI input, note audition and quantized capture.
- Pitch bend and CC1 audition control; on-screen keyboard.
- Bounded default-microphone capture to embedded WAV-compatible PCM.
- Three chord progression and accompaniment templates, chord identification.
- Temporary-file project saving and three new regression tests.


## 0.4.0 — audio media and instrument FX
- Embedded WAV clips, resampling, waveform editor, bar placement, trim and fades.
- One-shot sample instrument, editable ADSR, low-pass and stereo delay.
- Individual channel stem export; channel-summed peak meters.
- Four audio and synthesis regression tests; backward-compatible project defaults.


## 0.3.1 — GUI hotfix
- Corrected the FLTK view selector label so arrangement, session and mixer are three flat choices.
- Validated session playback and peak meters in a Linux virtual desktop using a virtual audio output.


## 0.3.0 — hybrid workstation prerelease
- Four reusable patterns per track, independent arrangement clips, same-track drag movement and pattern copy.
- Session clip and scene launch/stop quantized to bar boundaries.
- Channel mixer view, live peak indicators, gain/pan/mute/solo.
- Variable note length, velocity and note-start dragging.
- Triple oscillator and FM instruments; shared offline/streaming engine.
- Four new regression tests and backwards-compatible project defaults.

## 0.2.0 — live playback prerelease
- Added sample-clock streaming synthesis, live mixer/tempo/pattern updates, transport playhead and bounded undo/redo.
- Added three streaming engine tests and release packaging for Windows and Linux.
- Pinned Windows runner and CMake to address the native FLTK build failure.
- Release publication is gated on successful tests and both desktop builds; hardware audio validation remains outstanding.

## 0.1.0
- Added independent Rust project and FLTK workstation.
- Added step sequencer, piano roll and repeating-pattern song arrangement.
- Added original procedural synth and percussion instruments.
- Added selected-track mixer, transport, JSON project persistence and stereo WAV rendering.
- Added core unit tests and Windows/Linux build automation.
- Initial release is a source prototype; CI and audio hardware validation are required.

### RC22 CI repair
- Use COM smart-pointer controller interface for enumeration; add persistent VST3 sample-offset parameter points and exact-offset fixture tests.
- Validate combined state envelope and bounded automation; reject unsupported CLAP timeline points instead of silently dropping them.

### RC23 CI correction
- Correct FLTK dynamic label conversion, exercise native automation window Apply/Cancel and point editing in Linux GUI CI, verify automated master rack output and invalid-range preservation.
- Test both extracted release packages before uploading artifacts.
