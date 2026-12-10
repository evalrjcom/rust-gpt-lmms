//! Bounded, partial LMMS project interchange. Never loads external assets or plugins.
use super::*;
use std::io::Read;
pub fn place_bars(track:&mut Track,bars:Vec<Pattern>)->(usize,usize){
    let mut bank=Vec::<Pattern>::new();let mut dropped=0;let mut placed=0;
    for (b,p) in bars.into_iter().take(BARS).enumerate(){if p.is_empty(){continue;}
        let slot=if let Some(i)=bank.iter().position(|x|x==&p){i}else if bank.len()<PATTERNS{bank.push(p);bank.len()-1}else{dropped+=1;continue;};
        track.bars[b]=true;track.clip_patterns[b]=slot as u8;placed+=1;
    }
    for(i,p)in bank.into_iter().enumerate(){track.set_pattern(i,p);} (placed,dropped)
}
#[derive(Default,Debug)]pub struct Report{pub tracks:usize,pub notes:usize,pub skipped:usize,pub dropped_bars:usize}
const MAX_XML:usize=32*1024*1024;
fn decode(path:&Path)->Result<String,String>{
    if std::fs::metadata(path).map_err(|e|e.to_string())?.len()>MAX_XML as u64{return Err("LMMS project exceeds 32 MiB".into());}
    let raw=std::fs::read(path).map_err(|e|e.to_string())?;
    let data=if path.extension().is_some_and(|x|x.eq_ignore_ascii_case("mmpz")){
        if raw.len()<6{return Err("Invalid compressed project".into());}
        let expected=u32::from_be_bytes(raw[..4].try_into().unwrap())as usize;if expected>MAX_XML{return Err("Decompressed project exceeds 32 MiB".into());}
        let mut d=flate2::read::ZlibDecoder::new(&raw[4..]);let mut out=Vec::with_capacity(expected);d.by_ref().take(MAX_XML as u64+1).read_to_end(&mut out).map_err(|e|e.to_string())?;
        if out.len()!=expected{return Err("Invalid compressed project length".into());}out
    }else{raw};
    String::from_utf8(data).map_err(|e|e.to_string())
}
fn int(n:roxmltree::Node,key:&str,default:i64)->i64{n.attribute(key).and_then(|v|v.parse().ok()).unwrap_or(default)}
fn float(n:roxmltree::Node,key:&str,default:f32)->f32{let v=n.attribute(key).and_then(|v|v.parse().ok()).unwrap_or(default);if v.is_finite(){v}else{default}}
pub fn import_lmms(path:&Path)->Result<(Project,Report),String>{import_xml(&decode(path)?)}
pub fn import_xml(xml:&str)->Result<(Project,Report),String>{
    let xml=xml.replace("<!DOCTYPE lmms-project>","");
    if xml.contains("<!DOCTYPE")||xml.contains("<!ENTITY"){return Err("External XML declarations are not accepted".into());}
    let doc=roxmltree::Document::parse(&xml).map_err(|e|e.to_string())?;let root=doc.root_element();
    if !root.has_tag_name("lmms-project"){return Err("Not an LMMS project".into());}
    let mut p=Project::default();let mut report=Report::default();
    if let Some(h)=root.children().find(|n|n.has_tag_name("head")){p.bpm=int(h,"bpm",120).clamp(40,240)as u16;p.master=(float(h,"mastervol",100.)/100.).clamp(0.,1.);}
    let container=root.children().find(|n|n.has_tag_name("song")).and_then(|n|n.children().find(|n|n.has_tag_name("trackcontainer"))).ok_or("Missing LMMS song track container")?;
    let mut i=0;for track in container.children().filter(|n|n.has_tag_name("track")){
        if i>=TRACKS||int(track,"type",0)!=0{report.skipped+=1;continue;}
        let Some(inst)=track.children().find(|n|n.has_tag_name("instrumenttrack"))else{report.skipped+=1;continue;};
        let t=&mut p.tracks[i];t.name=track.attribute("name").unwrap_or("LMMS instrument").chars().take(80).collect();
        t.voice=match inst.children().find(|n|n.has_tag_name("instrument")).and_then(|n|n.attribute("name")).unwrap_or(""){"tripleoscillator"=>Voice::Triple,"kicker"=>Voice::Kick,"lb302"=>Voice::Saw,_=>{report.skipped+=1;Voice::Sine}};
        t.gain=(float(inst,"vol",100.)/100.).clamp(0.,1.);t.pan=(float(inst,"pan",0.)/100.).clamp(-1.,1.);t.mute=int(track,"muted",0)!=0;t.solo=int(track,"solo",0)!=0;
        let mut bars=vec![Pattern::default();BARS];
        for pat in track.children().filter(|n|n.has_tag_name("pattern")){
            if int(pat,"muted",0)!=0{continue;}let base=int(pat,"pos",0).max(0);
            for note in pat.children().filter(|n|n.has_tag_name("note")){
                let key=int(note,"key",-128).saturating_add(12);let len=int(note,"len",12);let s=((base.saturating_add(int(note,"pos",0).max(0)).saturating_add(6))/12)as usize;
                if s>=BARS*STEPS||key<LOW_NOTE as i64||key>=(LOW_NOTE as usize+PITCHES)as i64{report.skipped+=1;continue;}
                if t.voice.drum(){bars[s/STEPS].steps[s%STEPS]=true;report.notes+=1;continue;}
                if len<=0{report.skipped+=1;continue;}
                let end=s.saturating_add((len.saturating_add(6)/12).max(1)as usize).min(BARS*STEPS);let row=key as usize-LOW_NOTE as usize;let mut at=s;
                while at<end{let b=at/STEPS;let step=at%STEPS;let n=(end-at).min(STEPS-step);bars[b].notes[row][step]=true;bars[b].lengths[row][step]=n as u8;bars[b].velocities[row][step]=(float(note,"vol",100.)*1.27).round().clamp(1.,127.)as u8;at+=n;}
                report.notes+=1;
            }
        }
        let(count,dropped)=place_bars(t,bars);if count>0{p.session[i]=1;}report.dropped_bars+=dropped;report.tracks+=1;i+=1;
    }
    if report.tracks==0{return Err("No supported instrument tracks".into());}
    p.validate()?;Ok((p,report))
}
#[cfg(test)]mod tests{use super::*;
const XML:&str=r#"<?xml version="1.0"?><!DOCTYPE lmms-project><lmms-project><head bpm="128"/><song><trackcontainer><track type="0" name="Lead"><instrumenttrack vol="80"><instrument name="tripleoscillator"/></instrumenttrack><pattern pos="192"><note key="48" pos="0" len="48" vol="100"/></pattern></track></trackcontainer></song></lmms-project>"#;
#[test]fn imports_notes(){let(p,r)=import_xml(XML).unwrap();assert_eq!(r.notes,1);assert_eq!(p.bpm,128);assert_eq!(p.tracks[0].name,"Lead");assert!(p.tracks[0].bars[1]);assert!(p.tracks[0].pattern(0).notes[(60-LOW_NOTE)as usize][0]);}
#[test]fn compressed_roundtrip(){use std::io::Write;let mut enc=flate2::write::ZlibEncoder::new(Vec::new(),flate2::Compression::default());enc.write_all(XML.as_bytes()).unwrap();let mut data=(XML.len()as u32).to_be_bytes().to_vec();data.extend(enc.finish().unwrap());let d=tempfile::tempdir().unwrap();let path=d.path().join("test.mmpz");std::fs::write(&path,data).unwrap();assert_eq!(import_lmms(&path).unwrap().1.notes,1);}
#[test]fn rejects_external_xml(){assert!(import_xml("<!DOCTYPE x SYSTEM 'file:///etc/passwd'><x/>").is_err());}
}

#[cfg(test)]
#[test] fn extreme_note_numbers_do_not_panic(){let xml=r#"<lmms-project><song><trackcontainer><track type="0"><instrumenttrack/><pattern pos="9223372036854775807"><note key="9223372036854775807" pos="9223372036854775807" len="9223372036854775807"/></pattern><pattern pos="0"><note key="48" len="9223372036854775807"/></pattern></track></trackcontainer></song></lmms-project>"#;let(_,r)=import_xml(xml).unwrap();assert_eq!(r.notes,1);assert!(r.skipped>=1);}
