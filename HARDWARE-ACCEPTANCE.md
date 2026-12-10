# Stable v1.0.0 hardware acceptance (not yet executed)

Record OS/build SHA, interface model, driver, MIDI controller, actual sample rate, buffer size and plugin versions for every result. Test on physical Windows x64 and Linux x64; virtual ALSA null and native fixtures do not satisfy these gates.

| Gate | Reproducible procedure | Required evidence |
|---|---|---|
| Audio output | Play dense 16-track arrangement with SoundFont, WAV and four native inserts for 30 min; pause/resume and stop 20 times | No crashes, stuck notes or audible repeated dropouts; record CPU and audio underruns |
| Audio recording | Cable output to line input (safe levels); record 20 isolated click transients at 120 BPM, next-bar capture and overdub; compare recorded and source waveforms | Report signed offset median/range in frames and ms; verify placement and drift; no unsupported claim of calibrated latency |
| Monitoring | Headphones only, opt in to monitor, start/stop 10 times; disconnect input safely | No feedback, crashes or stuck monitor; record device errors and latency |
| MIDI | Physical keyboard, play chords, note releases, change track during held note, disconnect/reconnect, repeat with CLAP/VST3 instruments | No stuck notes; note timing and lost events documented; record unsupported CC/pitch features |
| Native compatibility | Select explicitly trusted effect and instrument in each format, save/reopen, relink, bypass, export WAV/stems, open editor and apply/cancel | Plugin names/versions, expected and actual results; compare rendered audio, latency and state recall |
| Packaging | Fresh standard-user install/extraction on both OSes; verify SHA256SUMS; launch without development toolchain | Package hash, OS version, launch and dependency results; note unsigned status |

Do not mark a gate passed from a fixture alone. Fix observed critical failures and rerun the exact test before stable tagging.

RC23 manual correction: measure an uncorrected loopback take first, then set the observed signed offset in MIDI/Recording (positive = late input). Repeat the same loopback and record residual timing error; check drift separately over longer takes. Correction is limited to ±500 ms, applied to synchronized overdubs only, and must not be treated as automatic calibration.

### RC24 measurement procedure
1. In MIDI/Recording create a loopback click WAV, or run `rust-gpt-lmms --loopback-reference reference.wav` (22 seconds, 20 clicks). Keep monitoring off, use safe line levels; never connect an amplified speaker output to a line input.
2. Import the reference in a project, set correction to zero, and record it through the physical output-to-input loopback. Align reference and recorded WAV starts to the same nominal transport point; do not trim the clicks to match. Export an unprocessed recorded take.
3. Run `rust-gpt-lmms --measure-loopback reference.wav recorded.wav` or choose Measure recorded loopback in MIDI/Recording, reference first. Save the JSON output (CLI), including each signed sample offset. Reject ambiguous or clipped recordings; repeat at lower safe levels if needed.
4. Explicitly apply the suggested median offset, repeat the identical physical test and report residual range and first-to-last change. Do not infer clock drift from only one reading, or treat a synthetic WAV comparison as a passed physical gate.

RC25: select the actual audio input/output in MIDI/Recording before loopback; selecting a device resets correction and monitoring. Use Audio Editor → Export raw clip source WAV on the uncorrected take (no track processing, trim, fades or warp; no overwrite). Record selected hardware names and actual driver/rate externally. Exercise MIDI CC120, CC123 and CC121, track switch during held note, and explicit disconnect; separately document native plugin CC/pitch limitations. Record BUILD-COMMIT.txt and package hash for every test.

RC26: Linux CI tests separately packaged DISTRHO effects and instruments and stores qualification/plugins.json. This is independent plugin processing evidence only; inspect per-class results rather than assuming every plugin passed. Run the included qualification script against explicitly trusted Windows plugins (requires Python 3) for additional processing evidence. Native editor behavior, physical I/O, monitoring, MIDI timing and clean installations still require direct tests.

RC28: independent GUI qualification attempts actual native window creation, event pumping, Apply, Cancel and captured preset processing under Linux Xvfb. It does not simulate arbitrary plugin parameter edits, qualify all plugins, or test Windows GUI or physical devices. Perform the remaining manual tests against the exact packaged commit.

RC29 requires every named Linux plugin/format editor to pass automated lifecycle and preset processing before publication. This still does not validate physical audio/MIDI or actual Windows native GUI interactions.

RC30 adds the same independent plugin lifecycle checks on Windows CI as Linux CI. Use the packaged `qualification/plugins.json` to verify the actual per-platform results. Do not substitute CI GUI lifecycle for manual native-editor gestures, physical audio and MIDI, long-duration real-time playback, or clean-machine installation. Record actual observations against the tested commit and package hash.

### Package-bound acceptance records
Use Python 3 and the trusted release's SHA256SUMS.txt, package archive and full commit from GitHub. From the checkout containing scripts/hardware_acceptance.py, run (replace the package path and commit as needed):

```sh
python scripts/hardware_acceptance.py --platform windows --package rust-gpt-lmms-windows-x64.zip --checksums SHA256SUMS.txt --commit 1ba6126d3c0da7c952cdfe04896f132f7c38655f --prepare windows-acceptance.json
```

For Linux use --platform linux and rust-gpt-lmms-linux-x64.tar.gz. Perform all physical tests above, fill the environment and actual observations, attach evidence references, and attest physical testing only when performed. Change --prepare to --check for the completed report. A failed or untested gate is rejected. Submit both reports and evidence to issue #2. The script verifies package/binary hashes, commit and automated qualification flags, plus completeness of the human record; it does not independently verify human claims or authorize a stable release.
