//! MIDI SMF exchange with explicit quantization and bounded parsing.
use super::*;
use midly::{Smf,Timing,TrackEventKind,MidiMessage};
use std::io::Write;
#[derive(Debug,Default)]
pub struct ImportReport { pub notes:usize,pub ignored:usize }
pub fn import_pattern(path:&Path)->Result<(Pattern,ImportReport),String>{
    if std::fs::metadata(path).map_err(|e|e.to_string())?.len()>8*1024*1024{return Err("MIDI file exceeds 8 MiB".into());}
    let bytes=std::fs::read(path).map_err(|e|e.to_string())?;let smf=Smf::parse(&bytes).map_err(|e|e.to_string())?;
    let ppq=match smf.header.timing{Timing::Metrical(x)=>x.as_int() as u64,_=>return Err("SMPTE MIDI timing unsupported".into())};
    if ppq==0{return Err("Invalid MIDI timebase".into());}
    let step_at=|tick:u64|((tick.saturating_mul(4)+ppq/2)/ppq) as usize;
    let mut p=Pattern::default();let mut report=ImportReport::default();
    let mut insert=|key:u8,begin:u64,end:u64,v:u8|{
        let s=step_at(begin);if s>=STEPS||key<LOW_NOTE||key>=LOW_NOTE+PITCHES as u8{report.ignored+=1;return;}
        let row=(key-LOW_NOTE)as usize;p.notes[row][s]=true;p.velocities[row][s]=v;p.lengths[row][s]=step_at(end).saturating_sub(s).clamp(1,STEPS-s)as u8;report.notes+=1;
    };
    for track in &smf.tracks {let mut tick=0u64;let mut pending=[[None::<(u64,u8)>;128];16];
        for event in track {tick=tick.saturating_add(event.delta.as_int() as u64);
            if let TrackEventKind::Midi{channel,message}=event.kind{
                let ch=channel.as_int()as usize;
                let (key,vel,on)=match message {MidiMessage::NoteOn{key,vel}=>(key.as_int(),vel.as_int(),vel.as_int()>0),MidiMessage::NoteOff{key,..}=>(key.as_int(),0,false),_=>continue};
                if ch==9{continue;}
                if on{if let Some((begin,v))=pending[ch][key as usize].replace((tick,vel)){insert(key,begin,tick,v);}}
                else if let Some((begin,v))=pending[ch][key as usize].take(){insert(key,begin,tick,v);}
            }
        }
        for ch in pending {for (key,event) in ch.into_iter().enumerate(){if let Some((begin,v))=event{insert(key as u8,begin,begin+ppq/4,v);}}}
    }
    Ok((p,report))
}
fn vlq(mut n:u32,out:&mut Vec<u8>){let mut a=[0u8;5];let mut i=4;a[i]=(n&127)as u8;while {n>>=7;n!=0}{i-=1;a[i]=((n&127)as u8)|128;}out.extend_from_slice(&a[i..]);}
pub fn export(path:&Path,p:&Project,mode:Mode)->Result<(),String>{
    p.validate()?;let bars=if matches!(mode,Mode::Song){p.song_bars()}else{1};let mut events:Vec<(u32,[u8;3])>=Vec::new();
    let solo=p.tracks.iter().any(|t|t.solo&&!t.mute);
    for(i,t)in p.tracks.iter().enumerate(){if t.mute||(solo&&!t.solo){continue;}let ch=if t.voice.drum(){9}else{i as u8};
        for b in 0..bars{let slot=match mode{Mode::Pattern=>p.preview as usize,Mode::Song=>{if !t.bars[b]{continue;}t.clip_patterns[b]as usize},Mode::Session=>{if p.session[i]==0{continue;}p.session[i]as usize-1}};
            let pat=t.pattern(slot);for s in 0..STEPS{for row in 0..PITCHES{if (row==0&&pat.steps[s])||(!t.voice.drum()&&pat.notes[row][s]){
                let k=if t.voice.drum(){match t.voice{Voice::Kick=>36,Voice::Snare=>38,Voice::Hat=>42,_=>39}}else{LOW_NOTE+row as u8};
                let begin=((b*STEPS+s)*120)as u32;let len=pat.lengths[row][s].max(1).min((STEPS-s)as u8)as u32*120;let v=if pat.velocities[row][s]==0{100}else{pat.velocities[row][s]};
                events.push((begin,[0x90|ch,k,v]));events.push((begin+len,[0x80|ch,k,0]));
            }}}
        }
    }
    events.sort_by_key(|(t,b)|(*t,b[0]&0xf0!=0x80));let tempo=60_000_000u32/p.bpm as u32;
    let mut body=vec![0,0xff,0x51,3,(tempo>>16)as u8,(tempo>>8)as u8,tempo as u8];let mut last=0;
    for(t,e)in events{vlq(t-last,&mut body);body.extend(e);last=t;}
    vlq(((bars*STEPS*120)as u32).saturating_sub(last),&mut body);body.extend([0xff,0x2f,0]);
    let mut f=std::fs::File::create(path).map_err(|e|e.to_string())?;
    f.write_all(&[77,84,104,100,0,0,0,6,0,0,0,1,1,224,77,84,114,107]).and_then(|_|f.write_all(&(body.len()as u32).to_be_bytes())).and_then(|_|f.write_all(&body)).map_err(|e|e.to_string())
}
#[cfg(test)]
mod tests{
use super::*;
#[test]fn round_trip(){let mut p=Project::default();p.tracks[4].notes[2][3]=true;p.tracks[4].lengths[2][3]=4;p.tracks[4].velocities[2][3]=75;let dir=tempfile::tempdir().unwrap();let path=dir.path().join("test.mid");export(&path,&p,Mode::Pattern).unwrap();let(q,r)=import_pattern(&path).unwrap();assert_eq!(r.notes,1);assert!(q.notes[2][3]);assert_eq!(q.lengths[2][3],4);assert_eq!(q.velocities[2][3],75);}
#[test]fn malformed(){let dir=tempfile::tempdir().unwrap();let path=dir.path().join("bad.mid");std::fs::write(&path,b"bad").unwrap();assert!(import_pattern(&path).is_err());}
}
