//! Bounded embedded PCM media, non-destructive edits and stems.
use super::*;
use std::{sync::Arc,path::PathBuf};
pub const MAX_AUDIO_FRAMES: usize = RATE as usize * 30;
pub const AUDIO_SLOTS:usize=4;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AudioClip {
    pub name: String,
    pub pcm: Arc<Vec<[i16;2]>>,
    pub start_bar: u8,
    pub trim_start: usize,
    pub trim_end: usize,
    pub fade: u16,
    pub sampler: bool,
    #[serde(default)] pub warped:Option<Arc<Vec<[i16;2]>>>,
}
impl AudioClip {
    pub fn validate(&self) -> Result<(),String> {
        if self.pcm.len() > MAX_AUDIO_FRAMES || self.trim_start >= self.trim_end || self.trim_end > self.pcm.len() || self.start_bar as usize >= BARS || self.fade > 2000 || self.warped.as_ref().is_some_and(|w|w.is_empty()||w.len()>MAX_AUDIO_FRAMES) {
            return Err("Invalid audio clip bounds".into());
        } Ok(())
    }
    pub fn source_frames(&self)->usize{self.trim_end.saturating_sub(self.trim_start)}
    pub fn frames(&self) -> usize {self.warped.as_ref().map_or(self.source_frames(),|v|v.len())}
    pub fn stored_frames(&self)->usize{self.pcm.len()+self.warped.as_ref().map_or(0,|v|v.len())}
    pub fn warp_to(&mut self,target:usize)->Result<(),String>{
        // Public clip fields may be invalid during edits; reject before slicing.
        self.validate()?;let v=stretch(&self.pcm[self.trim_start..self.trim_end],target)?;self.warped=Some(Arc::new(v));Ok(())}
    pub fn sample(&self, i: usize) -> Option<[f32;2]> {
        if i >= self.frames() {return None;}
        // Bounds-check even for an unvalidated clip without adding a full validation pass to each sample.
        let a = if let Some(v)=&self.warped{*v.get(i)?}else{*self.pcm.get(self.trim_start.checked_add(i)?)?};
        let f = (self.fade as usize * RATE as usize / 1000).min(self.frames()/2);
        let env = if f == 0 {1.0} else {(i.min(self.frames()-1-i) as f32/f as f32).min(1.0)};
        Some([a[0] as f32/32768.0*env,a[1] as f32/32768.0*env])
    }
    pub fn sample_at(&self,pos:f64)->Option<[f32;2]>{
        // Floating-point casts saturate: negative/NaN positions must not alias frame zero.
        if !pos.is_finite()||pos<0.||pos>=self.frames() as f64{return None;}
        let i=pos as usize;let a=self.sample(i)?;let b=self.sample(i+1).unwrap_or(a);let f=pos.fract()as f32;Some([a[0]+(b[0]-a[0])*f,a[1]+(b[1]-a[1])*f])}
    pub fn from_pcm(name: String, pcm: Vec<[i16;2]>, start_bar:u8) -> Result<Self,String> {
        let n=pcm.len(); let a=Self{name,pcm:Arc::new(pcm),start_bar,trim_start:0,trim_end:n,fade:5,sampler:false,warped:None}; a.validate()?;Ok(a)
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
/// Write the embedded PCM source, without track gain, fades, trim, warp or
/// native effects. Source is already in the project's 44.1 kHz stereo format.
/// Do not overwrite existing files: a calibration take may be irreplaceable.
pub fn export_clip_source(path:&Path,clip:&AudioClip)->Result<(),String>{
    clip.validate()?;
    let dir=path.parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or_else(||Path::new("."));
    let mut tmp=tempfile::NamedTempFile::new_in(dir).map_err(|e|e.to_string())?;
    {let mut wav=hound::WavWriter::new(tmp.as_file_mut(),hound::WavSpec{channels:2,sample_rate:RATE,bits_per_sample:16,sample_format:hound::SampleFormat::Int}).map_err(|e|e.to_string())?;
        for frame in clip.pcm.iter(){for &v in frame{wav.write_sample(v).map_err(|e|e.to_string())?;}}
        wav.finalize().map_err(|e|e.to_string())?;
    }
    tmp.as_file().sync_all().map_err(|e|e.to_string())?;
    tmp.persist_noclobber(path).map_err(|e|e.to_string())?;Ok(())
}
pub fn resample(raw:&[f32], channels:usize, rate:u32)->Result<Vec<[i16;2]>,String>{
    // Reject unsupported channel layouts, incomplete frames and invalid rates.
    if !(1..=2).contains(&channels) || !(8000..=192000).contains(&rate) || raw.len()<channels || raw.len()%channels!=0 {return Err("Empty or invalid PCM".into());}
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
    for (i,path) in paths.iter().enumerate(){let mut q=p.clone();for(j,t) in q.tracks.iter_mut().enumerate(){t.mute=t.mute||j!=i||(solo&&!t.solo);t.solo=false;}super::export_wav_new(path,&q,mode)?;}Ok(paths)
}
#[cfg(test)]
mod tests{
use super::*;
#[test]fn audio_trim_fade_and_arrangement(){let mut p=Project::default();let mut a=AudioClip::from_pcm("test".into(),vec![[10000,10000];RATE as usize],1).unwrap();a.trim_end=10000;a.fade=10;p.tracks[0].audio=Some(a);let x=render(&p,Mode::Song).unwrap();assert_eq!(p.song_bars(),2);assert!(x[..RATE as usize*4].iter().all(|&v|v==0.));assert!(x[RATE as usize*4+1000..].iter().any(|x|x.abs()>0.01));}
#[test]fn sampler_trigger(){let mut p=Project::default();let mut a=AudioClip::from_pcm("sample".into(),vec![[10000,10000];1000],0).unwrap();a.sampler=true;p.tracks[0].audio=Some(a);p.tracks[0].steps[0]=true;assert!(render(&p,Mode::Pattern).unwrap().iter().any(|v|v.abs()>0.01));}
#[test]fn envelope_and_resample(){let s=SynthSettings::default();assert_eq!(s.envelope(0.,0.2),0.);assert_eq!(s.envelope(0.3,0.2),0.);let pcm=resample(&[0.5;100],1,22050).unwrap();assert_eq!(pcm.len(),200);assert_eq!(pcm[0][0],pcm[0][1]);}
#[test]fn clip_bounds(){let mut a=AudioClip::from_pcm("x".into(),vec![[0,0];10],0).unwrap();a.trim_end=11;assert!(a.validate().is_err());}
}

/// Waveform-similarity overlap-add (WSOLA) time stretching. It copies local
/// waveform cycles at their original sample rate and aligns overlapping windows
/// by normalized correlation. This is offline and best for modest stretch ratios.
pub fn stretch(src:&[[i16;2]],target:usize)->Result<Vec<[i16;2]>,String>{
    const W:usize=1024;const O:usize=256;const H:usize=W-O;
    if src.len()<W || target<W || target>MAX_AUDIO_FRAMES || target*4<src.len() || target>src.len()*4{return Err("Warp requires at least 1024 frames and a 0.25–4x duration ratio, max 30 seconds".into());}
    if target==src.len(){return Ok(src.to_vec());}
    let mut out=vec![[0i16;2];target];out[..W].copy_from_slice(&src[..W]);
    // A single output window has no hop to place; avoid division by zero.
    if target==W{return Ok(out);}
    let ratio=(src.len()-W)as f64/(target-W)as f64;
    let mut pos=H;
    while pos<target {
        let expected=(pos as f64*ratio).round()as usize;let max=src.len()-W;
        let expected=expected.min(max);let lo=expected.saturating_sub(128);let hi=(expected+128).min(max);
        let overlap=O.min(target-pos);let mut best=expected;let mut score=f64::NEG_INFINITY;
        for candidate in (lo..=hi).step_by(4){let(mut cross,mut a2,mut b2)=(0.,0.,0.);
            for k in (0..overlap).step_by(4){let a=(out[pos+k][0]as f64+out[pos+k][1]as f64)*0.5;let b=(src[candidate+k][0]as f64+src[candidate+k][1]as f64)*0.5;cross+=a*b;a2+=a*a;b2+=b*b;}
            let s=cross/(a2*b2+1.).sqrt()-((candidate as f64-expected as f64).abs()/128.)*0.001;
            if s>score{score=s;best=candidate;}
        }
        let n=W.min(target-pos);
        for k in 0..n{for ch in 0..2{let b=src[best+k][ch];out[pos+k][ch]=if k<overlap{let f=(k+1)as f32/(overlap+1)as f32;((out[pos+k][ch]as f32*(1.-f)+b as f32*f).round())as i16}else{b};}}
        pos+=H;
    }
    Ok(out)
}
#[cfg(test)]mod warp_tests{
use super::*;
#[test]fn stretch_preserves_pitch_approximately(){
    let x:Vec<[i16;2]>=(0..44100).map(|i|{let v=((i as f32*TAU*440./RATE as f32).sin()*12000.)as i16;[v,v]}).collect();
    let y=stretch(&x,66150).unwrap();assert_eq!(y.len(),66150);let crossings=y.windows(2).filter(|v|v[0][0]<=0&&v[1][0]>0).count();assert!((630..690).contains(&crossings),"crossings {crossings}");
}
#[test]fn warp_reset_retains_source(){let mut a=AudioClip::from_pcm("x".into(),vec![[100,100];4096],0).unwrap();a.warp_to(8192).unwrap();assert_eq!(a.frames(),8192);a.warped=None;assert_eq!(a.frames(),4096);}
}

#[cfg(test)]mod source_export_tests{
    use super::*;
    #[test]fn raw_source_is_unprocessed_and_no_clobber(){
        let t=tempfile::tempdir().unwrap();let p=t.path().join("take.wav");
        let pcm=vec![[123,-456],[789,-123],[32767,-32768],[12,34]];
        let mut clip=AudioClip::from_pcm("take".into(),pcm.clone(),0).unwrap();
        clip.trim_start=1;clip.trim_end=3;clip.fade=200;clip.warped=Some(Arc::new(vec![[0,0];6]));
        export_clip_source(&p,&clip).unwrap();let r=hound::WavReader::open(&p).unwrap();assert_eq!(r.spec().sample_rate,RATE);
        assert_eq!(r.into_samples::<i16>().collect::<Result<Vec<_>,_>>().unwrap(),pcm.into_iter().flatten().collect::<Vec<_>>());
        let before=std::fs::read(&p).unwrap();assert!(export_clip_source(&p,&clip).is_err());assert_eq!(std::fs::read(&p).unwrap(),before);
    }
}

#[cfg(test)]
mod audit_tests {
    use super::*;
    #[test]
    fn invalid_clip_edit_does_not_panic_or_change_warp() {
        let mut a=AudioClip::from_pcm("test".into(),vec![[1;2];4096],0).unwrap();
        a.trim_end=5000;
        assert!(a.warp_to(2048).is_err());assert!(a.warped.is_none());
        assert!(a.sample(4500).is_none());
        a.trim_start=usize::MAX-4;a.trim_end=usize::MAX;
        assert!(a.sample(2).is_none());
    }
    #[test]
    fn invalid_sample_positions_and_partial_pcm_rejected() {
        let a=AudioClip::from_pcm("test".into(),vec![[1;2];1024],0).unwrap();
        for pos in [f64::NAN,f64::INFINITY,f64::NEG_INFINITY,-0.1,1024.]{assert!(a.sample_at(pos).is_none());}
        assert!(a.sample_at(0.5).is_some());
        assert!(resample(&[0.;3],2,RATE).is_err());
        assert!(resample(&[0.;6],3,RATE).is_err());
        assert!(resample(&[0.;2],2,0).is_err());
    }
    #[test]
    fn one_window_stretch_has_defined_output() {
        let a=vec![[100,-100];2048];
        assert_eq!(stretch(&a,1024).unwrap(),a[..1024]);
    }
}
