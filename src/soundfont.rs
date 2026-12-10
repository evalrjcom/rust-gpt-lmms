//! Embedded SF2 instrument. Parse on the GUI/load thread; synthesize with
//! a preconstructed RustySynth instance during playback.
use serde::{Serialize,Deserialize,Serializer,Deserializer};
use base64::{Engine as _,engine::general_purpose::STANDARD};
use std::{sync::Arc,io::Cursor,path::Path};
use rustysynth::{SoundFont,Synthesizer,SynthesizerSettings};
use super::{RATE,PITCHES,LOW_NOTE};
pub const MAX_SF_BYTES:usize=64*1024*1024;
fn encode<S:Serializer>(b:&Arc<Vec<u8>>,s:S)->Result<S::Ok,S::Error>{s.serialize_str(&STANDARD.encode(b.as_slice()))}
fn decode<'de,D:Deserializer<'de>>(d:D)->Result<Arc<Vec<u8>>,D::Error>{let s=String::deserialize(d)?;if s.len()>MAX_SF_BYTES*4/3+4{return Err(serde::de::Error::custom("SoundFont too large"));}let b=STANDARD.decode(s).map_err(serde::de::Error::custom)?;if b.len()>MAX_SF_BYTES{return Err(serde::de::Error::custom("SoundFont too large"));}Ok(Arc::new(b))}
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct Instrument{
    pub file_name:String,pub bank:i32,pub program:i32,pub preset_name:String,
    #[serde(serialize_with="encode",deserialize_with="decode")]pub bytes:Arc<Vec<u8>>,
    #[serde(skip)]pub parsed:Option<Arc<SoundFont>>,
}
impl Instrument{
    pub fn import(path:&Path)->Result<Self,String>{
        if std::fs::metadata(path).map_err(|e|e.to_string())?.len()>MAX_SF_BYTES as u64{return Err("SoundFont exceeds 64 MiB".into());}
        let mut inst=Self{file_name:path.file_name().unwrap_or_default().to_string_lossy().into_owned(),bank:0,program:0,preset_name:String::new(),bytes:Arc::new(std::fs::read(path).map_err(|e|e.to_string())?),parsed:None};
        inst.parse()?;let idx=inst.presets().iter().position(|x|x.0==0&&x.1==0).unwrap_or(0);inst.select(idx)?;Ok(inst)
    }
    fn parse(&mut self)->Result<(),String>{
        if self.bytes.len()<12||self.bytes.len()>MAX_SF_BYTES||&self.bytes[..4]!=b"RIFF"||&self.bytes[8..12]!=b"sfbk"{return Err("Not a bounded SF2 RIFF file".into());}
        let font=std::panic::catch_unwind(||SoundFont::new(&mut Cursor::new(self.bytes.as_slice()))).map_err(|_|"Malformed SoundFont".to_string())?.map_err(|e|e.to_string())?;
        self.parsed=Some(Arc::new(font));Ok(())
    }
    pub fn hydrate(&mut self)->Result<(),String>{self.parse()?;self.validate()}
    pub fn presets(&self)->Vec<(i32,i32,String)>{self.parsed.as_ref().map(|f|f.get_presets().iter().filter(|p|(0..=128).contains(&p.get_bank_number())&&(0..=127).contains(&p.get_patch_number())).map(|p|(p.get_bank_number(),p.get_patch_number(),p.get_name().to_string())).collect()).unwrap_or_default()}
    pub fn select(&mut self,i:usize)->Result<(),String>{let p=self.presets();let (b,n,name)=p.get(i).ok_or("Preset not available")?;self.bank=*b;self.program=*n;self.preset_name=name.clone();Ok(())}
    pub fn validate(&self)->Result<(),String>{
        if self.bytes.len()>MAX_SF_BYTES||!(0..=128).contains(&self.bank)||!(0..=127).contains(&self.program){return Err("Invalid SoundFont selection".into());}
        let f=self.parsed.as_ref().ok_or("SoundFont is not loaded")?;
        if !f.get_presets().iter().any(|p|p.get_bank_number()==self.bank&&p.get_patch_number()==self.program){return Err("SoundFont preset missing".into());}Ok(())
    }
    fn synth(&self)->Result<(Synthesizer,i32),String>{
        self.validate()?;let font=self.parsed.as_ref().ok_or("SoundFont not parsed")?;
        let mut settings=SynthesizerSettings::new(RATE as i32);settings.maximum_polyphony=64;
        let mut synth=Synthesizer::new(font,&settings).map_err(|e|e.to_string())?;
        let ch=if self.bank==128{9}else{0};if ch==0{synth.process_midi_message(ch,0xb0,0,self.bank);}synth.process_midi_message(ch,0xc0,self.program,0);synth.set_master_volume(0.6);Ok((synth,ch))
    }
    pub fn audition(&self,key:u8,velocity:u8)->Result<Vec<f32>,String>{let(mut s,ch)=self.synth()?;s.note_on(ch,key as i32,velocity as i32);let n=RATE as usize*2;let mut l=vec![0.;n];let mut r=vec![0.;n];let gate=RATE as usize*3/2;s.render(&mut l[..gate],&mut r[..gate]);s.note_off(ch,key as i32);s.render(&mut l[gate..],&mut r[gate..]);Ok(l.into_iter().zip(r).flat_map(|(a,b)|[a,b]).collect())}
}
pub struct Playback{ synth:Synthesizer,ch:i32,off:[Option<usize>;PITCHES],next_off:usize }
impl Playback{
    pub fn new(inst:&Instrument)->Result<Self,String>{let(synth,ch)=inst.synth()?;Ok(Self{synth,ch,off:[None;PITCHES],next_off:usize::MAX})}
    pub fn note(&mut self,row:usize,velocity:u8,end:usize){let k=(LOW_NOTE as usize+row)as i32;if self.off[row].is_some(){self.synth.note_off(self.ch,k);}self.synth.note_on(self.ch,k,velocity as i32);self.off[row]=Some(end);self.next_off=self.next_off.min(end);}
    pub fn frame(&mut self,frame:usize)->[f32;2]{
        if frame>=self.next_off{self.next_off=usize::MAX;for(i,t)in self.off.iter_mut().enumerate(){if t.is_some_and(|end|end<=frame){self.synth.note_off(self.ch,(LOW_NOTE as usize+i)as i32);*t=None;}else if let Some(end)=*t{self.next_off=self.next_off.min(end);}}}
        let mut l=[0.];let mut r=[0.];self.synth.render(&mut l,&mut r);[l[0],r[0]]
    }
}
#[cfg(test)]mod tests{use super::*;#[test]fn invalid_sf2_rejected(){let d=tempfile::tempdir().unwrap();let p=d.path().join("bad.sf2");std::fs::write(&p,b"not a soundfont").unwrap();assert!(Instrument::import(&p).is_err());}}
