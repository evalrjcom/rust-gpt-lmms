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
