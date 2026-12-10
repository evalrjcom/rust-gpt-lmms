//! Desktop input devices. All input is user-initiated and bounded.
use cpal::traits::{DeviceTrait,HostTrait,StreamTrait};
use std::sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}};
use rust_gpt_lmms::{RATE,media::{AudioClip,resample}};
pub struct Capture{stream:cpal::Stream,buffer:Arc<Mutex<Vec<f32>>>,channels:usize,rate:u32,failed:Arc<AtomicBool>}
fn append<T:Copy>(data:&[T],buffer:&Arc<Mutex<Vec<f32>>>,limit:usize,convert:impl Fn(T)->f32){
    if let Ok(mut b)=buffer.try_lock(){let n=limit.saturating_sub(b.len()).min(data.len());b.extend(data[..n].iter().copied().map(convert));}
}
impl Capture{
    pub fn start()->Result<Self,String>{
        let device=cpal::default_host().default_input_device().ok_or("No default input device")?;
        let config=device.default_input_config().map_err(|e|e.to_string())?;let format=config.sample_format();let config:cpal::StreamConfig=config.into();let channels=config.channels as usize;let rate=config.sample_rate.0;
        if !(1..=2).contains(&channels)||!(8000..=192000).contains(&rate){return Err("Input must be mono/stereo, 8–192 kHz".into());}
        let limit=rate as usize*channels*30;let buffer=Arc::new(Mutex::new(Vec::with_capacity(limit)));let b=buffer.clone();
        let failed=Arc::new(AtomicBool::new(false));let error=failed.clone();let on_error=move |_|{error.store(true,Ordering::Relaxed);};
        let stream=match format{
            cpal::SampleFormat::F32=>device.build_input_stream(&config,move|d:&[f32],_|append(d,&b,limit,|x|x),on_error,None),
            cpal::SampleFormat::I16=>device.build_input_stream(&config,move|d:&[i16],_|append(d,&b,limit,|x|x as f32/32768.),on_error,None),
            cpal::SampleFormat::U16=>device.build_input_stream(&config,move|d:&[u16],_|append(d,&b,limit,|x|(x as f32-32768.)/32768.),on_error,None),
            _=>return Err("Unsupported input sample format".into()),
        }.map_err(|e|e.to_string())?;stream.play().map_err(|e|e.to_string())?;
        Ok(Self{stream,buffer,channels,rate,failed})
    }
    pub fn finish(self,bar:u8)->Result<AudioClip,String>{
        drop(self.stream);
        let b=self.buffer.lock().map_err(|_|"Recording lock failed".to_string())?;
        if self.failed.load(Ordering::Relaxed){return Err("Audio input device error".into());}
        let pcm=resample(&b,self.channels,self.rate)?;
        AudioClip::from_pcm(format!("Recording {} Hz",RATE),pcm,bar)
    }
}
