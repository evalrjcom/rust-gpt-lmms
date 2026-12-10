#![cfg(feature="desktop")]
use rust_gpt_lmms::clap_effect::{read_pcm,write_pcm,Descriptor};
#[test]
fn fixture_worker_lifecycle_and_audio(){
    let Some(path)=std::env::var_os("RGM_CLAP_FIXTURE")else{eprintln!("Fixture unavailable; CI runs this test with the compiled library");return;};
    let path=std::fs::canonicalize(path).unwrap();let temp=tempfile::tempdir().unwrap();
    let listing=temp.path().join("list.json");let input=temp.path().join("input.raw");let output=temp.path().join("out.raw");
    let app=env!("CARGO_BIN_EXE_rust-gpt-lmms");
    assert!(std::process::Command::new(app).arg("--clap-scan").arg(&path).arg(&listing).status().unwrap().success());
    let d:Vec<Descriptor>=serde_json::from_slice(&std::fs::read(listing).unwrap()).unwrap();assert_eq!(d[0].id,"org.rgm.fixture.gain");assert_eq!(d[1].id,"org.rgm.fixture.instrument");
    let pcm=vec![[20000,-16000];777];write_pcm(&input,&pcm).unwrap();
    assert!(std::process::Command::new(app).arg("--clap-render").arg(&path).arg("0").arg(&input).arg(&output).status().unwrap().success());
    assert_eq!(read_pcm(&output).unwrap(),vec![[10000,-8000];777]);
    let params=temp.path().join("params.json");let settings=temp.path().join("settings.rgpreset");
    assert!(std::process::Command::new(app).arg("--clap-params").arg(&path).arg("0").arg(&params).status().unwrap().success());
    let params:Vec<rust_gpt_lmms::clap_effect::Parameter>=rust_gpt_lmms::clap_effect::read_json(&params).unwrap();assert_eq!(params[0].id,17);assert_eq!(params[0].value,0.5);
    let mut config=rust_gpt_lmms::clap_effect::Settings{automation:Vec::new(),plugin_id:d[0].id.clone(),values:vec![(17,0.25)],wet:0.5,native_state:None};
    rust_gpt_lmms::clap_effect::save_settings(&settings,&config).unwrap();
    assert!(std::process::Command::new(app).arg("--clap-render").arg(&path).arg("0").arg(&input).arg(&output).arg(&settings).status().unwrap().success());
    assert_eq!(read_pcm(&output).unwrap(),vec![[12500,-10000];777]);
    let native=temp.path().join("native.json");
    assert!(std::process::Command::new(app).arg("--clap-render").arg(&path).arg("0").arg(&input).arg(&output).arg(&settings).arg(&native).status().unwrap().success());
    config.native_state=rust_gpt_lmms::clap_effect::read_json(&native).unwrap();assert!(config.native_state.is_some());config.values.clear();config.wet=1.;
    rust_gpt_lmms::clap_effect::save_settings(&settings,&config).unwrap();
    assert!(std::process::Command::new(app).arg("--clap-render").arg(&path).arg("0").arg(&input).arg(&output).arg(&settings).status().unwrap().success());assert_eq!(read_pcm(&output).unwrap(),vec![[5000,-4000];777]);
    // A deliberately nonuniform input catches even one sample of latency misalignment.
    let signal:Vec<[i16;2]>=(0..777).map(|i|[i*12,-i*8]).collect();write_pcm(&input,&signal).unwrap();
    assert!(std::process::Command::new(app).arg("--clap-render").arg(&path).arg("0").arg(&input).arg(&output).arg(&settings).status().unwrap().success());assert_eq!(read_pcm(&output).unwrap(),signal.iter().map(|x|[x[0]/4,x[1]/4]).collect::<Vec<_>>());
    config.native_state=None;config.values=vec![(17,10.)];rust_gpt_lmms::clap_effect::save_settings(&settings,&config).unwrap();
    assert!(!std::process::Command::new(app).arg("--clap-render").arg(&path).arg("0").arg(&input).arg(&output).arg(&settings).status().unwrap().success());
    assert!(!std::process::Command::new(app).arg("--clap-render").arg(&path).arg("99").arg(&input).arg(&output).status().unwrap().success());
}

#[test]fn fixture_instrument_renders_timed_notes(){
    use rust_gpt_lmms::{Pattern,ROOT_ROW,clap_effect::InstrumentRequest};
    let Some(path)=std::env::var_os("RGM_CLAP_FIXTURE")else{return;};
    let path=std::fs::canonicalize(path).unwrap();let tmp=tempfile::tempdir().unwrap();
    let req=tmp.path().join("pattern.json");let out=tmp.path().join("instrument.raw");let mut p=Pattern::default();
    p.notes[ROOT_ROW][1]=true;p.lengths[ROOT_ROW][1]=2;p.velocities[ROOT_ROW][1]=127;
    p.notes[ROOT_ROW+4][1]=true;p.lengths[ROOT_ROW+4][1]=1;p.velocities[ROOT_ROW+4][1]=127;
    std::fs::write(&req,serde_json::to_vec(&InstrumentRequest{pattern:p,bpm:120,swing:0.2}).unwrap()).unwrap();
    let app=env!("CARGO_BIN_EXE_rust-gpt-lmms");
    assert!(std::process::Command::new(app).arg("--clap-instrument").arg(&path).arg("1").arg(&req).arg(&out).status().unwrap().success());
    let x=read_pcm(&out).unwrap();assert_eq!(x.len(),88200);assert!(x[..6615].iter().all(|v|*v==[0,0]));
    assert_eq!(x[6615],[ -16384,-16384]);assert_eq!(x[11026],[8192,8192]);assert!(x[17639..].iter().all(|v|*v==[0,0]));
    assert!(!std::process::Command::new(app).arg("--clap-instrument").arg(&path).arg("0").arg(&req).arg(&out).status().unwrap().success());
}

#[test]fn persistent_effect_stream_keeps_state_across_blocks(){
    use std::{io::Read,process::{Command,Stdio}};
    use rust_gpt_lmms::clap_effect::{read_block,write_block,STREAM_BLOCK};
    let Some(path)=std::env::var_os("RGM_CLAP_FIXTURE")else{return;};let path=std::fs::canonicalize(path).unwrap();
    let mut child=Command::new(env!("CARGO_BIN_EXE_rust-gpt-lmms")).arg("--clap-stream").arg(path).arg("0").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input=child.stdin.take().unwrap();let mut output=child.stdout.take().unwrap();let mut hello=[0;8];output.read_exact(&mut hello).unwrap();
    assert_eq!(&hello[..4],b"RGM1");assert_eq!(u32::from_le_bytes(hello[4..].try_into().unwrap()),7);
    let first=[[0.5,-0.25];STREAM_BLOCK];write_block(&mut input,&first).unwrap();let a=read_block(&mut output).unwrap().unwrap();
    assert_eq!(a[..7],[[0.;2];7]);assert_eq!(a[7..],[[0.25,-0.125];STREAM_BLOCK-7]);
    let second=[[0.;2];STREAM_BLOCK];write_block(&mut input,&second).unwrap();let b=read_block(&mut output).unwrap().unwrap();
    assert_eq!(b[..7],[[0.25,-0.125];7]);assert_eq!(b[7..],[[0.;2];STREAM_BLOCK-7]);
    drop(input);assert!(child.wait().unwrap().success());
}

#[test]fn parent_live_pipeline_with_native_fixture(){
    let Some(path)=std::env::var_os("RGM_CLAP_FIXTURE")else{return;};
    let path=std::fs::canonicalize(path).unwrap();
    assert!(std::process::Command::new(env!("CARGO_BIN_EXE_rust-gpt-lmms")).arg("--clap-live-fixture-test").arg(path).status().unwrap().success());
}

#[test]fn master_export_matches_effect_stream_with_preset_and_latency(){
    use rust_gpt_lmms::{Project,Mode,render,clap_effect::{Settings,save_settings}};
    let Some(path)=std::env::var_os("RGM_CLAP_FIXTURE")else{return;};let path=std::fs::canonicalize(path).unwrap();
    let tmp=tempfile::tempdir().unwrap();let project=tmp.path().join("song.rgm");let output=tmp.path().join("master.wav");let preset=tmp.path().join("preset.rgpreset");
    let mut p=Project::demo();p.bpm=240;p.save(&project).unwrap();
    let s=Settings{automation:Vec::new(),plugin_id:"org.rgm.fixture.gain".into(),values:vec![(17,0.25)],wet:0.5,native_state:None};save_settings(&preset,&s).unwrap();
    let app=env!("CARGO_BIN_EXE_rust-gpt-lmms");
    assert!(std::process::Command::new(app).arg("--clap-master-export").arg(&path).arg("0").arg(&project).arg("pattern").arg(&output).arg(&preset).status().unwrap().success());
    let actual=hound::WavReader::open(&output).unwrap().samples::<i16>().collect::<Result<Vec<_>,_>>().unwrap();
    let expected=render(&p,Mode::Pattern).unwrap().iter().map(|v|((v*0.25*0.5+v*0.5)*i16::MAX as f32).round()as i16).collect::<Vec<_>>();
    assert_eq!(actual,expected);
    let before=std::fs::read(&output).unwrap();
    assert!(!std::process::Command::new(app).arg("--clap-master-export").arg(&path).arg("99").arg(&project).arg("pattern").arg(&output).arg(&preset).status().unwrap().success());
    assert_eq!(std::fs::read(&output).unwrap(),before);
}

#[test]fn channel_export_preserves_other_tracks_and_bus_mix(){
    use rust_gpt_lmms::{Project,Mode,LiveSequencer,clap_effect::{Settings,save_settings}};
    let Some(path)=std::env::var_os("RGM_CLAP_FIXTURE")else{return;};let path=std::fs::canonicalize(path).unwrap();
    let tmp=tempfile::tempdir().unwrap();let project=tmp.path().join("song.rgm");let output=tmp.path().join("channel.wav");let preset=tmp.path().join("preset.rgpreset");
    let mut p=Project::demo();p.bpm=240;p.metronome=false;p.tracks[0].fx.bus=1;p.tracks[0].fx.reverb_send=0.25;p.save(&project).unwrap();
    let s=Settings{automation:Vec::new(),plugin_id:"org.rgm.fixture.gain".into(),values:vec![(17,0.25)],wet:0.5,native_state:None};save_settings(&preset,&s).unwrap();
    let app=env!("CARGO_BIN_EXE_rust-gpt-lmms");
    assert!(std::process::Command::new(app).arg("--clap-channel-export").arg(&path).arg("0").arg(&project).arg("pattern").arg("0").arg(&output).arg(&preset).status().unwrap().success());
    let actual=hound::WavReader::open(&output).unwrap().samples::<i16>().collect::<Result<Vec<_>,_>>().unwrap();
    let mut expected=Vec::new();let mut engine=LiveSequencer::new(p,Mode::Pattern,false).unwrap();
    while let Some(mut frame)=engine.next_mix_frame(){for v in &mut frame.channels[0]{*v=v.clamp(-1.,1.)*0.25*0.5+*v*0.5;}
        expected.extend(engine.finish_mix(frame).map(|v|(v.clamp(-1.,1.)*i16::MAX as f32).round()as i16));}
    assert_eq!(actual.len(),expected.len());assert!(actual.iter().zip(expected).all(|(a,b)|(*a as i32-b as i32).abs()<=1));
}

#[test]fn multiple_channel_and_master_rack_export(){
    use rust_gpt_lmms::{Project,Mode,LiveSequencer,clap_effect::{Settings,RackSpec}};
    let Some(path)=std::env::var_os("RGM_CLAP_FIXTURE")else{return;};let path=std::fs::canonicalize(path).unwrap();
    let tmp=tempfile::tempdir().unwrap();let project=tmp.path().join("song.rgm");let output=tmp.path().join("rack.wav");let request=tmp.path().join("rack.json");
    let mut p=Project::demo();p.bpm=240;p.metronome=false;p.tracks[0].fx.bus=1;p.save(&project).unwrap();
    let settings=Settings{automation:Vec::new(),plugin_id:"org.rgm.fixture.gain".into(),values:vec![(17,0.25)],wet:0.5,native_state:None};
    let rack:Vec<_>=[Some(0),Some(1),None].into_iter().map(|track|RackSpec{vst3:false,path:path.clone(),index:0,track,instrument:false,settings:Some(settings.clone())}).collect();
    std::fs::write(&request,serde_json::to_vec(&rack).unwrap()).unwrap();
    let app=env!("CARGO_BIN_EXE_rust-gpt-lmms");
    assert!(std::process::Command::new(app).arg("--clap-rack-export").arg(&project).arg("pattern").arg(&request).arg(&output).status().unwrap().success());
    let actual=hound::WavReader::open(&output).unwrap().samples::<i16>().collect::<Result<Vec<_>,_>>().unwrap();
    let mut engine=LiveSequencer::new(p,Mode::Pattern,false).unwrap();let mut expected=Vec::new();
    let fx=|v:f32|v.clamp(-1.,1.)*0.25*0.5+v*0.5;
    while let Some(mut frame)=engine.next_mix_frame(){for track in [0,1]{frame.channels[track]=frame.channels[track].map(fx);}expected.extend(engine.finish_mix(frame).map(|v|(fx(v).clamp(-1.,1.)*i16::MAX as f32).round()as i16));}
    assert_eq!(actual.len(),expected.len());assert!(actual.iter().zip(expected).all(|(a,b)|(*a as i32-b as i32).abs()<=1));
    let before=std::fs::read(&output).unwrap();let mut invalid=rack;invalid[1].track=Some(0);std::fs::write(&request,serde_json::to_vec(&invalid).unwrap()).unwrap();
    assert!(!std::process::Command::new(app).arg("--clap-rack-export").arg(&project).arg("pattern").arg(&request).arg(&output).status().unwrap().success());assert_eq!(std::fs::read(&output).unwrap(),before);
}

#[test]fn persistent_native_instrument_note_stream(){
    use std::{io::Read,process::{Command,Stdio}};
    use rust_gpt_lmms::clap_effect::{read_block,write_note_block,NoteEvent,STREAM_BLOCK};
    let Some(path)=std::env::var_os("RGM_CLAP_FIXTURE")else{return;};let path=std::fs::canonicalize(path).unwrap();
    let mut child=Command::new(env!("CARGO_BIN_EXE_rust-gpt-lmms")).arg("--clap-instrument-stream").arg(path).arg("1").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input=child.stdin.take().unwrap();let mut output=child.stdout.take().unwrap();let mut hello=[0;8];output.read_exact(&mut hello).unwrap();assert_eq!(&hello[..4],b"RGM1");
    write_note_block(&mut input,&[NoteEvent{time:11,key:60,velocity:127},NoteEvent{time:20,key:64,velocity:127}]).unwrap();
    let a=read_block(&mut output).unwrap().unwrap();assert!(a[..11].iter().all(|v|*v==[0.;2]));assert_eq!(a[11],[-0.25;2]);assert_eq!(a[20],[0.5;2]);
    write_note_block(&mut input,&[NoteEvent{time:3,key:60,velocity:0},NoteEvent{time:8,key:64,velocity:0}]).unwrap();
    let b=read_block(&mut output).unwrap().unwrap();assert_eq!(b[0],[0.5;2]);assert_eq!(b[3],[-0.25;2]);assert_eq!(b[8..],[[0.;2];STREAM_BLOCK-8]);
    drop(input);assert!(child.wait().unwrap().success());
}

#[test]fn native_instrument_full_mix_export(){
    use rust_gpt_lmms::{Project,Mode,LiveSequencer,clap_effect::RackSpec};
    let Some(path)=std::env::var_os("RGM_CLAP_FIXTURE")else{return;};let path=std::fs::canonicalize(path).unwrap();
    let tmp=tempfile::tempdir().unwrap();let project=tmp.path().join("song.rgm");let output=tmp.path().join("rack.wav");let request=tmp.path().join("rack.json");
    let mut p=Project::demo();p.bpm=240;p.metronome=false;p.tracks[0].fx.bus=1;p.save(&project).unwrap();
    let rack=[RackSpec{vst3:false,path,index:1,track:Some(0),instrument:true,settings:None}];
    std::fs::write(&request,serde_json::to_vec(&rack).unwrap()).unwrap();
    assert!(std::process::Command::new(env!("CARGO_BIN_EXE_rust-gpt-lmms")).arg("--clap-rack-export").arg(&project).arg("pattern").arg(&request).arg(&output).status().unwrap().success());
    let actual=hound::WavReader::open(&output).unwrap().samples::<i16>().collect::<Result<Vec<_>,_>>().unwrap();
    let mut engine=LiveSequencer::new(p,Mode::Pattern,false).unwrap();engine.set_native_track(Some(0)).unwrap();let mut expected=Vec::new();let mut n=0;
    while let Some(mut frame)=engine.next_mix_frame(){
        let amp=engine.native_notes().iter().map(|v|*v as f32/127.*0.25).sum::<f32>().min(0.9);
        let sample=if n%2==0{amp}else{-amp};n+=1;frame.channels[0]=frame.channel_gain[0].map(|g|g*sample);
        expected.extend(engine.finish_mix(frame).map(|v|(v.clamp(-1.,1.)*i16::MAX as f32).round()as i16));
    }
    assert_eq!(actual.len(),expected.len());assert!(actual.iter().zip(expected).all(|(a,b)|(*a as i32-b as i32).abs()<=1));
}

#[test]fn two_instruments_presets_and_native_stems(){
    use rust_gpt_lmms::{Project,Mode,LiveSequencer,clap_effect::{RackSpec,Settings}};
    let Some(path)=std::env::var_os("RGM_CLAP_FIXTURE")else{return;};let path=std::fs::canonicalize(path).unwrap();
    let tmp=tempfile::tempdir().unwrap();let project=tmp.path().join("song.rgm");let output=tmp.path().join("rack.wav");let request=tmp.path().join("rack.json");
    let mut p=Project::demo();p.bpm=240;p.metronome=false;p.save(&project).unwrap();
    let settings=Settings{automation:Vec::new(),plugin_id:"org.rgm.fixture.instrument".into(),values:vec![(17,0.25)],wet:1.,native_state:None};
    let rack:Vec<_>=[0,1].into_iter().map(|track|RackSpec{vst3:false,path:path.clone(),index:1,track:Some(track),instrument:true,settings:Some(settings.clone())}).collect();
    std::fs::write(&request,serde_json::to_vec(&rack).unwrap()).unwrap();
    let app=env!("CARGO_BIN_EXE_rust-gpt-lmms");
    assert!(std::process::Command::new(app).arg("--clap-rack-export").arg(&project).arg("pattern").arg(&request).arg(&output).status().unwrap().success());
    let actual=hound::WavReader::open(&output).unwrap().samples::<i16>().collect::<Result<Vec<_>,_>>().unwrap();
    let mut engine=LiveSequencer::new(p.clone(),Mode::Pattern,false).unwrap();engine.set_native_tracks(&[0,1]).unwrap();let mut expected=Vec::new();let mut n=0;
    while let Some(mut frame)=engine.next_mix_frame(){
        for track in [0,1]{let amp=(engine.native_notes_for(track).iter().map(|v|*v as f32/127.*0.25).sum::<f32>()*0.5).min(0.9);
            let sample=if n%2==0{amp}else{-amp};frame.channels[track]=frame.channel_gain[track].map(|g|g*sample);}
        n+=1;expected.extend(engine.finish_mix(frame).map(|v|(v.clamp(-1.,1.)*i16::MAX as f32).round()as i16));
    }
    assert_eq!(actual.len(),expected.len());assert!(actual.iter().zip(expected).all(|(a,b)|(*a as i32-b as i32).abs()<=1));
    let stems=tmp.path().join("stems");std::fs::create_dir(&stems).unwrap();
    assert!(std::process::Command::new(app).arg("--clap-stems").arg(&project).arg("pattern").arg(&request).arg(&stems).status().unwrap().success());
    let mut q=p;for (i,t) in q.tracks.iter_mut().enumerate(){t.mute=i!=0;t.solo=false;}
    let mut e=LiveSequencer::new(q,Mode::Pattern,false).unwrap();e.set_native_track(Some(0)).unwrap();let mut expected=Vec::new();let mut n=0;
    while let Some(mut frame)=e.next_mix_frame(){let amp=(e.native_notes_for(0).iter().map(|v|*v as f32/127.*0.25).sum::<f32>()*0.5).min(0.9);let sample=if n%2==0{amp}else{-amp};n+=1;frame.channels[0]=frame.channel_gain[0].map(|g|g*sample);expected.extend(e.finish_mix(frame).map(|v|(v.clamp(-1.,1.)*i16::MAX as f32).round()as i16));}
    let stem=stems.join("track-01.wav");let a=hound::WavReader::open(&stem).unwrap().samples::<i16>().collect::<Result<Vec<_>,_>>().unwrap();
    assert_eq!(a.len(),expected.len());assert!(a.iter().zip(expected).all(|(a,b)|(*a as i32-b as i32).abs()<=1));
    assert_eq!(std::fs::read_dir(&stems).unwrap().count(),rust_gpt_lmms::TRACKS);
    let before=std::fs::read(&stem).unwrap();assert!(!std::process::Command::new(app).arg("--clap-stems").arg(&project).arg("pattern").arg(&request).arg(&stems).status().unwrap().success());assert_eq!(std::fs::read(stem).unwrap(),before);
}

#[test]fn native_editor_timer_close_and_state_roundtrip(){
    use rust_gpt_lmms::clap_effect::{Settings,save_settings,read_json};
    use base64::{Engine as _,engine::general_purpose::STANDARD};
    let Some(path)=std::env::var_os("RGM_CLAP_FIXTURE")else{return;};let path=std::fs::canonicalize(path).unwrap();
    let temp=tempfile::tempdir().unwrap();let input=temp.path().join("in.json");let output=temp.path().join("out.json");
    let settings=Settings{automation:Vec::new(),plugin_id:"org.rgm.fixture.gain".into(),values:vec![(17,0.25)],wet:0.5,native_state:None};save_settings(&input,&settings).unwrap();
    let app=env!("CARGO_BIN_EXE_rust-gpt-lmms");
    assert!(std::process::Command::new(app).arg("--clap-editor-fixture").arg(&path).arg("0").arg(&input).arg(&output).status().unwrap().success());
    let result:Settings=read_json(&output).unwrap();assert_eq!(result.plugin_id,settings.plugin_id);assert_eq!(result.wet,0.5);assert!(result.values.is_empty());
    assert_eq!(STANDARD.decode(result.native_state.unwrap()).unwrap(),0.75f64.to_le_bytes());
    let before=std::fs::read(&output).unwrap();
    assert!(!std::process::Command::new(app).arg("--clap-editor-fixture").arg(&path).arg("1").arg(&input).arg(&output).status().unwrap().success());assert_eq!(std::fs::read(output).unwrap(),before);
}

#[test]fn clap_automation_exact_offsets_in_effect_and_instrument(){
    use rust_gpt_lmms::clap_effect::{self,Settings,AutomationPoint,NoteEvent,read_block,write_note_block};
    use std::{io::Read,process::{Command,Stdio}};
    let Some(path)=std::env::var_os("RGM_CLAP_FIXTURE")else{return;};let path=std::fs::canonicalize(path).unwrap();
    let tmp=tempfile::tempdir().unwrap();let input=tmp.path().join("in.raw");let output=tmp.path().join("out.raw");let settings=tmp.path().join("auto.json");
    let mut s=Settings{plugin_id:"org.rgm.fixture.gain".into(),values:vec![(17,0.5)],wet:1.,native_state:None,automation:vec![AutomationPoint{frame:19,id:17,value:0.25},AutomationPoint{frame:256,id:17,value:0.75}]};
    clap_effect::save_settings(&settings,&s).unwrap();let pcm=vec![[16000,-16000];530];clap_effect::write_pcm(&input,&pcm).unwrap();
    let app=env!("CARGO_BIN_EXE_rust-gpt-lmms");
    assert!(Command::new(app).arg("--clap-render").arg(&path).arg("0").arg(&input).arg(&output).arg(&settings).status().unwrap().success());
    let a=clap_effect::read_pcm(&output).unwrap();assert_eq!(a.len(),530);assert_eq!(a[18],[8000,-8000]);assert_eq!(a[19],[4000,-4000]);assert_eq!(a[255],[4000,-4000]);assert_eq!(a[256],[12000,-12000]);
    s.plugin_id="org.rgm.fixture.instrument".into();clap_effect::save_settings(&settings,&s).unwrap();
    let mut child=Command::new(app).arg("--clap-instrument-stream").arg(&path).arg("1").arg(&settings).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut tx=child.stdin.take().unwrap();let mut rx=child.stdout.take().unwrap();let mut hello=[0;8];rx.read_exact(&mut hello).unwrap();assert_eq!(&hello[..4],b"RGM1");
    write_note_block(&mut tx,&[NoteEvent{time:0,key:60,velocity:127}]).unwrap();let block=read_block(&mut rx).unwrap().unwrap();
    assert_eq!(block[18],[0.25;2]);assert_eq!(block[19],[-0.125;2]);write_note_block(&mut tx,&[]).unwrap();assert_eq!(read_block(&mut rx).unwrap().unwrap()[0],[0.375;2]);drop(tx);assert!(child.wait().unwrap().success());
}

#[test]fn automated_master_rack_render_aligns_latency_and_rejects_invalid_points(){
    use rust_gpt_lmms::{Project,Mode,render,clap_effect::{Settings,AutomationPoint,RackSpec}};
    let Some(path)=std::env::var_os("RGM_CLAP_FIXTURE")else{return;};let path=std::fs::canonicalize(path).unwrap();
    let tmp=tempfile::tempdir().unwrap();let project=tmp.path().join("song.rgm");let output=tmp.path().join("master.wav");let request=tmp.path().join("rack.json");
    let mut p=Project::demo();p.bpm=240;p.metronome=false;p.save(&project).unwrap();
    let s=Settings{plugin_id:"org.rgm.fixture.gain".into(),values:vec![(17,0.5)],wet:0.5,native_state:None,automation:vec![AutomationPoint{frame:19,id:17,value:0.25},AutomationPoint{frame:256,id:17,value:0.75}]};
    let mut rack=[RackSpec{path,index:0,track:None,instrument:false,vst3:false,settings:Some(s)}];
    let app=env!("CARGO_BIN_EXE_rust-gpt-lmms");
    let run=|rack:&[RackSpec]|{
        std::fs::write(&request,serde_json::to_vec(rack).unwrap()).unwrap();
        std::process::Command::new(app).arg("--clap-rack-export").arg(&project).arg("pattern").arg(&request).arg(&output).status().unwrap().success()
    };
    assert!(run(&rack));
    let actual=hound::WavReader::open(&output).unwrap().samples::<i16>().collect::<Result<Vec<_>,_>>().unwrap();
    let expected=render(&p,Mode::Pattern).unwrap().iter().enumerate().map(|(i,v)|{
        let gain=if i/2<19{0.5}else if i/2<256{0.25}else{0.75};
        ((v.clamp(-1.,1.)*gain*0.5+v*0.5)*i16::MAX as f32).round()as i16
    }).collect::<Vec<_>>();
    assert_eq!(actual.len(),expected.len());assert!(actual.iter().zip(expected).all(|(a,b)|(*a as i32-b as i32).abs()<=1));
    let before=std::fs::read(&output).unwrap();
    rack[0].settings.as_mut().unwrap().automation[0].value=9.;
    assert!(!run(&rack));assert_eq!(std::fs::read(output).unwrap(),before);
}
