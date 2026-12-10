//! MIDI SMF exchange with explicit quantization and bounded parsing.
use super::*;
use midly::{Smf,Timing,TrackEventKind,MidiMessage};
use std::io::{Read, Write};
const MAX_MIDI_BYTES: u64 = 8 * 1024 * 1024;
// Bound the actual read, not just a metadata snapshot (files can grow).
fn read_midi(path: &Path) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_MIDI_BYTES + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_MIDI_BYTES { return Err("MIDI file exceeds 8 MiB".into()); }
    Ok(bytes)
}
#[derive(Debug,Default)]
pub struct ImportReport { pub notes:usize,pub ignored:usize }
pub fn import_pattern(path:&Path)->Result<(Pattern,ImportReport),String>{
    let bytes=read_midi(path)?;let smf=Smf::parse(&bytes).map_err(|e|e.to_string())?;
    // Format 2 contains independent sequences, not simultaneous tracks.
    if matches!(smf.header.format,midly::Format::Sequential){return Err("Sequential MIDI format 2 is unsupported".into());}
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
    // Allocate melodic channels only to tracks with exported notes. Channel 10
    // is percussion; wrapping track 16 to channel 1 corrupts independent notes.
    let mut melodic_channels=(0u8..16).filter(|&ch|ch!=9);
    for(i,t)in p.tracks.iter().enumerate(){if t.mute||(solo&&!t.solo){continue;}
        let mut track_events:Vec<(u32,[u8;3])>=Vec::new();
        for b in 0..bars{let slot=match mode{Mode::Pattern=>p.preview as usize,Mode::Song=>{if !t.bars[b]{continue;}t.clip_patterns[b]as usize},Mode::Session=>{if p.session[i]==0{continue;}p.session[i]as usize-1}};
            let pat=t.pattern(slot);for s in 0..STEPS{for row in 0..PITCHES{if (row==ROOT_ROW&&pat.steps[s])||(!t.voice.drum()&&pat.notes[row][s]){
                let k=if t.voice.drum(){match t.voice{Voice::Kick=>36,Voice::Snare=>38,Voice::Hat=>42,_=>39}}else{LOW_NOTE+row as u8};
                let begin=((b*STEPS+s)*120)as u32;let len=pat.lengths[row][s].max(1).min((STEPS-s)as u8)as u32*120;let v=if pat.velocities[row][s]==0{100}else{pat.velocities[row][s]};
                track_events.push((begin,[0x90,k,v]));track_events.push((begin+len,[0x80,k,0]));
            }}}
        }
        if !track_events.is_empty(){
            let ch=if t.voice.drum(){9}else{melodic_channels.next().ok_or("MIDI export supports at most 15 active melodic tracks; mute one or export separately")?};
            for (tick,mut event) in track_events{event[0]|=ch;events.push((tick,event));}
        }
    }
    events.sort_by_key(|(t,b)|(*t,b[0]&0xf0!=0x80));let tempo=60_000_000u32/p.bpm as u32;
    let mut body=vec![0,0xff,0x51,3,(tempo>>16)as u8,(tempo>>8)as u8,tempo as u8];let mut last=0;
    for(t,e)in events{vlq(t-last,&mut body);body.extend(e);last=t;}
    vlq(((bars*STEPS*120)as u32).saturating_sub(last),&mut body);body.extend([0xff,0x2f,0]);
    // Write and sync a sibling temporary file first; an I/O error must not
    // truncate the user-selected existing MIDI file.
    let dir=path.parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or_else(||Path::new("."));
    let mut f=tempfile::NamedTempFile::new_in(dir).map_err(|e|e.to_string())?;
    f.write_all(&[77,84,104,100,0,0,0,6,0,0,0,1,1,224,77,84,114,107]).and_then(|_|f.write_all(&(body.len()as u32).to_be_bytes())).and_then(|_|f.write_all(&body)).map_err(|e|e.to_string())?;
    f.as_file().sync_all().map_err(|e|e.to_string())?;
    f.persist(path).map_err(|e|e.to_string())?;Ok(())
}
#[cfg(test)]
mod tests{
use super::*;
#[test]fn round_trip(){let mut p=Project::default();p.tracks[4].notes[2][3]=true;p.tracks[4].lengths[2][3]=4;p.tracks[4].velocities[2][3]=75;let dir=tempfile::tempdir().unwrap();let path=dir.path().join("test.mid");export(&path,&p,Mode::Pattern).unwrap();let(q,r)=import_pattern(&path).unwrap();assert_eq!(r.notes,1);assert!(q.notes[2][3]);assert_eq!(q.lengths[2][3],4);assert_eq!(q.velocities[2][3],75);}
#[test]fn malformed(){let dir=tempfile::tempdir().unwrap();let path=dir.path().join("bad.mid");std::fs::write(&path,b"bad").unwrap();assert!(import_pattern(&path).is_err());}
}

#[derive(Default,Debug)]
pub struct SongReport{pub notes:usize,pub ignored:usize,pub tracks:usize,pub dropped_bars:usize}
/// Map channel streams onto separate instrument tracks, split sustained notes
/// at bar boundaries and deduplicate repeated patterns.
pub fn import_song(path:&Path)->Result<(Project,SongReport),String>{
    let bytes=read_midi(path)?;let smf=Smf::parse(&bytes).map_err(|e|e.to_string())?;
    if matches!(smf.header.format,midly::Format::Sequential){return Err("Sequential MIDI format 2 is unsupported".into());}
    let ppq=match smf.header.timing{Timing::Metrical(x)=>x.as_int()as u64,_=>return Err("SMPTE timebase unsupported".into())};if ppq==0{return Err("Invalid MIDI timebase".into());}
    let mut notes=Vec::<(usize,u8,u64,u64,u8)>::new();let mut bpm=None;
    for track in &smf.tracks{let mut tick=0u64;let mut held=[[None::<(u64,u8)>;128];16];
        for e in track{tick=tick.saturating_add(e.delta.as_int()as u64);if let TrackEventKind::Meta(midly::MetaMessage::Tempo(t))=e.kind{if bpm.is_none()&&t.as_int()>0{bpm=Some((60_000_000/t.as_int()).clamp(40,240)as u16);}}
            if let TrackEventKind::Midi{channel,message}=e.kind{let ch=channel.as_int()as usize;let(k,v,on)=match message{MidiMessage::NoteOn{key,vel}=>(key.as_int(),vel.as_int(),vel.as_int()>0),MidiMessage::NoteOff{key,..}=>(key.as_int(),0,false),_=>continue};
                if on{if let Some((s,v))=held[ch][k as usize].replace((tick,v)){notes.push((ch,k,s,tick,v));}}
                else if let Some((s,v))=held[ch][k as usize].take(){notes.push((ch,k,s,tick,v));}
                if notes.len()>100_000{return Err("MIDI note limit exceeded".into());}
            }
        }
        for(ch,row)in held.into_iter().enumerate(){for(k,n)in row.into_iter().enumerate(){if let Some((s,v))=n{notes.push((ch,k as u8,s,s+ppq/4,v));}}}
        if notes.len()>100_000{return Err("MIDI note limit exceeded".into());}
    }
    let mut p=Project::default();if let Some(b)=bpm{p.bpm=b;}let mut report=SongReport::default();let drums=notes.iter().any(|n|n.0==9);
    let mut mapping=[None;16];let mut next=if drums{4}else{0};
    for &(ch,_,_,_,_) in &notes{if ch!=9&&mapping[ch].is_none()&&next<TRACKS{mapping[ch]=Some(next);p.tracks[next].name=format!("MIDI channel {}",ch+1);p.tracks[next].voice=Voice::Sine;next+=1;}}
    let mut bars:Vec<Vec<Pattern>>=(0..TRACKS).map(|_|vec![Pattern::default();BARS]).collect();
    let q=|tick:u64|((tick.saturating_mul(4)+ppq/2)/ppq).min((BARS*STEPS)as u64)as usize;
    for(ch,k,start,end,v)in notes{let s=q(start);let e=q(end).max(s+1).min(BARS*STEPS);if s>=BARS*STEPS{report.ignored+=1;continue;}
        if ch==9{let i=match k{35|36=>0,38|40=>1,42|44|46=>2,39=>3,_=>{report.ignored+=1;continue;}};bars[i][s/STEPS].steps[s%STEPS]=true;report.notes+=1;continue;}
        let Some(i)=mapping[ch]else{report.ignored+=1;continue;};if k<LOW_NOTE||k>=LOW_NOTE+PITCHES as u8{report.ignored+=1;continue;}let row=(k-LOW_NOTE)as usize;let mut at=s;
        while at<e{let b=at/STEPS;let step=at%STEPS;let len=(e-at).min(STEPS-step);let p=&mut bars[i][b];p.notes[row][step]=true;p.lengths[row][step]=len as u8;p.velocities[row][step]=v;at+=len;}
        report.notes+=1;
    }
    for (i,bar) in bars.into_iter().enumerate(){let (count,dropped)=super::compatibility::place_bars(&mut p.tracks[i],bar);if count>0{report.tracks+=1;p.session[i]=1;}report.dropped_bars+=dropped;}
    p.validate()?;Ok((p,report))
}

#[cfg(test)]
mod audit_tests {
    use super::*;
    #[test]
    fn melodic_tracks_do_not_share_channels_and_overflow_preserves_file() {
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("channels.mid");
        let mut p=Project::default();
        for t in &mut p.tracks{t.voice=Voice::Sine;t.notes[0][0]=true;}
        p.tracks[1].notes[0][0]=false;
        export(&path,&p,Mode::Pattern).unwrap();
        let bytes=std::fs::read(&path).unwrap();
        let smf=Smf::parse(&bytes).unwrap();
        let mut channels=std::collections::BTreeSet::new();
        for event in &smf.tracks[0]{
            if let TrackEventKind::Midi{channel,message:MidiMessage::NoteOn{..}}=event.kind{
                channels.insert(channel.as_int());
            }
        }
        assert_eq!(channels.len(),15);assert!(!channels.contains(&9));
        p.tracks[1].notes[0][0]=true;
        assert!(export(&path,&p,Mode::Pattern).is_err());
        assert_eq!(std::fs::read(&path).unwrap(),bytes);
    }
    #[test]
    fn format_two_rejected_by_both_importers() {
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("sequential.mid");
        let bytes=b"MThd\0\0\0\x06\0\x02\0\x01\x01\xe0MTrk\0\0\0\x04\0\xff\x2f\0";
        std::fs::write(&path,bytes).unwrap();
        assert!(import_pattern(&path).is_err());assert!(import_song(&path).is_err());
    }
    #[test]
    fn read_rejects_oversize_input() {
        let dir=tempfile::tempdir().unwrap();let path=dir.path().join("large.mid");
        std::fs::File::create(&path).unwrap().set_len(MAX_MIDI_BYTES+1).unwrap();
        assert!(read_midi(&path).is_err());
    }
}
