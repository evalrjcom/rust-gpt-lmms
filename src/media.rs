//! Bounded embedded PCM media, non-destructive edits and stems.
use super::*;
use std::{sync::Arc,path::PathBuf};
pub const MAX_AUDIO_FRAMES: usize = RATE as usize * 30;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AudioClip {
    pub name: String,
    pub pcm: Arc<Vec<[i16;2]>>,
    pub start_bar: u8,
    pub trim_start: usize,
    pub trim_end: usize,
    pub fade: u16,
    pub sampler: bool,
}
impl AudioClip {
    pub fn validate(&self) -> Result<(),String> {
        if self.pcm.len() > MAX_AUDIO_FRAMES || self.trim_start >= self.trim_end || self.trim_end > self.pcm.len() || self.start_bar as usize >= BARS || self.fade > 2000 {
            return Err("Invalid audio clip bounds".into());
        } Ok(())
    }
    pub fn frames(&self) -> usize { self.trim_end.saturating_sub(self.trim_start) }
    pub fn sample(&self, i: usize) -> Option<[f32;2]> {
        if i >= self.frames() {return None;}
        let a = self.pcm[self.trim_start + i];
        let f = (self.fade as usize * RATE as usize / 1000).min(self.frames()/2);
        let env = if f == 0 {1.0} else {(i.min(self.frames()-1-i) as f32/f as f32).min(1.0)};
        Some([a[0] as f32/32768.0*env,a[1] as f32/32768.0*env])
    }
    pub fn from_pcm(name: String, pcm: Vec<[i16;2]>, start_bar:u8) -> Result<Self,String> {
        let n=pcm.len(); let a=Self{name,pcm:Arc::new(pcm),start_bar,trim_start:0,trim_end:n,fade:5,sampler:false}; a.validate()?;Ok(a)
    }
    pub fn import(path: &Path, start_bar:u8) -> Result<Self,String> {
        let mut r=hound::WavReader::open(path).map_err(|e|e.to_string())?;
        let spec=r.spec(); let channels=spec.channels as usize;
        if !(1..=2).contains(&channels) || !(8000..=192000).contains(&spec.sample_rate) || r.duration() as u64 > spec.sample_rate as u64*30 {return Err("WAV must be mono/stereo, 8–192 kHz, at most 30 seconds".into());}
        let raw:Vec<f32>=match spec.sample_format {
            hound::SampleFormat::Float=>r.samples::<f32>().collect::<Result<Vec<_>,_>>().map_err(|e|e.to_string())?,
            hound::SampleFormat::Int=>{let scale=2_f32.powi(spec.bits_per_sample as i32-1); r.samples::<i32>().map(|v|v.map(|x|x as f32/scale)).collect::<Result<Vec<_>,_>>().map_err(|e|e.to_string())?}
        };
        let pcm=resample(&raw,channels,spec.sample_rate)?;
        Self::from_pcm(path.file_name().unwrap_or_default().to_string_lossy().into_owned(),pcm,start_bar)
    }
}
pub fn resample(raw:&[f32], channels:usize, rate:u32)->Result<Vec<[i16;2]>,String>{
    if channels==0 || rate==0 || raw.len()<channels {return Err("Empty or invalid PCM".into());}
    let frames=raw.len()/channels;
    let n=((frames as u64*RATE as u64/rate as u64) as usize).min(MAX_AUDIO_FRAMES);
    if n==0 {return Err("Empty audio".into());}
    let mut pcm=Vec::with_capacity(n);
    for i in 0..n {
        let x=i as f64*rate as f64/RATE as f64; let a=(x as usize).min(frames-1);let b=(a+1).min(frames-1);let frac=x.fract() as f32;
        let sample=|c:usize|{let c=c.min(channels-1);let v=raw[a*channels+c]*(1.-frac)+raw[b*channels+c]*frac;((if v.is_finite(){v.clamp(-1.,1.)}else{0.})*32767.) as i16};
        pcm.push([sample(0),sample(1)]);
    } Ok(pcm)
}
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]
pub struct SynthSettings {pub attack:f32,pub decay:f32,pub sustain:f32,pub release:f32,pub cutoff:f32,pub delay:f32}
impl Default for SynthSettings {fn default()->Self{Self{attack:0.004,decay:0.08,sustain:1.,release:0.04,cutoff:1.,delay:0.}}}
impl SynthSettings {
    pub fn validate(&self)->Result<(),String>{
        if [self.attack,self.decay,self.release].iter().any(|x|!x.is_finite()||!(0.001..=2.).contains(x)) || [self.sustain,self.cutoff,self.delay].iter().any(|x|!x.is_finite()||!(0.0..=1.).contains(x)) {return Err("Invalid synth parameters".into());} Ok(())
    }
    pub fn envelope(&self,t:f32,gate:f32)->f32{
        let held=|x:f32|if x<self.attack {x/self.attack}else{1.-(1.-self.sustain)*((x-self.attack)/self.decay).clamp(0.,1.)};
        if t<gate {held(t)}else{held(gate)*(1.-(t-gate)/self.release).clamp(0.,1.)}
    }
}
/// Individual post-mixer stems; nonlinear master saturation prevents exact additive reconstruction.
pub fn export_stems(dir:&Path,p:&Project,mode:Mode)->Result<Vec<PathBuf>,String>{
    let mut paths=Vec::new();let solo=p.tracks.iter().any(|t|t.solo&&!t.mute);
    for i in 0..TRACKS {let path=dir.join(format!("track-{:02}.wav",i+1));if path.exists(){return Err(format!("Refusing to overwrite {}",path.display()));}paths.push(path);}
    for (i,path) in paths.iter().enumerate(){let mut q=p.clone();for(j,t) in q.tracks.iter_mut().enumerate(){t.mute=t.mute||j!=i||(solo&&!t.solo);t.solo=false;}export_wav(path,&q,mode)?;}Ok(paths)
}
#[cfg(test)]
mod tests{
use super::*;
#[test]fn audio_trim_fade_and_arrangement(){let mut p=Project::default();let mut a=AudioClip::from_pcm("test".into(),vec![[10000,10000];RATE as usize],1).unwrap();a.trim_end=10000;a.fade=10;p.tracks[0].audio=Some(a);let x=render(&p,Mode::Song).unwrap();assert_eq!(p.song_bars(),2);assert!(x[..RATE as usize*4].iter().all(|&v|v==0.));assert!(x[RATE as usize*4+1000..].iter().any(|x|x.abs()>0.01));}
#[test]fn sampler_trigger(){let mut p=Project::default();let mut a=AudioClip::from_pcm("sample".into(),vec![[10000,10000];1000],0).unwrap();a.sampler=true;p.tracks[0].audio=Some(a);p.tracks[0].steps[0]=true;assert!(render(&p,Mode::Pattern).unwrap().iter().any(|v|v.abs()>0.01));}
#[test]fn envelope_and_resample(){let s=SynthSettings::default();assert_eq!(s.envelope(0.,0.2),0.);assert_eq!(s.envelope(0.3,0.2),0.);let pcm=resample(&[0.5;100],1,22050).unwrap();assert_eq!(pcm.len(),200);assert_eq!(pcm[0][0],pcm[0][1]);}
#[test]fn clip_bounds(){let mut a=AudioClip::from_pcm("x".into(),vec![[0,0];10],0).unwrap();a.trim_end=11;assert!(a.validate().is_err());}
}
