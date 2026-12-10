# Hybrid workstation roadmap

## 0.3 — implemented
- FL Studio-inspired channel rack and pattern banks.
- REAPER-inspired linear clip placement, drag movement and note editing.
- Ableton-inspired session clips and scenes with bar-quantized launch.
- LMMS-inspired procedural synths and percussion, triple oscillator and FM.
- Dedicated mixer view and live peak display.

## 0.4–0.5 implemented
- Embedded WAV, trim, fade, one-shot sample instruments, ADSR, filter, delay, stems.
- MIDI exchange and input, microphone capture, keyboard, chord templates, safer saves.

## 0.6 implemented
- 32-bar paged arrangement, gain/pan automation, swing, metronome, note-edge resize and drag preview.

## 0.7 implemented
- Multi-clip waveform arrangement, four audio slots per channel, pitched sampler layers and offline WSOLA stretching.

## 0.8 implemented
- SF2 bank/preset browsing and embedded SoundFont synthesis; built-in EQ, compressor, reverb sends, two buses, master dynamics.

## 0.9 implemented
- 16 tracks, 16 patterns, 6 octaves, named tracks, full-song MIDI and partial LMMS project import.

## Next
- Expandable tracks/timeline, multi-bar patterns, cross-track clip movement and copy, snap/zoom and selection.
- REAPER-inspired WAV clips, recording, non-destructive trim/fades, take lanes and stem export.
- LMMS-inspired sample player, editable oscillator/ADSR/filter and SoundFont support.
- FL Studio-inspired piano roll velocity lane, note edge resizing, chord tools, swing and automation.
- Ableton-inspired follow actions, clip recording, audio warp and launch quantization choices.
- Mixer buses, sends, EQ, delay, reverb, compressor; calibrated channel meters.
- Multiport MIDI, synchronized recording/monitoring, native project recovery, VST3/CLAP hosting after safety review, hardware testing and installers.

## Stable 1.0 release gates (RC1)
- [x] Core hybrid sequencing, arrangement, session, audio, MIDI, instruments and built-in mixer.
- [x] Partial LMMS project import, expanded grid and backward migration.
- [x] Recovery, close confirmation, scrollable viewport and callback snapshot validation implementation.
- [ ] Candidate core and both desktop CI builds; Linux GUI smoke test; verify saved/recovered project round-trip and interactive playback.
- [ ] Native CLAP and VST3 host with verified lifecycle, processing, state, bypass and user-selected scanning; no automatic execution of project-supplied plugin paths.
- [ ] Hardware audio/MIDI input/output, recording alignment and monitoring, actual latency and stress verification on Windows/Linux.
- [ ] Reliable packaging, documentation and signed/checksummed release, no critical known regressions.
Do not label a release stable v1.0.0 just by changing the version number. Publish candidate releases until the gates are satisfied; document any explicitly agreed scope change.

## RC3 recording milestone
- Implemented next-bar capture arming, clip placement, bounded opt-in headphone monitoring and automatic capture completion. Tests simulate gate transitions and queue behavior; actual device latency, hardware clock drift and overdub quality still require physical loopback testing. Plugin hosting remains open.

## RC4 integration milestone
- RC2 Windows/Linux build, core and Linux GUI smoke gates passed; RC4 adds a virtual audio output smoke test and end-to-end project/recovery format, WAV/stem and MIDI round-trip tests. Stable release still requires physical device checks and native plugin hosting.

## RC5 CLAP milestone
- Experimental offline CLAP stereo effect scan and render in an explicitly authorized worker process; original fixture tests processing. This is not a sandbox, full CLAP host, or completion of the native plugin gate. Live inserts, parameter/state recall, instrument hosting, VST3, and real plugin compatibility tests remain open.

## RC6 reliability milestone
- RC4 core, desktop, GUI and virtual-output jobs succeeded; release publication returned HTTP 403. RC6 preserves a checksum-verified bundle before publication and adds streamed exports plus dense offline stress checks. Physical input/output and live VST3/CLAP hosting remain release gates.

## RC7 parameter milestone
- RC6 Windows and Linux CI and publication succeeded. RC7 adds offline CLAP parameter enumeration, range validation, parameter events, dry/wet blend and path-free reusable presets. Opaque plugin state, latency/tail handling, real-time inserts, VST3 and physical hardware validation remain open.

## RC8 native state and latency
- Offline CLAP state stream save/load, bounded path-free preset embedding and fixed latency compensation. Native plugin state is loaded only after explicit selection and trust approval. Fixture uses seven samples of latency and tests state recall and exact alignment. Dynamic latency, effect tails, live inserts/instruments and VST3 remain open.

## RC9 instrument milestone
- RC8 published with both desktop CI jobs successful. RC9 adds offline CLAP instrument pattern rendering, polyphonic note events and swing timing, with fixture tests. No realtime native instrument or insert host yet. VST3 and hardware validation remain open.

## RC10 live preview milestone
- RC9 core and both desktop jobs passed. RC10 introduces experimental session-only master CLAP preview, bounded worker queues, delayed dry bypass/fallback and fixed latency alignment. It does not yet provide per-channel effects, realtime instruments, export parity, native editors or VST3. Hardware calibration and third-party compatibility remain open.

## RC11 master export parity
- RC10 published and both desktop integration jobs passed. RC11 adds live master preset/native-state recall, wet mix and streaming master WAV export through the same effect block processor, with fixed latency alignment and atomic install. Native fixture verifies sample equivalence, duration and failed export protection. Per-track inserts, realtime instruments, VST3 and hardware validation remain open.

## RC12 channel insert milestone
- Corrected RC11 preset dialog compile failure. Added one selectable master or post-fader channel native effect with full channel frame delay alignment and latency-compensated stereo export. Multiple simultaneous inserts, native instruments in real time, VST3, native GUI and physical hardware validation remain open.

## RC13 bounded native rack
- Dedicated 16 MiB stack for headless plugin workers corrects Windows export stack overflow. Up to four simultaneous session-only inserts, per-target bypass, maximum channel latency alignment, serial offline float passes and atomic rack export. Native fixture tests multiple channels plus master and duplicate rejection. VST3, native instrument real-time input, hardware calibration and plugin-inclusive stems remain open.

## RC14 live instrument milestone
- RC12 and RC13 passed all CI and release jobs. RC14 adds one real-time sequenced native CLAP instrument, bounded note event protocol, channel pan/gain and aligned built-in fallback. Direct MIDI audition, native instrument export, plugin editor, VST3 and physical devices remain pending. Do not mark stable yet.

## RC15 native instrument export and input
- Shared persistent instrument DSP for streaming and full mix export, native note/gain alignment, direct MIDI and virtual keyboard note input while playing. Fixture verifies exported instrument audio against sequencer reference. Native GUI, VST3, stopped audition, per-note expression, native instrument presets, plugin-inclusive stems and hardware remain open.

## RC16 multiple instruments and stem export
- RC14 and RC15 both passed Windows/Linux/core and publication. RC16 removes the single live native instrument restriction, supports native instrument state/parameter preset recall and plugin-inclusive staged track stems. Master inserts remain excluded from stems. Native GUI, VST3, third-party plugin compatibility and physical hardware validation remain release gates.

## RC17 export responsiveness
- Move all WAV/stem exports to a dedicated supervised worker with immutable snapshot, elapsed time, explicit cancellation, parent-owned staging and no-clobber stem install. Add cancellation/collision tests. Native editor windows, VST3 and physical hardware remain open.

## RC18 persistent native rack
- RC16/17 both published after successful core, Windows/Linux desktop and integration jobs. Persist portable native plugin IDs, target, bypass and settings in projects and recovery, with no executable path or index. Explicit per-session trusted relink, stable ID verification, missing-plugin blocking, legacy migration and undo/redo handling. Native GUI, VST3 and physical hardware remain release gates.

## RC19 floating native editor milestone
- RC18 published after all core, desktop and release jobs passed. Add experimental stopped-transport floating CLAP editor worker with main-thread callbacks, bounded timers, inactive parameter flush and atomic preset/state capture. Test-only GUI ABI fixture validates close and state round-trip; real third-party editor windows, embedded GUI, VST3, physical devices and remaining release gates are open.

## RC20 first VST3 processing milestone
- RC19 passed all CI/release jobs. Implement experimental VST3 x64 bundle discovery, module/factory/component lifecycle and offline stereo effects using pinned generated Rust bindings; fixed latency, wet mix, worker isolation and Undo. Original native gain fixture runs on Windows and Linux CI. VST3 live rack/instruments/controller/state/editor, third-party compatibility and hardware gates remain open.

## RC21 combined native rack milestone
- Correct RC20 VST3 interface-ID type and test fixture. Combine persistent VST3 effects/instruments, live note blocks, aligned rack WAV/stem export, format-aware saved rack/relink and bounded component state restore in one candidate. Native VST3 controller/editor and state capture, external compatibility, hardware and final packaging verification remain outstanding. Keep one candidate while fixing its CI; no stable label until gates pass.

## RC22 consolidated controller, preset, editor and qualification milestone
- RC21 verified published with all CI jobs passing. RC22 adds controller lifecycle, connection points, normalized parameter input queues, bounded combined state capture/restore, generic parameter editing, experimental fixed-size embedded VST3 editor and original controller fixture. Package hardware acceptance plan. Continuous automation and richer native editor host services, physical recording alignment, external plugin compatibility and signing remain open; do not declare stable solely from CI fixtures.

### RC22 integrated corrective work
- Correct VST3 controller COM smart-pointer parameter enumeration compile error; add normalized sample-offset automation points to persistent VST3 presets, shared live/offline block delivery, bounded validation and fixture checks. No extra version bump while RC22 is unpublished. Graphical automation, CLAP timeline automation, physical device measurements and arbitrary native GUI compatibility remain outstanding.

## RC23 integrated automation and recording qualification
- RC22 published after all CI jobs passed. RC23 adds CLAP timeline automation in clip, live and rack render paths, graphical point editing for both formats, manual signed recording correction and exact sample-offset/recording tests. Actual native GUI, third-party plugin and physical hardware validation still required for stable 1.0.0.

### RC23 corrective qualification
- Both initial desktop jobs failed E0277 at the automation dialog's dynamic FLTK label; core passed. Correct label conversion, add modal Apply/Cancel smoke with synthetic points, exact automated master rack export and invalid-value no-clobber test, and extracted-package runtime verification. Preserve RC23 version until successful publication. Hardware, real plugin compatibility and clean-machine installations are not claimed by CI.

## RC24 consolidated hardware qualification tools
- RC23 corrected CI and publication passed. RC24 adds bounded click reference and signed WAV comparison with explicit correction, single MIDI-port selection and disconnect note cleanup, mixed-format automated native rack persistence and full-mix reference test. Synthetic measurements are not physical results. Continue qualification with the actual acceptance checklist rather than labeling 1.0 stable prematurely.

## RC25 consolidated software reliability candidate
- RC24 all CI jobs and publication passed. Add explicit session audio device selection, reset calibration when hardware changes, source-only WAV export for physical measurement, all-notes-off/reset handling, and shared CI dependency lock plus exact package commit identity. Software candidate remains prerelease until measured hardware and real third-party plugin evidence are available. Do not endlessly add unrelated features to substitute for the outstanding physical release gates.

## RC26 independent plugin qualification candidate
- RC25 published after successful locked Windows/Linux builds. Replace fixture-only compatibility claims with an independent, named DISTRHO effect gate and per-class instrument diagnostics in Linux CI; preserve exact binary/commit/package evidence. At least one actual stereo effect per format must render and stream successfully. Real third-party native editors, Windows external plugin checks and physical hardware are still manual stable release gates; stop version churn if no software failures remain and obtain actual evidence.

## RC27 consolidated compatibility corrections
- RC26 publication verified: 3 Band EQ and MVerb passed both formats, Nekobi failed stereo-only instrument layout. Add mono instrument routing, CLAP MIDI dialect conversion, identity collision guard and require independent instruments in both formats. Physical hardware and native GUI evidence still required.

## RC28 consolidated native GUI qualification
- RC27 all six independent effect/instrument processing tests and publication passed. Add embedded CLAP fallback, Linux FD services and VST3 host frame/run-loop, independent native GUI apply/cancel and state recall qualification. Do not call stable until physical audio/MIDI and remaining compatibility evidence exists.

## RC29 editor correction
- RC28 published: all processing passed, five of six editor tests passed. Add bounded VST3 host message attributes and change-only controller capture, require all six named editor lifecycle tests. Do not add unrelated features in lieu of physical release evidence.

## RC30 consolidated cross-platform compatibility gate
- RC29 all six independent Linux effect/instrument and editor lifecycle checks passed. RC30 extends the same mandatory qualification to Windows using the fixed official DISTRHO v1.7 win64 archive, and preserves platform-specific evidence with both release packages. Fix failures on RC30 without bumping the version. Once both platforms pass, do not invent new RCs for unrelated features: the outstanding physical acceptance gates require actual devices and clean-machine testing.

## Final qualification preparation (no new RC)
RC30 publication and exact tag verified; all twelve named plugin/format/platform audio, GUI lifecycle and preset recall checks passed. The final qualification branch adds an independent package-evidence validator and a structured, explicitly unexecuted physical acceptance report tied to RC30's archive digests. Do not merge this branch into main with the already published RC30 version. Do not treat a structural report check as proof of physical testing. Collect and review actual evidence before deciding the stable release procedure; requalify any changed binaries.
