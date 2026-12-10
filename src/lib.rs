//! Project model and offline audio engine; no GUI or audio-device dependency.
use serde::{Deserialize, Serialize};
use std::{f32::consts::TAU, path::Path};
pub mod media;
pub mod calibration;
pub mod midi;
pub mod compose;
pub mod fx;
pub mod soundfont;
pub mod compatibility;
pub mod clap_effect;
pub mod vst3_effect;

pub const TRACKS: usize = 16;
pub const PAGE_TRACKS: usize=8;
pub const STEPS: usize = 16;
pub const BARS: usize = 32;
pub const PAGE_BARS: usize = 8;
pub const PATTERNS: usize = 16;
pub const PAGE_PATTERNS:usize=4;
pub const PITCHES: usize = 72;
pub const PAGE_PITCHES:usize=24;
pub const LOW_NOTE: u8 = 24;
pub const ROOT_NOTE:u8=48;
pub const ROOT_ROW:usize=(ROOT_NOTE-LOW_NOTE)as usize;
pub const RATE: u32 = 44100;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Voice { Kick, Snare, Hat, Clap, Sine, Triangle, Saw, Square, Triple, Fm }
impl Voice {
    pub const ALL: [Self; 10] = [Self::Kick, Self::Snare, Self::Hat, Self::Clap, Self::Sine, Self::Triangle, Self::Saw, Self::Square, Self::Triple, Self::Fm];
    pub fn name(self) -> &'static str { match self {
        Self::Kick => "Kick", Self::Snare => "Snare", Self::Hat => "Hi-hat", Self::Clap => "Clap",
        Self::Sine => "Sine", Self::Triangle => "Triangle", Self::Saw => "Saw", Self::Square => "Square", Self::Triple => "Triple oscillator", Self::Fm => "FM synth",
    }}
    pub fn drum(self) -> bool { matches!(self, Self::Kick | Self::Snare | Self::Hat | Self::Clap) }
}

fn empty_notes()->Vec<[bool;STEPS]>{vec![[false;STEPS];PITCHES]}
fn empty_values()->Vec<[u8;STEPS]>{vec![[0;STEPS];PITCHES]}
fn matrix_compat<'de,T:serde::Deserialize<'de>+Copy+Default,D:serde::Deserializer<'de>>(d:D)->Result<Vec<[T;STEPS]>,D::Error>{
    let v=Vec::<[T;STEPS]>::deserialize(d)?;
    if v.len()==PITCHES{return Ok(v);}
    if v.len()==24{let mut a=vec![[T::default();STEPS];PITCHES];a[ROOT_ROW..ROOT_ROW+24].copy_from_slice(&v);return Ok(a);}
    Err(serde::de::Error::custom("Invalid note matrix size"))
}
fn extra_compat<'de,D:serde::Deserializer<'de>>(d:D)->Result<[Pattern;PATTERNS-1],D::Error>{
    let v=Vec::<Pattern>::deserialize(d)?;if v.len()>PATTERNS-1{return Err(serde::de::Error::custom("Too many patterns"));}
    let mut it=v.into_iter();Ok(std::array::from_fn(|_|it.next().unwrap_or_default()))
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pattern {
    pub steps: [bool; STEPS],
    #[serde(deserialize_with="matrix_compat")] pub notes: Vec<[bool;STEPS]>,
    #[serde(default="empty_values",deserialize_with="matrix_compat")]
    pub lengths: Vec<[u8;STEPS]>,
    #[serde(default="empty_values",deserialize_with="matrix_compat")]
    pub velocities: Vec<[u8;STEPS]>,
}
impl Default for Pattern {
    fn default() -> Self { Self { steps: [false; STEPS], notes: empty_notes(), lengths: empty_values(), velocities: empty_values() } }
}
impl Pattern {
    pub fn is_empty(&self)->bool{!self.steps.iter().any(|&v|v)&&!self.notes.iter().flatten().any(|&v|v)}
    fn validate(&self) -> bool {
        self.notes.len()==PITCHES&&self.lengths.len()==PITCHES&&self.velocities.len()==PITCHES&&self.lengths.iter().flatten().all(|&v| v <= STEPS as u8)
            && self.velocities.iter().flatten().all(|&v| v <= 127)
    }
}
// Older project files stored eight bars. Pad them rather than rejecting them.
fn bars_compat<'de,D:serde::Deserializer<'de>>(d:D)->Result<[bool;BARS],D::Error>{
    let v=Vec::<bool>::deserialize(d)?;if v.len()>BARS{return Err(serde::de::Error::custom("Too many bars"));}
    let mut a=[false;BARS];a[..v.len()].copy_from_slice(&v);Ok(a)
}
fn clips_compat<'de,D:serde::Deserializer<'de>>(d:D)->Result<[u8;BARS],D::Error>{
    let v=Vec::<u8>::deserialize(d)?;if v.len()>BARS{return Err(serde::de::Error::custom("Too many clips"));}
    let mut a=[0;BARS];a[..v.len()].copy_from_slice(&v);Ok(a)
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Track {
    pub voice: Voice,
    #[serde(default)] pub name:String,
    pub steps: [bool; STEPS],
    // Every cell is a sixteenth note. Each track has its own polyphonic pattern.
    #[serde(deserialize_with="matrix_compat")] pub notes: Vec<[bool;STEPS]>,
    #[serde(deserialize_with="bars_compat")] pub bars: [bool; BARS],
    #[serde(default,deserialize_with="extra_compat")] pub extra: [Pattern; PATTERNS - 1],
    #[serde(default="empty_values",deserialize_with="matrix_compat")] pub lengths: Vec<[u8;STEPS]>,
    #[serde(default="empty_values",deserialize_with="matrix_compat")] pub velocities: Vec<[u8;STEPS]>,
    #[serde(default,deserialize_with="clips_compat")] pub clip_patterns: [u8; BARS],
    #[serde(default)] pub gain_auto: [Option<f32>; BARS],
    #[serde(default)] pub pan_auto: [Option<f32>; BARS],
    #[serde(default)] pub audio: Option<media::AudioClip>,
    #[serde(default)] pub audio_extra:[Option<media::AudioClip>;media::AUDIO_SLOTS-1],
    #[serde(default)] pub synth: media::SynthSettings,
    #[serde(default)] pub fx:fx::ChannelFx,
    #[serde(default)] pub sf:Option<soundfont::Instrument>,
    pub gain: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
}
impl Track {
    fn new(voice: Voice) -> Self {
        Self { voice,name:String::new(), steps: [false; STEPS], notes: empty_notes(),
            bars: [false; BARS], extra: std::array::from_fn(|_| Pattern::default()), lengths: empty_values(), velocities: empty_values(), clip_patterns: [0; BARS], gain_auto:[None;BARS],pan_auto:[None;BARS], audio: None,audio_extra:std::array::from_fn(|_|None), synth: Default::default(),fx:Default::default(),sf:None, gain: 0.55, pan: 0.0, mute: false, solo: false }
    }
    pub fn clip(&self,slot:usize)->Option<&media::AudioClip>{if slot==0{self.audio.as_ref()}else{self.audio_extra.get(slot-1).and_then(|x|x.as_ref())}}
    pub fn clip_mut(&mut self,slot:usize)->Option<&mut media::AudioClip>{if slot==0{self.audio.as_mut()}else{self.audio_extra.get_mut(slot-1).and_then(|x|x.as_mut())}}
    pub fn set_clip(&mut self,slot:usize,a:Option<media::AudioClip>){if slot==0{self.audio=a;}else if let Some(x)=self.audio_extra.get_mut(slot-1){*x=a;}}
    pub fn clips(&self)->impl Iterator<Item=(usize,&media::AudioClip)>{(0..media::AUDIO_SLOTS).filter_map(move|i|self.clip(i).map(|a|(i,a)))}
    pub fn label(&self)->&str{if self.name.is_empty(){if let Some(sf)=&self.sf{&sf.preset_name}else{self.voice.name()}}else{&self.name}}
    pub fn pattern(&self, slot: usize) -> Pattern {
        if slot == 0 { Pattern { steps: self.steps, notes: self.notes.clone(), lengths: self.lengths.clone(), velocities: self.velocities.clone() } }
        else { self.extra[slot - 1].clone() }
    }
    fn pattern_ref(&self,slot:usize)->(&[bool;STEPS],&[[bool;STEPS]],&[[u8;STEPS]],&[[u8;STEPS]]){if slot==0{(&self.steps,&self.notes,&self.lengths,&self.velocities)}else{let p=&self.extra[slot-1];(&p.steps,&p.notes,&p.lengths,&p.velocities)}}
    pub fn set_pattern(&mut self, slot: usize, p: Pattern) {
        if slot == 0 { self.steps = p.steps; self.notes = p.notes; self.lengths = p.lengths; self.velocities = p.velocities; }
        else { self.extra[slot - 1] = p; }
    }
    pub fn move_clip(&mut self, from: usize, to: usize) -> bool {
        if from >= BARS || to >= BARS || from == to || !self.bars[from] || self.bars[to] { return false; }
        self.bars[to] = true; self.clip_patterns[to] = self.clip_patterns[from];
        self.bars[from] = false; self.clip_patterns[from] = 0; true
    }
}

fn tracks_compat<'de,D:serde::Deserializer<'de>>(d:D)->Result<[Track;TRACKS],D::Error>{
    let v=Vec::<Track>::deserialize(d)?;if v.len()>TRACKS{return Err(serde::de::Error::custom("Too many tracks"));}
    let mut it=v.into_iter();Ok(std::array::from_fn(|i|it.next().unwrap_or_else(||Track::new(Voice::ALL[i%Voice::ALL.len()]))))
}
fn session_compat<'de,D:serde::Deserializer<'de>>(d:D)->Result<[u8;TRACKS],D::Error>{let v=Vec::<u8>::deserialize(d)?;if v.len()>TRACKS{return Err(serde::de::Error::custom("Too many session tracks"));}let mut a=[0;TRACKS];a[..v.len()].copy_from_slice(&v);Ok(a)}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    pub version: u32,
    pub bpm: u16,
    pub master: f32,
    #[serde(deserialize_with="tracks_compat")] pub tracks: [Track; TRACKS],
    #[serde(default)] pub preview: u8,
    #[serde(default)] pub swing:f32,
    #[serde(default)] pub metronome:bool,
    #[serde(default)] pub mixer:fx::MixerFx,
    // Shared, path-free configuration: opening a project never authorizes native code.
    #[serde(default,skip_serializing_if="saved_rack_empty")] pub native_rack:std::sync::Arc<Vec<clap_effect::SavedInsert>>,
    // 0 = stopped; 1..=PATTERNS = requested clip. Latched by the engine on bar boundaries.
    #[serde(default,deserialize_with="session_compat")] pub session: [u8; TRACKS],
}
fn saved_rack_empty(rack:&std::sync::Arc<Vec<clap_effect::SavedInsert>>)->bool{rack.is_empty()}
impl Default for Project {
    fn default() -> Self {
        Self { version: 1, bpm: 120, master: 0.75, preview: 0, swing:0.,metronome:false,mixer:Default::default(), native_rack:Default::default(), session: [0; TRACKS],
            tracks: std::array::from_fn(|i| Track::new(Voice::ALL[i%Voice::ALL.len()])) }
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
            p.tracks[4].notes[ROOT_ROW+pitch][step] = true;
        }
        for step in [0, 8] {
            for pitch in [12, 15, 19] { p.tracks[5].notes[ROOT_ROW+pitch][step] = true; }
        }
        p.tracks[5].gain = 0.27;
        for b in 0..4 { for t in 0..6 { p.tracks[t].bars[b] = true; } }
        for t in 0..6 {
            p.session[t] = 1;
            let mut variation = p.tracks[t].pattern(0);
            if t < 4 { variation.steps[15] = true; }
            else { variation.notes[ROOT_ROW+7][15] = true; }
            p.tracks[t].set_pattern(1, variation);
            p.tracks[t].clip_patterns[3] = 1;
        }
        p
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 { return Err("Unsupported project version".into()); }
        if !(40..=240).contains(&self.bpm) { return Err("BPM must be 40–240".into()); }
        if !self.master.is_finite() || !(0.0..=1.0).contains(&self.master) { return Err("Invalid master gain".into()); }
        if !self.swing.is_finite()||!(0.0..=0.45).contains(&self.swing){return Err("Invalid swing".into());}
        if self.preview as usize >= PATTERNS || self.session.iter().any(|&v| v as usize > PATTERNS) { return Err("Invalid pattern selection".into()); }
        for t in &self.tracks {
            if t.name.chars().count()>80{return Err("Track name exceeds 80 characters".into());}t.synth.validate()?;t.fx.validate()?;if let Some(sf)=&t.sf{sf.validate()?;}
            if t.gain_auto.iter().flatten().any(|v|!v.is_finite()||!(0.0..=1.0).contains(v))||t.pan_auto.iter().flatten().any(|v|!v.is_finite()||!(-1.0..=1.0).contains(v)){return Err("Invalid automation point".into());}
            for (_,a) in t.clips(){a.validate()?;}
            if t.clip_patterns.iter().any(|&v| v as usize >= PATTERNS)
                || !t.pattern(0).validate() || t.extra.iter().any(|p| !p.validate()) {
                return Err("Invalid clip, note length or velocity".into());
            }
            if !t.gain.is_finite() || !(0.0..=1.0).contains(&t.gain)
                || !t.pan.is_finite() || !(-1.0..=1.0).contains(&t.pan) {
                return Err("Invalid mixer values".into());
            }
        }
        self.mixer.validate()?;
        clap_effect::validate_saved_rack(&self.native_rack)?;
        if self.tracks.iter().filter_map(|t|t.sf.as_ref()).map(|s|s.bytes.len()).sum::<usize>()>soundfont::MAX_SF_BYTES{return Err("Embedded SoundFont pool exceeds 64 MiB".into());}
        if self.tracks.iter().flat_map(|t|t.clips()).map(|(_,a)|a.stored_frames()).sum::<usize>()>media::MAX_AUDIO_FRAMES*8{return Err("Project audio pool exceeds 240 seconds of stereo PCM".into());}
        Ok(())
    }
    pub fn save(&self, path: &Path) -> Result<(), String> {
        self.validate()?;
        use std::io::Write;
        let dir=path.parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or_else(||Path::new("."));
        let mut tmp=tempfile::NamedTempFile::new_in(dir).map_err(|e|e.to_string())?;
        { let mut w=std::io::BufWriter::new(tmp.as_file_mut());serde_json::to_writer(&mut w,self).map_err(|e|e.to_string())?;w.flush().map_err(|e|e.to_string())?; }
        if tmp.as_file().metadata().map_err(|e|e.to_string())?.len()>160*1024*1024{return Err("Project exceeds 160 MiB".into());}
        tmp.as_file().sync_all().map_err(|e|e.to_string())?;
        tmp.persist(path).map_err(|e|e.to_string())?;Ok(())
    }
    pub fn load(path: &Path) -> Result<Self, String> {
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        if file.metadata().map_err(|e| e.to_string())?.len() > 160 * 1024 * 1024 {
            return Err("Project exceeds 160 MiB".into());
        }
        let mut p: Self = serde_json::from_reader(std::io::BufReader::new(file)).map_err(|e| e.to_string())?;
        for t in &mut p.tracks{if let Some(s)=&mut t.sf{s.hydrate()?;}}
        p.validate()?;
        Ok(p)
    }
    pub fn song_bars(&self) -> usize {
        {
            let midi = (0..BARS).rfind(|&b| self.tracks.iter().any(|t| t.bars[b])).map_or(1, |b| b + 1);
            let audio = self.tracks.iter().flat_map(|t|t.clips().map(|(_,a)|a)).filter(|a| !a.sampler).map(|a| a.start_bar as usize + ((a.frames() as f64 / RATE as f64) / (240.0 / self.bpm as f64)).ceil() as usize).max().unwrap_or(1);
            midi.max(audio).min(BARS)
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Mode { Pattern, Song, Session }

fn noise(seed: &mut u32) -> f32 {
    *seed ^= *seed << 13; *seed ^= *seed >> 17; *seed ^= *seed << 5;
    (*seed as f64 / u32::MAX as f64 * 2.0 - 1.0) as f32
}
fn hit(voice: Voice, pitch: u8, seconds: f32, gate: f32, seed: &mut u32, synth: media::SynthSettings) -> f32 {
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
                Voice::Triple => ((TAU * phase).sin() + 0.55 * (TAU * seconds * hz * 1.006).sin() + 0.4 * (TAU * seconds * hz * 0.5).sin()) / 1.95,
                Voice::Fm => (TAU * phase + 1.8 * (-seconds * 5.0).exp() * (TAU * phase * 2.0).sin()).sin(),
                Voice::Triangle => (1..=harmonics).step_by(2).map(|n| {
                    let sign = if n % 4 == 1 { 1.0 } else { -1.0 };
                    sign * (TAU * phase * n as f32).sin() / (n * n) as f32
                }).sum::<f32>() * 0.8,
                Voice::Saw => (1..=harmonics).map(|n| (TAU * phase * n as f32).sin() / n as f32).sum::<f32>() * 0.55,
                Voice::Square => (1..=harmonics).step_by(2).map(|n| (TAU * phase * n as f32).sin() / n as f32).sum::<f32>() * 0.7,
                _ => 0.0,
            };
            value * synth.envelope(seconds, gate) * 0.65
        }
    }
}

// One rounded boundary per step avoids cumulative timing drift. Stereo mix is
// deterministic and shared by playback and export; tails stop at the song boundary.
pub fn render(p: &Project, mode: Mode) -> Result<Vec<f32>, String> {
    let mut q=p.clone();q.metronome=false;
    let mut engine = LiveSequencer::new(q, mode, false)?;
    let bars = if matches!(mode, Mode::Song) { p.song_bars() } else { 1 };
    let frames = (RATE as f64 * 60.0 / p.bpm as f64 * 4.0 * bars as f64).round() as usize;
    let mut out = Vec::with_capacity(frames * 2);
    while let Some(frame) = engine.next_frame() { out.extend_from_slice(&frame); }
    Ok(out)
}

/// Stream directly into a sibling temporary file. A failed render never
/// truncates an existing destination and long songs need no full-song buffer.
pub fn export_wav(path: &Path, p: &Project, mode: Mode) -> Result<(), String> {
    export_wav_impl(path,p,mode,true)
}
pub(crate) fn export_wav_new(path:&Path,p:&Project,mode:Mode)->Result<(),String>{
    export_wav_impl(path,p,mode,false)
}
fn export_wav_impl(path:&Path,p:&Project,mode:Mode,replace:bool)->Result<(),String>{
    p.validate()?;
    let dir=path.parent().filter(|x|!x.as_os_str().is_empty()).unwrap_or_else(||Path::new("."));
    let mut tmp=tempfile::NamedTempFile::new_in(dir).map_err(|e|e.to_string())?;
    let mut q=p.clone();q.metronome=false;let mut engine=LiveSequencer::new(q,mode,false)?;
    {
        let mut writer=hound::WavWriter::new(std::io::BufWriter::new(tmp.as_file_mut()),hound::WavSpec{
            channels:2,sample_rate:RATE,bits_per_sample:16,sample_format:hound::SampleFormat::Int,
        }).map_err(|e|e.to_string())?;
        while let Some(frame)=engine.next_frame(){for x in frame{
            if !x.is_finite(){return Err("Non-finite render sample".into());}
            writer.write_sample((x.clamp(-1.,1.)*i16::MAX as f32).round()as i16).map_err(|e|e.to_string())?;
        }}
        writer.finalize().map_err(|e|e.to_string())?;
    }
    tmp.as_file().sync_all().map_err(|e|e.to_string())?;
    if replace{tmp.persist(path).map_err(|e|e.to_string())?;}else{tmp.persist_noclobber(path).map_err(|e|e.to_string())?;}Ok(())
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
    gate: f32, seed: u32, velocity: f32, synth: media::SynthSettings,
}
struct ActiveClip{track:usize,slot:usize,pitch:u8,pos:f64,speed:f64,velocity:f32,clip:media::AudioClip}
/// An immutable project validated on the control thread, not the audio callback.
#[derive(Clone)]
pub struct ProjectSnapshot(std::sync::Arc<Project>);
impl ProjectSnapshot {
    pub fn new(project: Project) -> Result<Self,String> {
        project.validate()?; Ok(Self(std::sync::Arc::new(project)))
    }
    pub fn project(&self)->&Project { &self.0 }
}
/// A post-fader channel frame, before bus and master processing. Routing,
/// send, click and fade metadata travel with the audio through delay lines.
#[derive(Clone,Copy)]
pub struct MixFrame {
    pub channels:[[f32;2];TRACKS],
    routes:[u8;TRACKS], sends:[f32;TRACKS],
    pub channel_gain:[[f32;2];TRACKS],
    mixer:fx::MixerFx, click:f32, gain:f32, fade:f32,
}
impl MixFrame {
    pub fn silence()->Self{Self{channels:[[0.;2];TRACKS],routes:[0;TRACKS],sends:[0.;TRACKS],channel_gain:[[0.;2];TRACKS],mixer:fx::MixerFx::default(),click:0.,gain:0.,fade:0.}}
}
pub struct LiveSequencer {
    project: std::sync::Arc<Project>,
    mode: Mode,
    looping: bool,
    next_step: usize,
    playing_step: Option<usize>,
    remaining: usize,
    boundary: f64,
    frame: usize,
    voices: Vec<ActiveVoice>,
    mix: [(f32, f32); TRACKS],
    session: [u8; TRACKS],
    peaks: [f32; TRACKS],
    audio_voices:Vec<ActiveClip>,
    filters: [[f32; 2]; TRACKS],
    delay: Vec<[f32; 2]>,
    delay_pos: usize,
    click_age:usize,
    click_accent:bool,
    rack:fx::Rack,
    soundfonts:[Option<soundfont::Playback>;TRACKS],
    native_tracks:[bool;TRACKS],native_velocity:[[u8;128];TRACKS],native_end:[[usize;128];TRACKS],
}
impl LiveSequencer {
    pub fn new(project: Project, mode: Mode, looping: bool) -> Result<Self, String> {
        let project=std::sync::Arc::new(project);
        Self::from_shared(project,mode,looping)
    }
    pub fn from_shared(project:std::sync::Arc<Project>,mode:Mode,looping:bool)->Result<Self,String>{
        project.validate()?;
        let mut soundfonts=std::array::from_fn(|_|None);
        for (i,t) in project.tracks.iter().enumerate(){if let Some(inst)=&t.sf{soundfonts[i]=Some(soundfont::Playback::new(inst)?);}}
        let mut s = Self { project, mode, looping, next_step: 0, playing_step: None,
            remaining: 0, boundary: 0.0, frame: 0, voices: Vec::with_capacity(2048),
            mix: [(0.0, 0.0); TRACKS], session: [0; TRACKS], peaks: [0.0; TRACKS], audio_voices:Vec::with_capacity(128), filters: [[0.0; 2]; TRACKS], delay: vec![[0.0;2]; (RATE as usize * 3 / 10) * TRACKS], delay_pos: 0,click_age:usize::MAX,click_accent:false,rack:fx::Rack::new(),soundfonts,native_tracks:[false;TRACKS],native_velocity:[[0;128];TRACKS],native_end:[[0;128];TRACKS] };
        s.refresh_mix();
        Ok(s)
    }
    pub fn update(&mut self, project: Project) -> Result<(), String> {
        project.validate()?;
        self.update_shared(std::sync::Arc::new(project));Ok(())
    }
    // GUI publishes immutable, already-validated snapshots. Do not deep-clone on the audio callback.
    pub(crate) fn update_shared(&mut self,project:std::sync::Arc<Project>){self.project=project;self.refresh_mix();
    }
    pub fn apply_snapshot(&mut self,project:std::sync::Arc<Project>)->Result<(),String>{project.validate()?;self.update_shared(project);Ok(())}
    pub fn apply_validated_snapshot(&mut self,project:ProjectSnapshot){self.update_shared(project.0);}
    pub fn from_snapshot(project:ProjectSnapshot,mode:Mode,looping:bool)->Result<Self,String>{Self::from_shared(project.0,mode,looping)}
    pub fn set_native_track(&mut self,track:Option<usize>)->Result<(),String>{
        self.set_native_tracks(&track.into_iter().collect::<Vec<_>>())
    }
    pub fn set_native_tracks(&mut self,tracks:&[usize])->Result<(),String>{
        if tracks.iter().any(|&t|t>=TRACKS){return Err("Invalid native instrument track".into());}
        self.native_tracks=[false;TRACKS];
        for &t in tracks{self.native_tracks[t]=true;}
        self.native_velocity=[[0;128];TRACKS];self.native_end=[[0;128];TRACKS];Ok(())
    }
    // Each instrument has independent key gates; identical pitches on different
    // tracks must not share note state. Built-in voices remain the dry fallback.
    pub fn native_notes_for(&self,track:usize)->[u8;128]{
        if track>=TRACKS||!self.native_tracks[track]{return [0;128];}
        let frame=self.frame.saturating_sub(1);
        std::array::from_fn(|k|if frame<self.native_end[track][k]{self.native_velocity[track][k]}else{0})
    }
    pub fn native_notes(&self)->[u8;128]{
        self.native_tracks.iter().position(|&x|x).map_or([0;128],|i|self.native_notes_for(i))
    }
    pub fn step(&self) -> Option<usize> { self.playing_step }
    pub fn session(&self) -> [u8; TRACKS] { self.session }
    pub fn take_peaks(&mut self) -> [f32; TRACKS] { std::mem::take(&mut self.peaks) }
    fn refresh_mix(&mut self) {
        let solo = self.project.tracks.iter().any(|t| t.solo && !t.mute);
        for (i, t) in self.project.tracks.iter().enumerate() {
            self.rack.configure(i,t.fx);
            let at=self.playing_step.unwrap_or(0)as f32/STEPS as f32;
            let (gain,pan)=if matches!(self.mode,Mode::Song){(automation(&t.gain_auto,at,t.gain),automation(&t.pan_auto,at,t.pan))}else{(t.gain,t.pan)};
            let angle = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
            self.mix[i] = if t.mute || (solo && !t.solo) { (0.0, 0.0) }
                else { (angle.cos() * gain, angle.sin() * gain) };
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
        let swing=if step%2==0{1.0+self.project.swing as f64}else{1.0-self.project.swing as f64};
        self.boundary += sp*swing;
        self.remaining = (self.boundary.round() as usize).saturating_sub(self.frame).max(1);
        self.playing_step = Some(n);
        self.next_step += 1;
        self.refresh_mix();
        if step%4==0{self.click_age=0;self.click_accent=step==0;}
        if step == 0 && matches!(self.mode, Mode::Session) { self.session = self.project.session; }
        for (i, t) in self.project.tracks.iter().enumerate() {
            if step == 0 && matches!(self.mode, Mode::Song) {
                if bar==0{self.audio_voices.retain(|v|v.track!=i||v.clip.sampler);}
                for (slot,a) in t.clips().filter(|(_,a)|!a.sampler&&a.start_bar as usize==bar){
                    self.audio_voices.retain(|v|v.track!=i||v.slot!=slot);
                    if self.audio_voices.len()==self.audio_voices.capacity(){self.audio_voices.remove(0);}
                    self.audio_voices.push(ActiveClip{track:i,slot,pitch:LOW_NOTE,pos:0.,speed:1.,velocity:1.,clip:a.clone()});
                }
            }
            let slot = match self.mode {
                Mode::Pattern => self.project.preview as usize,
                Mode::Song => { if !t.bars[bar] { continue; } t.clip_patterns[bar] as usize }
                Mode::Session => { if self.session[i] == 0 { continue; } self.session[i] as usize - 1 }
            };
            let (steps,notes,lengths,velocities)=t.pattern_ref(slot);
            let has_sampler=t.clips().any(|(_,a)|a.sampler);
            for row in 0..PITCHES {
                let triggered = (row == ROOT_ROW && steps[step]) || (!t.voice.drum() && notes[row][step]);
                if self.native_tracks[i]&&((row==ROOT_ROW&&steps[step])||notes[row][step]){
                    let key=(LOW_NOTE+row as u8)as usize;let vel=velocities[row][step];
                    self.native_velocity[i][key]=if vel==0{100}else{vel};
                    let length=lengths[row][step].max(1).min((STEPS-step)as u8)as f64;
                    self.native_end[i][key]=self.frame+(sp*(length-0.15))as usize;
                }
                if triggered && has_sampler {
                    let pitch=LOW_NOTE+row as u8;let vel=velocities[row][step];let velocity=if vel==0{1.}else{vel as f32/127.};
                    for (slot,a) in t.clips().filter(|(_,a)|a.sampler){self.audio_voices.retain(|v|v.track!=i||v.slot!=slot||v.pitch!=pitch);if self.audio_voices.len()==self.audio_voices.capacity(){self.audio_voices.remove(0);}self.audio_voices.push(ActiveClip{track:i,slot,pitch,pos:0.,speed:2.0_f64.powf((row as f64-ROOT_ROW as f64)/12.),velocity,clip:a.clone()});}
                }
                if triggered && !has_sampler {
                    if let Some(sf)=self.soundfonts[i].as_mut(){let length=lengths[row][step].max(1).min((STEPS-step)as u8);let velocity=velocities[row][step];sf.note(row,if velocity==0{100}else{velocity},self.frame+(sp*(length as f64-0.15))as usize);continue;}
                    let pitch = LOW_NOTE + row as u8;
                    let length_steps = lengths[row][step].max(1).min((STEPS - step) as u8);
                    let gate = (sp / RATE as f64 * (length_steps as f64 - 0.15)) as f32;
                    let length = ((if t.voice.drum() { 0.32 } else { gate + t.synth.release }) * RATE as f32) as usize;
                    let vel = velocities[row][step];
                    let velocity = if vel == 0 { 1.0 } else { vel as f32 / 127.0 };
                    // Cap worst-case polyphony and steal oldest voices rather than allocate indefinitely.
                    if self.voices.len() == self.voices.capacity() { self.voices.remove(0); }
                    self.voices.push(ActiveVoice { track: i, voice: t.voice, pitch, age: 0, length, gate, velocity, synth: t.synth,
                        seed: 1 + (i * 193 + bar * 53 + step * 7 + pitch as usize) as u32 });
                }
            }
        }
        true
    }
    pub fn next_frame(&mut self) -> Option<[f32; 2]> {
        let frame=self.next_mix_frame()?;
        Some(self.finish_mix(frame))
    }
    /// Advance source and channel DSP by one sample; finish_mix must consume
    /// the resulting frames in order (possibly after a fixed alignment delay).
    pub fn next_mix_frame(&mut self) -> Option<MixFrame> {
        if self.remaining == 0 && !self.start_step() { return None; }
        let mut mixed=MixFrame::silence();
        let mut channels = [[0.0_f32; 2]; TRACKS];
        for v in &mut self.voices {
            let x = hit(v.voice, v.pitch, v.age as f32 / RATE as f32, v.gate, &mut v.seed, v.synth) * v.velocity;
            channels[v.track][0] += x; channels[v.track][1] += x;
            v.age += 1;
        }
        self.voices.retain(|v| v.age < v.length);
        for v in &mut self.audio_voices{if let Some(x)=v.clip.sample_at(v.pos){channels[v.track][0]+=x[0]*v.velocity;channels[v.track][1]+=x[1]*v.velocity;}v.pos+=v.speed;}
        self.audio_voices.retain(|v|v.pos<v.clip.frames()as f64);
        for i in 0..TRACKS {
            if let Some(sf)=self.soundfonts[i].as_mut(){let x=sf.frame(self.frame);channels[i][0]+=x[0];channels[i][1]+=x[1];}
            let channel_fx=self.project.tracks[i].fx;
            channels[i]=self.rack.channel(i,channels[i],channel_fx);
            let settings = self.project.tracks[i].synth;
            let (l, r) = self.mix[i];mixed.channel_gain[i]=[l,r];
            let d = self.delay_pos * TRACKS + i;
            let delayed = self.delay[d];
            for (ch, gain) in [l,r].into_iter().enumerate() {
                let alpha = if settings.cutoff >= 0.999 {1.0} else {0.004 + settings.cutoff * settings.cutoff * 0.7};
                self.filters[i][ch] += alpha * (channels[i][ch] - self.filters[i][ch]);
                let input = self.filters[i][ch] * gain;
                self.delay[d][ch] = if gain==0.0 {0.0} else {input + delayed[ch] * settings.delay * 0.5};
                let value = if gain == 0.0 {0.0} else {input + delayed[ch] * settings.delay * 0.55};
                self.peaks[i] = self.peaks[i].max(value.abs());
                mixed.channels[i][ch]=value;
            }
            mixed.routes[i]=channel_fx.bus;
            mixed.sends[i]=channel_fx.reverb_send;
        }
        mixed.mixer=self.project.mixer;
        self.delay_pos = (self.delay_pos + 1) % (self.delay.len()/TRACKS);
        if self.click_age < (RATE as usize/30) {
            if self.project.metronome {let t=self.click_age as f32/RATE as f32;let hz=if self.click_accent{1800.}else{1200.};let click=(TAU*hz*t).sin()*(-t*130.).exp()*0.18;mixed.click=click;}
            self.click_age+=1;
        }
        self.remaining -= 1;
        self.frame += 1;
        let gain = self.project.master * 0.72;
        let fade = if !self.looping && self.remaining < 128 && self.next_step >= (if matches!(self.mode, Mode::Song) { self.project.song_bars() } else { 1 }) * STEPS {
            (self.remaining as f32 / 128.0).min(1.0)
        } else { 1.0 };
        mixed.gain=gain;mixed.fade=fade;Some(mixed)
    }
    /// Mix one aligned post-fader frame through the built-in bus and master DSP.
    pub fn finish_mix(&mut self,frame:MixFrame)->[f32;2]{
        let mut out=[0.;2];let mut buses=[[0.;2];2];let mut send=[0.;2];
        for i in 0..TRACKS{for ch in 0..2{
            let v=frame.channels[i][ch];let route=frame.routes[i];
            if route==0{out[ch]+=v;}else{buses[route as usize-1][ch]+=v;}
            send[ch]+=v*frame.sends[i];
        }}
        out=self.rack.mix(out,buses,send,frame.mixer);
        for x in &mut out{*x=((*x+frame.click)*frame.gain).tanh()*frame.fade;}
        out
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

#[cfg(test)]
mod hybrid_tests {
    use super::*;
    #[test]
    fn legacy_projects_and_pattern_slots() {
        let mut json = serde_json::to_value(Project::demo()).unwrap();
        for key in ["preview", "session"] { json.as_object_mut().unwrap().remove(key); }
        for t in json["tracks"].as_array_mut().unwrap() {
            for k in ["extra","lengths","velocities","clip_patterns"] { t.as_object_mut().unwrap().remove(k); }
        }
        let p: Project = serde_json::from_value(json).unwrap();
        assert!(p.validate().is_ok());
        assert!(p.tracks[0].pattern(0).steps[0]);
        assert!(!p.tracks[0].pattern(1).steps[0]);
    }
    #[test]
    fn clip_move_and_pattern_render() {
        let mut p = Project::default();
        p.tracks[0].extra[0].steps[0] = true;
        p.tracks[0].bars[0] = true; p.tracks[0].clip_patterns[0] = 1;
        assert!(p.tracks[0].move_clip(0, 1));
        assert!(!p.tracks[0].move_clip(0, 2));
        assert_eq!(p.tracks[0].clip_patterns[1], 1);
        let x = render(&p, Mode::Song).unwrap();
        assert!(x[..RATE as usize * 4].iter().all(|&v| v == 0.0));
        assert!(x[RATE as usize * 4..].iter().any(|v| v.abs() > 0.01));
    }
    #[test]
    fn session_changes_quantize_to_bar() {
        let mut p = Project::default();
        p.session[0] = 1;
        let mut e = LiveSequencer::new(p.clone(), Mode::Session, true).unwrap();
        e.next_frame(); assert_eq!(e.session()[0], 1);
        p.session[0] = 2; e.update(p).unwrap();
        for _ in 1..RATE as usize * 2 { e.next_frame(); }
        assert_eq!(e.session()[0], 1);
        e.next_frame(); assert_eq!(e.session()[0], 2);
    }
    #[test]
    fn note_length_and_velocity_affect_sound() {
        let mut p = Project::default();
        p.tracks[4].notes[0][0] = true;
        let short = render(&p, Mode::Pattern).unwrap();
        p.tracks[4].lengths[0][0] = 4;
        let long = render(&p, Mode::Pattern).unwrap();
        assert!(short[20000..30000].iter().all(|&x| x == 0.0));
        assert!(long[20000..30000].iter().any(|x| x.abs() > 0.01));
        p.tracks[4].velocities[0][0] = 15;
        let quiet = render(&p, Mode::Pattern).unwrap();
        assert!(quiet[1000].abs() < long[1000].abs());
    }
}

// Short audition buffer for keyboard and MIDI input; independent of song transport.
pub fn audition(voice:Voice,pitch:u8,velocity:u8,synth:media::SynthSettings)->Vec<f32>{
    let gate=if voice.drum(){0.25}else{1.5};let duration=if voice.drum(){0.32}else{gate+synth.release};
    let mut out=Vec::with_capacity((duration*RATE as f32)as usize*2);let mut seed=1+pitch as u32;let mut filter=0.;
    for i in 0..(duration*RATE as f32)as usize {let x=hit(voice,pitch,i as f32/RATE as f32,gate,&mut seed,synth)*velocity as f32/127.*0.55;
        let a=if synth.cutoff>=0.999{1.}else{0.004+synth.cutoff*synth.cutoff*0.7};filter+=a*(x-filter);out.extend([filter,filter]);}
    out
}

/// Piecewise-linear automation between bar-start keyframes, evaluated at step boundaries.
/// Before the first point the manual mixer value remains in force.
pub fn automation(points:&[Option<f32>;BARS],at:f32,base:f32)->f32{
    let i=(at.floor().max(0.)as usize).min(BARS-1);
    let Some(a)=(0..=i).rev().find(|&j|points[j].is_some())else{return base;};
    let v=points[a].unwrap();
    if let Some(b)=((a+1)..BARS).find(|&j|points[j].is_some()){
        let t=((at-a as f32)/(b-a)as f32).clamp(0.,1.);v+(points[b].unwrap()-v)*t
    }else{v}
}
#[cfg(test)]
mod arrangement_tests{
    use super::*;
    #[test]fn legacy_eight_bar_load(){let mut json=serde_json::to_value(Project::demo()).unwrap();for t in json["tracks"].as_array_mut().unwrap(){t["bars"].as_array_mut().unwrap().truncate(8);t["clip_patterns"].as_array_mut().unwrap().truncate(8);t.as_object_mut().unwrap().remove("gain_auto");t.as_object_mut().unwrap().remove("pan_auto");}let p:Project=serde_json::from_value(json).unwrap();assert!(p.validate().is_ok());assert!(p.tracks[0].bars[0]);assert!(!p.tracks[0].bars[31]);}
    #[test]fn automation_points(){let mut a=[None;BARS];a[1]=Some(0.2);a[3]=Some(0.8);assert_eq!(automation(&a,0.5,0.9),0.9);assert!((automation(&a,2.,0.)-0.5).abs()<1e-6);assert_eq!(automation(&a,31.,0.),0.8);}
    #[test]fn swing_preserves_duration(){let mut p=Project::default();p.swing=0.4;assert_eq!(render(&p,Mode::Pattern).unwrap().len(),RATE as usize*4);p.tracks[0].bars[31]=true;assert_eq!(p.song_bars(),32);}
    #[test]fn metronome_not_exported(){let mut p=Project::default();p.metronome=true;let x=render(&p,Mode::Pattern).unwrap();assert!(x.iter().all(|&v|v==0.));let mut e=LiveSequencer::new(p,Mode::Pattern,false).unwrap();assert!((0..100).any(|_|e.next_frame().unwrap()[0].abs()>0.01));}
}

#[cfg(test)]mod multi_audio_tests{use super::*;
#[test]fn multiple_clips_and_song_length(){let mut p=Project::default();let a=media::AudioClip::from_pcm("one".into(),vec![[10000,10000];1000],1).unwrap();let b=media::AudioClip::from_pcm("two".into(),vec![[10000,10000];1000],2).unwrap();p.tracks[0].set_clip(0,Some(a));p.tracks[0].set_clip(1,Some(b));assert_eq!(p.song_bars(),3);let x=render(&p,Mode::Song).unwrap();assert!(x[RATE as usize*4+500..RATE as usize*4+1000].iter().any(|v|v.abs()>0.01));assert!(x[RATE as usize*8+500..RATE as usize*8+1000].iter().any(|v|v.abs()>0.01));}
}

#[cfg(test)]mod expanded_tests{use super::*;
#[test]fn old_pitch_track_pattern_migration(){
    let mut v=serde_json::to_value(Project::demo()).unwrap();
    v["tracks"].as_array_mut().unwrap().truncate(8);v["session"].as_array_mut().unwrap().truncate(8);
    fn shrink(p:&mut serde_json::Value){for name in ["notes","lengths","velocities"]{let a=p[name].as_array_mut().unwrap();*a=a[ROOT_ROW..ROOT_ROW+24].to_vec();}}
    for t in v["tracks"].as_array_mut().unwrap(){shrink(t);let a=t["extra"].as_array_mut().unwrap();a.truncate(3);for p in a{shrink(p);}}
    let p:Project=serde_json::from_value(v).unwrap();assert!(p.validate().is_ok());assert!(p.tracks[4].notes[ROOT_ROW][0]);assert!(!p.tracks[4].notes[0][0]);assert_eq!(p.tracks.len(),16);assert!(p.tracks[15].pattern(15).is_empty());
}
}

#[cfg(test)]
mod release_candidate_tests {
    use super::*;
    #[test]
    fn recovered_project_and_validated_snapshot_round_trip() {
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("recovery.rgm");
        let mut p=Project::demo();p.bpm=137;p.tracks[15].name="Recovery test".into();
        p.save(&path).unwrap();let loaded=Project::load(&path).unwrap();
        assert_eq!(loaded.bpm,137);assert_eq!(loaded.tracks[15].name,"Recovery test");
        let snap=ProjectSnapshot::new(loaded).unwrap();
        let mut engine=LiveSequencer::from_snapshot(snap.clone(),Mode::Song,false).unwrap();
        engine.apply_validated_snapshot(snap);assert!(engine.next_frame().is_some());
        p.bpm=0;assert!(ProjectSnapshot::new(p).is_err());
    }
}

#[cfg(test)]mod safe_export_tests{use super::*;
#[test]fn failed_export_preserves_existing_file(){
    let d=tempfile::tempdir().unwrap();let file=d.path().join("keep.wav");std::fs::write(&file,b"keep").unwrap();
    let mut p=Project::default();p.bpm=0;assert!(export_wav(&file,&p,Mode::Pattern).is_err());
    assert_eq!(std::fs::read(&file).unwrap(),b"keep");
    p.bpm=240;assert!(export_wav_new(&file,&p,Mode::Pattern).is_err());assert_eq!(std::fs::read(&file).unwrap(),b"keep");
}
#[test]fn streamed_samples_match_renderer(){
    let d=tempfile::tempdir().unwrap();let file=d.path().join("out.wav");let mut p=Project::demo();p.bpm=240;
    export_wav(&file,&p,Mode::Pattern).unwrap();let mut r=hound::WavReader::open(file).unwrap();
    let expected:Vec<i16>=render(&p,Mode::Pattern).unwrap().into_iter().map(|v|(v*i16::MAX as f32).round()as i16).collect();
    assert_eq!(r.samples::<i16>().collect::<Result<Vec<_>,_>>().unwrap(),expected);
}}
