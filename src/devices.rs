//! User-initiated bounded capture and optional headphone monitoring.
//! The output sample clock arms capture at a song bar; device latency is not
//! calibrated. Input and output devices can have different hardware clocks.
use cpal::traits::{DeviceTrait,HostTrait,StreamTrait};
use std::{collections::VecDeque,sync::{Arc,Mutex,atomic::{AtomicBool,AtomicUsize,Ordering}},time::Duration};
use rust_gpt_lmms::{RATE,BARS,media::{AudioClip,resample}};
use rodio::Source;

pub fn available_devices(input:bool)->Result<Vec<cpal::Device>,String>{
    let host=cpal::default_host();
    if input{Ok(host.input_devices().map_err(|e|e.to_string())?.take(64).collect())}
    else{Ok(host.output_devices().map_err(|e|e.to_string())?.take(64).collect())}
}
pub fn device_name(device:&cpal::Device)->String{device.name().unwrap_or_else(|_|"Unknown device".into())}
pub const WAIT:usize=usize::MAX;
pub const CANCEL:usize=usize::MAX-1;
// 0 = inactive, WAIT = armed, CANCEL = missed boundary, 1..=BARS = recording bar.
pub fn on_song_step(gate:&AtomicUsize,step:usize){
    if step%rust_gpt_lmms::STEPS==0 && step/rust_gpt_lmms::STEPS<BARS {
        let _=gate.compare_exchange(WAIT,step/rust_gpt_lmms::STEPS+1,Ordering::AcqRel,Ordering::Relaxed);
    }
}
fn active_bar(gate:&AtomicUsize)->Option<u8>{let n=gate.load(Ordering::Acquire);if (1..=BARS).contains(&n){Some((n-1)as u8)}else{None}}

struct MonitorBuffer{samples:VecDeque<f32>,capacity:usize,prefill:usize,primed:bool}
impl MonitorBuffer{
    fn new(rate:u32,channels:usize)->Self{
        let capacity=(rate as usize/10).max(1)*channels;
        Self{samples:VecDeque::with_capacity(capacity),capacity,prefill:(rate as usize/50).max(1)*channels,primed:false}
    }
    fn push(&mut self,data:&[f32],channels:usize){
        let data=if data.len()>self.capacity{&data[data.len()-self.capacity..]}else{data};
        let overflow=self.samples.len().saturating_add(data.len()).saturating_sub(self.capacity);
        let drop_n=((overflow+channels-1)/channels*channels).min(self.samples.len());
        self.samples.drain(..drop_n);self.samples.extend(data.iter().copied());
    }
    fn pop_frame(&mut self,channels:usize)->[f32;2]{
        if !self.primed{self.primed=self.samples.len()>=self.prefill;}
        if !self.primed||self.samples.len()<channels{self.primed=false;return [0.;2];}
        let l=self.samples.pop_front().unwrap_or(0.);
        let r=if channels==2{self.samples.pop_front().unwrap_or(0.)}else{l};[l,r]
    }
}
pub struct Monitor{
    queue:Arc<Mutex<MonitorBuffer>>,rate:u32,channels:usize,
    phase:bool,right:f32,
}
impl Iterator for Monitor{
    type Item=f32;
    fn next(&mut self)->Option<f32>{
        if self.phase{self.phase=false;return Some(self.right);}
        let [l,r]=self.queue.try_lock().map(|mut q|q.pop_frame(self.channels)).unwrap_or([0.;2]);
        self.right=r;self.phase=true;Some(l)
    }
}
impl Source for Monitor{
    fn current_frame_len(&self)->Option<usize>{None}
    fn channels(&self)->u16{2}
    fn sample_rate(&self)->u32{self.rate}
    fn total_duration(&self)->Option<Duration>{None}
}
struct InputState{
    pcm:Mutex<Vec<f32>>,monitor:Option<Arc<Mutex<MonitorBuffer>>>,
    gate:Arc<AtomicUsize>,frames:AtomicUsize,failed:AtomicBool,channels:usize,limit:usize,
}
impl InputState{
    fn append<T:Copy>(&self,data:&[T],convert:impl Fn(T)->f32){
        if active_bar(&self.gate).is_none(){return;}
        if let Ok(mut b)=self.pcm.try_lock(){
            let n=self.limit.saturating_sub(b.len()).min(data.len())/self.channels*self.channels;
            let begin=b.len();
            b.extend(data[..n].iter().copied().map(|v|{let x=convert(v);if x.is_finite(){x.clamp(-1.,1.)}else{0.}}));
            if let Some(q)=&self.monitor{if let Ok(mut q)=q.try_lock(){q.push(&b[begin..],self.channels);}}
            self.frames.store(b.len()/self.channels,Ordering::Release);
        }else{self.failed.store(true,Ordering::Release);}
    }
}
pub struct Capture{stream:cpal::Stream,state:Arc<InputState>,rate:u32}
impl Capture{
    pub fn start(gate:Arc<AtomicUsize>,monitor:bool,selected:Option<&cpal::Device>)->Result<Self,String>{
        // Keep the selected device handle for the session. If it disappears,
        // return an error rather than silently falling back to another mic.
        let fallback;
        let device=match selected{Some(d)=>d,None=>{fallback=cpal::default_host().default_input_device().ok_or("No default input device")?;&fallback}};
        let config=device.default_input_config().map_err(|e|e.to_string())?;let format=config.sample_format();let config:cpal::StreamConfig=config.into();let channels=config.channels as usize;let rate=config.sample_rate.0;
        if !(1..=2).contains(&channels)||!(8000..=192000).contains(&rate){return Err("Input must be mono/stereo, 8–192 kHz".into());}
        let limit=rate as usize*channels*30;
        let state=Arc::new(InputState{pcm:Mutex::new(Vec::with_capacity(limit)),monitor:monitor.then(||Arc::new(Mutex::new(MonitorBuffer::new(rate,channels)))),gate,frames:AtomicUsize::new(0),failed:AtomicBool::new(false),channels,limit});
        let b=state.clone();let error=state.clone();let on_error=move |_|{error.failed.store(true,Ordering::Release);};
        let stream=match format{
            cpal::SampleFormat::F32=>device.build_input_stream(&config,move|d:&[f32],_|b.append(d,|x|x),on_error,None),
            cpal::SampleFormat::I16=>device.build_input_stream(&config,move|d:&[i16],_|b.append(d,|x|x as f32/32768.),on_error,None),
            cpal::SampleFormat::U16=>device.build_input_stream(&config,move|d:&[u16],_|b.append(d,|x|(x as f32-32768.)/32768.),on_error,None),
            _=>return Err("Unsupported input sample format".into()),
        }.map_err(|e|e.to_string())?;stream.play().map_err(|e|e.to_string())?;
        Ok(Self{stream,state,rate})
    }
    pub fn monitor(&self)->Option<Monitor>{Some(Monitor{queue:self.state.monitor.as_ref()?.clone(),rate:self.rate,channels:self.state.channels,phase:false,right:0.})}
    pub fn seconds(&self)->f32{self.state.frames.load(Ordering::Acquire)as f32/self.rate as f32}
    pub fn full(&self)->bool{self.state.frames.load(Ordering::Acquire)>=self.rate as usize*30}
    pub fn failed(&self)->bool{self.state.failed.load(Ordering::Acquire)}
    pub fn finish(self,offset_ms:i32)->Result<AudioClip,String>{
        drop(self.stream);
        let bar=active_bar(&self.state.gate).ok_or("No recording started; arm cancelled")?;
        let b=self.state.pcm.lock().map_err(|_|"Recording lock failed".to_string())?;
        if self.state.failed.load(Ordering::Acquire){return Err("Audio input error; incomplete take discarded".into());}
        if b.is_empty(){return Err("No audio frames captured".into());}
        let pcm=compensate(resample(&b,self.state.channels,self.rate)?,offset_ms)?;
        AudioClip::from_pcm(format!("Recording {} Hz",RATE),pcm,bar)
    }
}
// Positive offsets remove measured late-arriving frames; negative offsets
// insert silence for early captures. This is a manual correction, not a
// measured device latency or sample clock drift compensation.
fn compensate(mut pcm:Vec<[i16;2]>,ms:i32)->Result<Vec<[i16;2]>,String>{
    if !(-500..=500).contains(&ms){return Err("Recording correction outside ±500 ms".into());}
    let n=((ms.unsigned_abs()as u64*RATE as u64+500)/1000)as usize;
    if ms>0{if n>=pcm.len(){return Err("Recording shorter than correction".into());}pcm.drain(..n);}
    else if ms<0{if pcm.len()+n>rust_gpt_lmms::media::MAX_AUDIO_FRAMES{return Err("Corrected recording exceeds duration limit".into());}
        let mut out=vec![[0;2];n];out.append(&mut pcm);pcm=out;
    }Ok(pcm)
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn manual_recording_offset(){let a=vec![[123,-123];1000];assert_eq!(compensate(a.clone(),10).unwrap().len(),559);let b=compensate(a.clone(),-10).unwrap();assert_eq!(b.len(),1441);assert_eq!(b[440],[0;2]);assert_eq!(b[441],[123,-123]);assert!(compensate(a.clone(),501).is_err());assert!(compensate(a,500).is_err());}
    #[test]fn arm_only_on_bar_boundary(){let g=AtomicUsize::new(WAIT);on_song_step(&g,15);assert_eq!(g.load(Ordering::Relaxed),WAIT);on_song_step(&g,16);assert_eq!(active_bar(&g),Some(1));on_song_step(&g,32);assert_eq!(active_bar(&g),Some(1));}
    #[test]fn capture_gate_and_bound(){let gate=Arc::new(AtomicUsize::new(WAIT));let s=InputState{pcm:Mutex::new(Vec::with_capacity(4)),monitor:None,gate:gate.clone(),frames:AtomicUsize::new(0),failed:AtomicBool::new(false),channels:2,limit:4};s.append(&[0.5f32;4],|x|x);assert_eq!(s.frames.load(Ordering::Relaxed),0);gate.store(2,Ordering::Release);s.append(&[f32::NAN,2.,-2.,0.4,0.5,0.6],|x|x);assert_eq!(*s.pcm.lock().unwrap(),vec![0.,1.,-1.,0.4]);assert_eq!(s.frames.load(Ordering::Relaxed),2);}
    #[test]fn monitor_queue_stereo_and_underrun(){let mut q=MonitorBuffer{samples:VecDeque::with_capacity(4),capacity:4,prefill:2,primed:false};assert_eq!(q.pop_frame(2),[0.;2]);q.push(&[1.,2.,3.,4.,5.,6.],2);assert_eq!(q.pop_frame(2),[3.,4.]);assert_eq!(q.pop_frame(2),[5.,6.]);assert_eq!(q.pop_frame(2),[0.;2]);}
}
