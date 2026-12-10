use rust_gpt_lmms::{Project,Mode,Pattern,Voice,RATE,TRACKS,BARS,PATTERNS,PITCHES,ROOT_ROW,media::{AudioClip,export_stems},render,export_wav,midi};

#[test]
fn project_roundtrip_preserves_audio_arrangement_automation_and_render(){
    let tmp=tempfile::tempdir().unwrap();
    let mut p=Project::default();p.bpm=240;p.swing=0.2;
    let mut pat=Pattern::default();pat.notes[PITCHES-1][0]=true;pat.lengths[PITCHES-1][0]=4;pat.velocities[PITCHES-1][0]=90;
    let t=&mut p.tracks[TRACKS-1];t.name="High lead".into();t.voice=Voice::Sine;t.set_pattern(PATTERNS-1,pat);
    t.bars[1]=true;t.clip_patterns[1]=(PATTERNS-1)as u8;t.gain_auto[1]=Some(0.7);t.pan_auto[1]=Some(-0.25);
    let pcm:Vec<[i16;2]>=(0..4096).map(|i|{let v=((i as f32*0.1).sin()*10000.)as i16;[v,v]}).collect();
    let mut a=AudioClip::from_pcm("fixture".into(),pcm,0).unwrap();a.trim_start=128;a.trim_end=3500;a.fade=20;a.warp_to(4096).unwrap();
    p.tracks[0].set_clip(2,Some(a));p.tracks[0].fx.reverb_send=0.3;p.tracks[0].fx.bus=1;p.mixer.bus_gain[0]=0.75;
    let path=tmp.path().join("recovery.rgm");p.save(&path).unwrap();
    let q=Project::load(&path).unwrap();assert_eq!(q.tracks[TRACKS-1].name,"High lead");assert_eq!(q.tracks[0].clip(2).unwrap().frames(),4096);
    assert_eq!(serde_json::to_value(&p).unwrap(),serde_json::to_value(&q).unwrap());
    let x=render(&p,Mode::Song).unwrap();let y=render(&q,Mode::Song).unwrap();assert_eq!(x,y);assert!(x.iter().any(|v|v.abs()>0.01));
    let wav=tmp.path().join("master.wav");export_wav(&wav,&q,Mode::Song).unwrap();
    let r=hound::WavReader::open(wav).unwrap();assert_eq!(r.spec().channels,2);assert_eq!(r.spec().sample_rate,RATE);assert_eq!(r.duration()as usize,x.len()/2);
}
#[test]
fn stems_keep_full_duration_and_refuse_overwrite(){
    let tmp=tempfile::tempdir().unwrap();let mut p=Project::default();p.bpm=240;p.tracks[0].steps[0]=true;p.tracks[0].bars[0]=true;p.tracks[0].bars[1]=true;
    let paths=export_stems(tmp.path(),&p,Mode::Song).unwrap();assert_eq!(paths.len(),TRACKS);
    for(i,path)in paths.iter().enumerate(){let mut r=hound::WavReader::open(path).unwrap();assert_eq!(r.duration(),RATE*2);let audible=r.samples::<i16>().any(|v|v.unwrap().abs()>100);assert_eq!(audible,i==0);}
    assert!(export_stems(tmp.path(),&p,Mode::Song).is_err());
}
#[test]
fn midi_song_roundtrip_preserves_later_bars_and_high_pitches(){
    let tmp=tempfile::tempdir().unwrap();let path=tmp.path().join("song.mid");
    let mut p=Project::default();p.bpm=128;p.tracks[4].voice=Voice::Sine;
    let mut pat=Pattern::default();pat.notes[ROOT_ROW+36][3]=true;pat.lengths[ROOT_ROW+36][3]=3;pat.velocities[ROOT_ROW+36][3]=85;
    p.tracks[4].set_pattern(15,pat);p.tracks[4].bars[BARS-1]=true;p.tracks[4].clip_patterns[BARS-1]=15;
    midi::export(&path,&p,Mode::Song).unwrap();let(q,r)=midi::import_song(&path).unwrap();
    assert_eq!(r.notes,1);assert_eq!(q.song_bars(),BARS);assert!(q.tracks[0].bars[BARS-1]);let a=q.tracks[0].pattern(0);assert!(a.notes[ROOT_ROW+36][3]);assert_eq!(a.velocities[ROOT_ROW+36][3],85);
}
