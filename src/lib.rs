//! Project model and offline audio engine; no GUI or audio-device dependency.
use serde::{Deserialize, Serialize};
use std::{f32::consts::TAU, path::Path};

pub const TRACKS: usize = 8;
pub const STEPS: usize = 16;
pub const BARS: usize = 8;
pub const PITCHES: usize = 24;
pub const LOW_NOTE: u8 = 48;
pub const RATE: u32 = 44100;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Voice { Kick, Snare, Hat, Clap, Sine, Triangle, Saw, Square }
impl Voice {
    pub const ALL: [Self; 8] = [Self::Kick, Self::Snare, Self::Hat, Self::Clap, Self::Sine, Self::Triangle, Self::Saw, Self::Square];
    pub fn name(self) -> &'static str { match self {
        Self::Kick => "Kick", Self::Snare => "Snare", Self::Hat => "Hi-hat", Self::Clap => "Clap",
        Self::Sine => "Sine", Self::Triangle => "Triangle", Self::Saw => "Saw", Self::Square => "Square",
    }}
    pub fn drum(self) -> bool { matches!(self, Self::Kick | Self::Snare | Self::Hat | Self::Clap) }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Track {
    pub voice: Voice,
    pub steps: [bool; STEPS],
    // Every cell is a sixteenth note. Each track has its own polyphonic pattern.
    pub notes: [[bool; STEPS]; PITCHES],
    pub bars: [bool; BARS],
    pub gain: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
}
impl Track {
    fn new(voice: Voice) -> Self {
        Self { voice, steps: [false; STEPS], notes: [[false; STEPS]; PITCHES],
            bars: [false; BARS], gain: 0.55, pan: 0.0, mute: false, solo: false }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    pub version: u32,
    pub bpm: u16,
    pub master: f32,
    pub tracks: [Track; TRACKS],
}
impl Default for Project {
    fn default() -> Self {
        Self { version: 1, bpm: 120, master: 0.75,
            tracks: std::array::from_fn(|i| Track::new(Voice::ALL[i])) }
    }
}
impl Project {
    pub fn demo() -> Self {
        let mut p = Self::default();
        for i in [0, 4, 8, 12] { p.tracks[0].steps[i] = true; }
        for i in [4, 12] { p.tracks[1].steps[i] = true; }
        for i in (0..STEPS).step_by(2) { p.tracks[2].steps[i] = true; }
        p.tracks[2].gain = 0.28;
        p.tracks[3].steps[12] = true;
        for (step, pitch) in [(0,0),(3,0),(6,7),(8,5),(11,3),(14,7)] {
            p.tracks[4].notes[pitch][step] = true;
        }
        for step in [0, 8] {
            for pitch in [12, 15, 19] { p.tracks[5].notes[pitch][step] = true; }
        }
        p.tracks[5].gain = 0.27;
        for b in 0..4 { for t in 0..6 { p.tracks[t].bars[b] = true; } }
        p
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 { return Err("Unsupported project version".into()); }
        if !(40..=240).contains(&self.bpm) { return Err("BPM must be 40–240".into()); }
        if !self.master.is_finite() || !(0.0..=1.0).contains(&self.master) { return Err("Invalid master gain".into()); }
        for t in &self.tracks {
            if !t.gain.is_finite() || !(0.0..=1.0).contains(&t.gain)
                || !t.pan.is_finite() || !(-1.0..=1.0).contains(&t.pan) {
                return Err("Invalid mixer values".into());
            }
        }
        Ok(())
    }
    pub fn save(&self, path: &Path) -> Result<(), String> {
        self.validate()?;
        let json = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| e.to_string())
    }
    pub fn load(path: &Path) -> Result<Self, String> {
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        if file.metadata().map_err(|e| e.to_string())?.len() > 1_048_576 {
            return Err("Project exceeds 1 MiB".into());
        }
        let p: Self = serde_json::from_reader(std::io::BufReader::new(file)).map_err(|e| e.to_string())?;
        p.validate()?;
        Ok(p)
    }
    pub fn song_bars(&self) -> usize {
        (0..BARS).rfind(|&b| self.tracks.iter().any(|t| t.bars[b])).map_or(1, |b| b + 1)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Mode { Pattern, Song }

fn noise(seed: &mut u32) -> f32 {
    *seed ^= *seed << 13; *seed ^= *seed >> 17; *seed ^= *seed << 5;
    (*seed as f64 / u32::MAX as f64 * 2.0 - 1.0) as f32
}
fn hit(voice: Voice, pitch: u8, seconds: f32, gate: f32, seed: &mut u32) -> f32 {
    let attack = (seconds / 0.004).min(1.0);
    match voice {
        Voice::Kick => attack * (-seconds * 14.0).exp() * (TAU * (47.0 * seconds + 4.0 * (1.0 - (-seconds * 38.0).exp()))).sin(),
        Voice::Snare => attack * (-seconds * 18.0).exp() * (0.8 * noise(seed) + 0.2 * (TAU * 170.0 * seconds).sin()),
        Voice::Hat => attack * (-seconds * 45.0).exp() * noise(seed) * (TAU * 7100.0 * seconds).sin(),
        Voice::Clap => {
            let env = (-seconds * 25.0).exp() * (0.6 + 0.4 * (TAU * 47.0 * seconds).sin().abs());
            attack * env * noise(seed)
        }
        _ => {
            let hz = 440.0 * 2.0_f32.powf((pitch as f32 - 69.0) / 12.0);
            let phase = (seconds * hz).fract();
            // Band-limited additive oscillators avoid naive saw/square aliasing.
            let harmonics = ((RATE as f32 * 0.45 / hz) as usize).clamp(1, 12);
            let value = match voice {
                Voice::Sine => (TAU * phase).sin(),
                Voice::Triangle => (1..=harmonics).step_by(2).map(|n| {
                    let sign = if n % 4 == 1 { 1.0 } else { -1.0 };
                    sign * (TAU * phase * n as f32).sin() / (n * n) as f32
                }).sum::<f32>() * 0.8,
                Voice::Saw => (1..=harmonics).map(|n| (TAU * phase * n as f32).sin() / n as f32).sum::<f32>() * 0.55,
                Voice::Square => (1..=harmonics).step_by(2).map(|n| (TAU * phase * n as f32).sin() / n as f32).sum::<f32>() * 0.7,
                _ => 0.0,
            };
            let release = ((gate + 0.04 - seconds) / 0.04).clamp(0.0, 1.0);
            value * attack * release * 0.65
        }
    }
}

// One rounded boundary per step avoids cumulative timing drift. Stereo mix is
// deterministic and shared by playback and export; tails stop at the song boundary.
pub fn render(p: &Project, mode: Mode) -> Result<Vec<f32>, String> {
    p.validate()?;
    let bars = match mode { Mode::Pattern => 1, Mode::Song => p.song_bars() };
    let sp = RATE as f64 * 60.0 / p.bpm as f64 / 4.0;
    let frames = (sp * (bars * STEPS) as f64).round() as usize;
    let mut out = vec![0.0_f32; frames * 2];
    let solo = p.tracks.iter().any(|t| t.solo && !t.mute);
    for (ti, t) in p.tracks.iter().enumerate() {
        if t.mute || (solo && !t.solo) || t.gain == 0.0 { continue; }
        let angle = (t.pan + 1.0) * std::f32::consts::FRAC_PI_4;
        let (left, right) = (angle.cos() * t.gain, angle.sin() * t.gain);
        for bar in 0..bars {
            if matches!(mode, Mode::Song) && !t.bars[bar] { continue; }
            for step in 0..STEPS {
                let start = (sp * (bar * STEPS + step) as f64).round() as usize;
                let mut pitches = Vec::with_capacity(PITCHES + 1);
                if t.steps[step] { pitches.push(LOW_NOTE); }
                if !t.voice.drum() {
                    for row in 0..PITCHES {
                        let pitch = LOW_NOTE + row as u8;
                        if t.notes[row][step] && !pitches.contains(&pitch) { pitches.push(pitch); }
                    }
                }
                let gate = (sp / RATE as f64 * 0.85) as f32;
                let duration = if t.voice.drum() { 0.32 } else { gate + 0.04 };
                let count = ((duration * RATE as f32) as usize).min(frames.saturating_sub(start));
                for pitch in pitches {
                    let mut seed = 1 + (ti * 193 + bar * 53 + step * 7 + pitch as usize) as u32;
                    for j in 0..count {
                        let v = hit(t.voice, pitch, j as f32 / RATE as f32, gate, &mut seed);
                        let k = (start + j) * 2;
                        out[k] += v * left; out[k+1] += v * right;
                    }
                }
            }
        }
    }
    // Soft saturation bounds output without integer overflow or hard clipping.
    for sample in &mut out { *sample = (*sample * p.master * 0.72).tanh(); }
    // Small final fade prevents a discontinuity when repeating the buffer.
    let fade = frames.min(128);
    for j in 0..fade {
        let k = (frames - fade + j) * 2;
        let g = (fade - j - 1) as f32 / fade as f32;
        out[k] *= g; out[k+1] *= g;
    }
    Ok(out)
}

pub fn export_wav(path: &Path, p: &Project, mode: Mode) -> Result<(), String> {
    let samples = render(p, mode)?;
    let mut writer = hound::WavWriter::create(path, hound::WavSpec {
        channels: 2, sample_rate: RATE, bits_per_sample: 16, sample_format: hound::SampleFormat::Int,
    }).map_err(|e| e.to_string())?;
    for x in samples { writer.write_sample((x * i16::MAX as f32).round() as i16).map_err(|e| e.to_string())?; }
    writer.finalize().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn silent_empty_project() {
        let p = Project::default();
        let x = render(&p, Mode::Pattern).unwrap();
        assert_eq!(x.len(), RATE as usize * 4);
        assert!(x.iter().all(|&x| x == 0.0));
    }
    #[test] fn demo_is_deterministic_and_bounded() {
        let p = Project::demo();
        let x = render(&p, Mode::Pattern).unwrap();
        assert!(x.iter().any(|x| x.abs() > 0.01));
        assert!(x.iter().all(|x| x.is_finite() && x.abs() <= 1.0));
        assert_eq!(x, render(&p, Mode::Pattern).unwrap());
    }
    #[test] fn arrangement_and_mute() {
        let mut p = Project::demo();
        assert_eq!(p.song_bars(), 4);
        for t in &mut p.tracks { t.mute = true; }
        let x = render(&p, Mode::Song).unwrap();
        assert_eq!(x.len(), RATE as usize * 16);
        assert!(x.iter().all(|&x| x == 0.0));
    }
    #[test] fn validation_and_roundtrip() {
        let mut p = Project::demo();
        let json = serde_json::to_string(&p).unwrap();
        let q: Project = serde_json::from_str(&json).unwrap();
        assert_eq!(json, serde_json::to_string(&q).unwrap());
        p.bpm = 0; assert!(render(&p, Mode::Pattern).is_err());
        p.bpm = 120; p.master = f32::NAN; assert!(p.validate().is_err());
    }
    #[test] fn panning_and_solo() {
        let mut p = Project::demo();
        p.tracks[0].solo = true; p.tracks[0].pan = -1.0;
        let x = render(&p, Mode::Pattern).unwrap();
        assert!(x.chunks_exact(2).any(|s| s[0].abs() > 0.01));
        assert!(x.chunks_exact(2).all(|s| s[1].abs() < 1e-6));
    }
}

// A sample-clock sequencer used by the live desktop playback source.
// Changes are applied at short block boundaries, without replacing the sink.
#[derive(Clone)]
struct ActiveVoice {
    track: usize, voice: Voice, pitch: u8, age: usize, length: usize,
    gate: f32, seed: u32,
}
pub struct LiveSequencer {
    project: Project,
    mode: Mode,
    looping: bool,
    next_step: usize,
    playing_step: Option<usize>,
    remaining: usize,
    boundary: f64,
    frame: usize,
    voices: Vec<ActiveVoice>,
    mix: [(f32, f32); TRACKS],
}
impl LiveSequencer {
    pub fn new(project: Project, mode: Mode, looping: bool) -> Result<Self, String> {
        project.validate()?;
        let mut s = Self { project, mode, looping, next_step: 0, playing_step: None,
            remaining: 0, boundary: 0.0, frame: 0, voices: Vec::with_capacity(TRACKS * PITCHES * 6),
            mix: [(0.0, 0.0); TRACKS] };
        s.refresh_mix();
        Ok(s)
    }
    pub fn update(&mut self, project: Project) -> Result<(), String> {
        project.validate()?;
        self.project = project;
        self.refresh_mix();
        Ok(())
    }
    pub fn step(&self) -> Option<usize> { self.playing_step }
    fn refresh_mix(&mut self) {
        let solo = self.project.tracks.iter().any(|t| t.solo && !t.mute);
        for (i, t) in self.project.tracks.iter().enumerate() {
            let angle = (t.pan + 1.0) * std::f32::consts::FRAC_PI_4;
            self.mix[i] = if t.mute || (solo && !t.solo) { (0.0, 0.0) }
                else { (angle.cos() * t.gain, angle.sin() * t.gain) };
        }
    }
    fn start_step(&mut self) -> bool {
        let bars = if matches!(self.mode, Mode::Song) { self.project.song_bars() } else { 1 };
        if self.next_step >= bars * STEPS {
            if !self.looping { self.playing_step = None; return false; }
            self.next_step = 0;
        }
        let n = self.next_step;
        let bar = n / STEPS;
        let step = n % STEPS;
        let sp = RATE as f64 * 60.0 / self.project.bpm as f64 / 4.0;
        // Round absolute boundaries to prevent fractional-frame drift.
        self.boundary += sp;
        self.remaining = (self.boundary.round() as usize).saturating_sub(self.frame).max(1);
        self.playing_step = Some(n);
        self.next_step += 1;
        let gate = (sp / RATE as f64 * 0.85) as f32;
        for (i, t) in self.project.tracks.iter().enumerate() {
            if matches!(self.mode, Mode::Song) && !t.bars[bar] { continue; }
            let length = ((if t.voice.drum() { 0.32 } else { gate + 0.04 }) * RATE as f32) as usize;
            for row in 0..PITCHES {
                let triggered = (row == 0 && t.steps[step]) || (!t.voice.drum() && t.notes[row][step]);
                if triggered {
                    let pitch = LOW_NOTE + row as u8;
                    self.voices.push(ActiveVoice { track: i, voice: t.voice, pitch, age: 0, length, gate,
                        seed: 1 + (i * 193 + bar * 53 + step * 7 + pitch as usize) as u32 });
                }
            }
        }
        true
    }
    pub fn next_frame(&mut self) -> Option<[f32; 2]> {
        if self.remaining == 0 && !self.start_step() { return None; }
        let mut out = [0.0_f32; 2];
        for v in &mut self.voices {
            let (l, r) = self.mix[v.track];
            // Advance even muted voices so unmuting cannot restart old notes.
            if l != 0.0 || r != 0.0 {
                let x = hit(v.voice, v.pitch, v.age as f32 / RATE as f32, v.gate, &mut v.seed);
                out[0] += x * l; out[1] += x * r;
            }
            v.age += 1;
        }
        self.voices.retain(|v| v.age < v.length);
        self.remaining -= 1;
        self.frame += 1;
        let gain = self.project.master * 0.72;
        let fade = if !self.looping && self.remaining < 128 && self.next_step >= (if matches!(self.mode, Mode::Song) { self.project.song_bars() } else { 1 }) * STEPS {
            (self.remaining as f32 / 128.0).min(1.0)
        } else { 1.0 };
        Some([(out[0] * gain).tanh() * fade, (out[1] * gain).tanh() * fade])
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;
    #[test]
    fn live_clock_pattern_length_and_end() {
        let mut s = LiveSequencer::new(Project::demo(), Mode::Pattern, false).unwrap();
        let mut count = 0;
        while let Some(v) = s.next_frame() {
            assert!(v.iter().all(|x| x.is_finite() && x.abs() <= 1.0));
            count += 1;
        }
        assert_eq!(count, RATE as usize * 2);
        assert_eq!(s.step(), None);
    }
    #[test]
    fn live_mute_and_master_update_without_restart() {
        let mut p = Project::demo();
        let mut s = LiveSequencer::new(p.clone(), Mode::Pattern, true).unwrap();
        assert!((0..500).any(|_| s.next_frame().unwrap()[0].abs() > 0.01));
        p.master = 0.0;
        s.update(p.clone()).unwrap();
        assert!((0..100).all(|_| s.next_frame().unwrap() == [0.0, 0.0]));
        p.master = 1.0;
        s.update(p).unwrap();
        assert!((0..500).any(|_| s.next_frame().unwrap()[0].abs() > 0.01));
    }
    #[test]
    fn live_loop_wrap_and_tempo_edit() {
        let mut p = Project::default();
        let mut s = LiveSequencer::new(p.clone(), Mode::Pattern, true).unwrap();
        for _ in 0..RATE as usize * 2 { s.next_frame().unwrap(); }
        assert_eq!(s.step(), Some(15));
        s.next_frame().unwrap();
        assert_eq!(s.step(), Some(0));
        p.bpm = 240; s.update(p).unwrap();
        for _ in 0..6000 { s.next_frame().unwrap(); }
        assert!(s.step().unwrap() >= 1);
    }
}
