//! Offline loopback click-train measurement; no hardware access, no implied
//! driver latency calibration. Inputs must share their nominal start time.
use crate::{RATE,media::{AudioClip,MAX_AUDIO_FRAMES}};
use std::path::Path;
use serde::{Serialize,Deserialize};
#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]
pub struct Measurement{
    pub pulses:usize,pub offsets_frames:Vec<i32>,pub median_ms:f64,
    pub min_ms:f64,pub max_ms:f64,pub first_to_last_ms:f64,pub suggested_correction_ms:i32,
}
const MAX_SHIFT:i32=RATE as i32/2;
/// Locate the strongest sample in each isolated threshold-crossing group.
/// A refractory window coalesces ringing; repeated echoes outside the group
/// invalidate a measurement rather than guessing which click is correct.
fn peaks(pcm:&[[i16;2]])->Result<Vec<usize>,String>{
    if pcm.is_empty()||pcm.len()>MAX_AUDIO_FRAMES{return Err("Invalid calibration WAV duration".into());}
    let level=|x:&[i16;2]|x[0].unsigned_abs().max(x[1].unsigned_abs())as u32;
    let max=pcm.iter().map(level).max().unwrap_or(0);
    if max<256{return Err("Calibration signal too quiet".into());}
    if max>=32760{return Err("Calibration signal clipped; lower loopback level".into());}
    let threshold=(max/4).max(128);let group=RATE as usize/10;
    let mut out=Vec::new();let mut i=0usize;
    while i<pcm.len(){
        if level(&pcm[i])<threshold{i+=1;continue;}
        let end=(i+group).min(pcm.len());let mut best=i;let mut strongest=level(&pcm[i]);
        for j in i+1..end{let v=level(&pcm[j]);if v>strongest{best=j;strongest=v;}}
        if out.last().is_some_and(|&p|best-p<RATE as usize*3/5){return Err("Ambiguous or closely spaced clicks; use isolated pulses at least 0.6 s apart".into());}
        out.push(best);if out.len()>40{return Err("Too many pulses (maximum 40)".into());}i=end;
    }
    if out.len()<3{return Err("At least three isolated pulses required".into());}Ok(out)
}
pub fn measure(reference:&[[i16;2]],recorded:&[[i16;2]])->Result<Measurement,String>{
    let a=peaks(reference)?;let b=peaks(recorded)?;
    if a.len()!=b.len(){return Err(format!("Click count mismatch: {} reference, {} recorded",a.len(),b.len()));}
    let offsets:Vec<i32>=a.iter().zip(&b).map(|(&a,&b)|b as i32-a as i32).collect();
    if offsets.iter().any(|v|v.abs()>MAX_SHIFT){return Err("Offset outside ±500 ms; check aligned file starts".into());}
    let mut sorted=offsets.clone();sorted.sort_unstable();let n=sorted.len();
    let median=(sorted[(n-1)/2]as f64+sorted[n/2]as f64)/2.;
    let ms=|v:f64|v*1000./RATE as f64;
    Ok(Measurement{pulses:n,median_ms:ms(median),min_ms:ms(sorted[0]as f64),max_ms:ms(sorted[n-1]as f64),
        first_to_last_ms:ms((offsets[n-1]-offsets[0])as f64),suggested_correction_ms:ms(median).round()as i32,offsets_frames:offsets})
}
pub fn measure_wav(reference:&Path,recorded:&Path)->Result<Measurement,String>{
    let a=AudioClip::import(reference,0)?;let b=AudioClip::import(recorded,0)?;
    measure(&a.pcm,&b.pcm)
}
/// Fixed, low-amplitude alternating click waveform. Both files in the
/// acceptance procedure must retain the same project-relative start time.
pub fn reference_wav(path:&Path)->Result<(),String>{
    let spec=hound::WavSpec{channels:2,sample_rate:RATE,bits_per_sample:16,sample_format:hound::SampleFormat::Int};
    let dir=path.parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or_else(||Path::new("."));
    let mut tmp=tempfile::NamedTempFile::new_in(dir).map_err(|e|e.to_string())?;
    {let mut w=hound::WavWriter::new(tmp.as_file_mut(),spec).map_err(|e|e.to_string())?;
        for i in 0..RATE as usize*22{
            let sec=i/RATE as usize;let within=i%RATE as usize;
            let v=if (1..=20).contains(&sec)&&within<32{if within%2==0{4096i16}else{-4096i16}}else{0};
            w.write_sample(v).and_then(|_|w.write_sample(v)).map_err(|e|e.to_string())?;
        }w.finalize().map_err(|e|e.to_string())?;
    }tmp.as_file().sync_all().map_err(|e|e.to_string())?;
    tmp.persist_noclobber(path).map_err(|e|e.to_string())?;Ok(())
}
#[cfg(test)]mod tests{
    use super::*;
    fn train(offsets:&[i32])->Vec<[i16;2]>{
        let mut pcm=vec![[0;2];RATE as usize*(offsets.len()+2)];
        for(i,&d)in offsets.iter().enumerate(){let frame=((i+1)as i32*RATE as i32+d)as usize;pcm[frame]=[4096,-4096];}pcm
    }
    #[test]fn signed_offset_and_drift(){
        let a=train(&[0,0,0,0]);let b=train(&[440,441,442,443]);let m=measure(&a,&b).unwrap();
        assert_eq!(m.offsets_frames,[440,441,442,443]);assert_eq!(m.suggested_correction_ms,10);
        assert!((m.first_to_last_ms-3000./RATE as f64).abs()<1e-9);
        assert_eq!(measure(&a,&train(&[-441;4])).unwrap().suggested_correction_ms,-10);
    }
    #[test]fn rejects_ambiguous_or_bad_measurements(){
        let a=train(&[0;4]);assert!(measure(&a,&train(&[0;3])).is_err());
        assert!(measure(&a,&train(&[22051;4])).is_err());assert!(measure(&a,&vec![[0;2];100]).is_err());
        let mut b=train(&[0;4]);b[100]=[32767;2];assert!(measure(&a,&b).is_err());
        let mut b=train(&[0;4]);b[RATE as usize*3/2]=[4096;2];assert!(measure(&a,&b).is_err());
    }
    #[test]fn wav_roundtrip_and_no_overwrite(){
        let t=tempfile::tempdir().unwrap();let p=t.path().join("reference.wav");reference_wav(&p).unwrap();
        let m=measure_wav(&p,&p).unwrap();assert_eq!(m.pulses,20);assert_eq!(m.offsets_frames,vec![0;20]);assert!(reference_wav(&p).is_err());
    }
}
