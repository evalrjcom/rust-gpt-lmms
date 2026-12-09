# Development roadmap

## 0.2 – real-time engine
- Implemented streaming sample clock, live mixer parameters, step scheduling, playhead and bounded undo/redo.
- Remaining: profile callback performance and verify audio on real Windows/Linux hardware.
- Add variable-length MIDI note events, velocity, quantization and non-destructive editing.
- Add project dirty flag, crash recovery and atomic project saving.
- Add MIDI keyboard input and MIDI file import/export.

## 0.3 – instruments and arrangement
- Multiple named patterns, draggable song clips, track add/remove, duplicate and transpose.
- WAV sample instrument with ADSR and filter controls; original drum kits and presets.
- Chord detection, progression tools and on-screen keyboard.

## 0.4 – production mixer
- Channel strips, meters, buses, send effects, EQ, compressor, reverb and delay.
- Parameter automation and individual stem export.
- Audio clips, recording and editing.

## Later
- LMMS project import compatibility through a separately tested importer.
- Evaluate VST3 and CLAP hosting with plugin scanning and process isolation.
- Packaging, installer, accessibility and performance benchmarks.
