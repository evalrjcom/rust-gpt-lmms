#![cfg(feature="desktop")]
use rust_gpt_lmms::{clap_effect::{read_pcm,write_pcm,read_json},vst3_effect::Descriptor};
#[test]fn vst3_native_worker_scan_render_and_identity(){
    let Some(path)=std::env::var_os("RGM_VST3_FIXTURE")else{return;};let path=std::fs::canonicalize(path).unwrap();
    let tmp=tempfile::tempdir().unwrap();let scan=tmp.path().join("scan.json");let input=tmp.path().join("input.raw");let output=tmp.path().join("output.raw");let app=env!("CARGO_BIN_EXE_rust-gpt-lmms");
    assert!(std::process::Command::new(app).arg("--vst3-scan").arg(&path).arg(&scan).status().unwrap().success());
    let list:Vec<Descriptor>=read_json(&scan).unwrap();assert_eq!(list.len(),2);let d=&list[0];assert_eq!(d.name,"RGM VST3 Gain");
    let pcm:Vec<_>=(0..777).map(|i|[10000+i*4,-8000-i*4]).collect();write_pcm(&input,&pcm).unwrap();
    let run=|id:&str,wet:&str|std::process::Command::new(app).arg("--vst3-render").arg(&path).arg(d.index.to_string()).arg(id).arg(&input).arg(&output).arg(wet).status().unwrap().success();
    assert!(run(&d.id,"0.5"));let rendered=read_pcm(&output).unwrap();
    assert_eq!(rendered,pcm.iter().map(|v|[(v[0] as i32*3/4)as i16,(v[1] as i32*3/4)as i16]).collect::<Vec<_>>());
    let before=std::fs::read(&output).unwrap();assert!(!run("bad-id","1"));assert_eq!(std::fs::read(&output).unwrap(),before);
    assert!(!run(&d.id,"NaN"));assert_eq!(std::fs::read(output).unwrap(),before);
}

#[test]fn vst3_live_instrument_state_and_rack_export(){
    use rust_gpt_lmms::{Project,Mode,LiveSequencer,clap_effect::{self,RackSpec,Settings,NoteEvent,STREAM_BLOCK}};
    use std::{io::Read,process::{Command,Stdio}};
    use base64::{Engine as _,engine::general_purpose::STANDARD};
    let Some(path)=std::env::var_os("RGM_VST3_FIXTURE")else{return;};let path=std::fs::canonicalize(path).unwrap();
    let tmp=tempfile::tempdir().unwrap();let scan=tmp.path().join("scan.json");let app=env!("CARGO_BIN_EXE_rust-gpt-lmms");
    assert!(Command::new(app).arg("--vst3-scan").arg(&path).arg(&scan).status().unwrap().success());
    let list:Vec<Descriptor>=read_json(&scan).unwrap();let d=&list[1];
    assert!(Command::new(app).arg("--vst3-live-fixture-test").arg(&path).status().unwrap().success());
    let settings=Settings{automation:Vec::new(),plugin_id:d.id.clone(),values:Vec::new(),wet:1.,native_state:Some(STANDARD.encode(0.25f32.to_le_bytes()))};
    let config=tmp.path().join("settings.json");clap_effect::save_settings(&config,&settings).unwrap();
    let mut child=Command::new(app).arg("--vst3-instrument-stream").arg(&path).arg("1").arg(&config).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input=child.stdin.take().unwrap();let mut output=child.stdout.take().unwrap();let mut hello=[0;8];output.read_exact(&mut hello).unwrap();assert_eq!(&hello[..4],b"RGM1");
    clap_effect::write_note_block(&mut input,&[NoteEvent{time:12,key:60,velocity:127},NoteEvent{time:20,key:64,velocity:127}]).unwrap();
    let a=clap_effect::read_block(&mut output).unwrap().unwrap();assert_eq!(a[11],[0.;2]);assert_eq!(a[12],[0.125;2]);assert_eq!(a[20],[0.25;2]);
    clap_effect::write_note_block(&mut input,&[NoteEvent{time:3,key:60,velocity:0},NoteEvent{time:8,key:64,velocity:0}]).unwrap();let b=clap_effect::read_block(&mut output).unwrap().unwrap();assert_eq!(b[0],[0.25;2]);assert_eq!(b[3],[0.125;2]);assert_eq!(b[8..],[[0.;2];STREAM_BLOCK-8]);drop(input);assert!(child.wait().unwrap().success());
    let project=tmp.path().join("project.rgm");let request=tmp.path().join("rack.json");let wav=tmp.path().join("rack.wav");
    let mut p=Project::demo();p.bpm=240;p.metronome=false;p.save(&project).unwrap();
    let rack=[RackSpec{path,index:1,track:Some(0),instrument:true,vst3:true,settings:Some(settings)}];
    std::fs::write(&request,serde_json::to_vec(&rack).unwrap()).unwrap();
    assert!(Command::new(app).arg("--clap-rack-export").arg(&project).arg("pattern").arg(&request).arg(&wav).status().unwrap().success());
    let actual=hound::WavReader::open(wav).unwrap().samples::<i16>().collect::<Result<Vec<_>,_>>().unwrap();
    let mut engine=LiveSequencer::new(p,Mode::Pattern,false).unwrap();engine.set_native_track(Some(0)).unwrap();let mut expected=Vec::new();
    while let Some(mut frame)=engine.next_mix_frame(){let amp=(engine.native_notes_for(0).iter().map(|v|*v as f32/127.).sum::<f32>()*0.125).min(1.);frame.channels[0]=frame.channel_gain[0].map(|g|g*amp);expected.extend(engine.finish_mix(frame).map(|v|(v.clamp(-1.,1.)*i16::MAX as f32).round()as i16));}
    assert_eq!(actual.len(),expected.len());assert!(actual.iter().zip(expected).all(|(a,b)|(*a as i32-b as i32).abs()<=1));
}

#[test]fn controller_preset_roundtrip_and_first_block_parameter(){
    use rust_gpt_lmms::clap_effect::{Settings,save_settings,NoteEvent,write_note_block,read_block};
    use std::{io::Read,process::{Command,Stdio}};
    let Some(path)=std::env::var_os("RGM_VST3_FIXTURE")else{return;};let path=std::fs::canonicalize(path).unwrap();let tmp=tempfile::tempdir().unwrap();
    let app=env!("CARGO_BIN_EXE_rust-gpt-lmms");let scan=tmp.path().join("scan.json");let input=tmp.path().join("in.json");let preset=tmp.path().join("out.json");
    assert!(Command::new(app).arg("--vst3-scan").arg(&path).arg(&scan).status().unwrap().success());
    let list:Vec<Descriptor>=read_json(&scan).unwrap();let original=Settings{automation:Vec::new(),plugin_id:list[1].id.clone(),values:Vec::new(),wet:1.,native_state:None};save_settings(&input,&original).unwrap();
    assert!(Command::new(app).arg("--vst3-configure-fixture").arg(&path).arg("1").arg(&input).arg(&preset).status().unwrap().success());
    let mut s:Settings=read_json(&preset).unwrap();assert_eq!(s.values,vec![(17,0.25)]);assert!(s.native_state.is_some());
    // Override captured state with a normalized processor parameter event.
    s.values=vec![(17,0.75)];s.automation=vec![rust_gpt_lmms::clap_effect::AutomationPoint{frame:19,id:17,value:0.25},rust_gpt_lmms::clap_effect::AutomationPoint{frame:256,id:17,value:0.5}];save_settings(&preset,&s).unwrap();
    let mut child=Command::new(app).arg("--vst3-instrument-stream").arg(&path).arg("1").arg(&preset).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut tx=child.stdin.take().unwrap();let mut rx=child.stdout.take().unwrap();let mut hello=[0;8];rx.read_exact(&mut hello).unwrap();
    write_note_block(&mut tx,&[NoteEvent{time:0,key:60,velocity:127}]).unwrap();let block=read_block(&mut rx).unwrap().unwrap();assert_eq!(block[0],[0.375;2]);assert_eq!(block[18],[0.375;2]);assert_eq!(block[19],[0.125;2]);
    write_note_block(&mut tx,&[]).unwrap();assert_eq!(read_block(&mut rx).unwrap().unwrap()[0],[0.25;2]);
    drop(tx);assert!(child.wait().unwrap().success());
}

#[test]fn mixed_clap_vst3_rack_export_and_persistence(){
    use rust_gpt_lmms::{Project,Mode,LiveSequencer,clap_effect::{RackSpec,Settings,SavedInsert,AutomationPoint}};
    use std::sync::Arc;
    let (Some(clap),Some(vst3))=(std::env::var_os("RGM_CLAP_FIXTURE"),std::env::var_os("RGM_VST3_FIXTURE"))else{return;};
    let clap=std::fs::canonicalize(clap).unwrap();let vst3=std::fs::canonicalize(vst3).unwrap();
    let tmp=tempfile::tempdir().unwrap();let scan=tmp.path().join("scan.json");let project=tmp.path().join("mixed.rgm");let request=tmp.path().join("rack.json");let wav=tmp.path().join("mixed.wav");
    let app=env!("CARGO_BIN_EXE_rust-gpt-lmms");
    assert!(std::process::Command::new(app).arg("--vst3-scan").arg(&vst3).arg(&scan).status().unwrap().success());
    let list:Vec<Descriptor>=read_json(&scan).unwrap();
    let settings=|id:String,value:f64|Settings{plugin_id:id,values:vec![(17,value)],wet:0.5,native_state:None,automation:vec![AutomationPoint{frame:256,id:17,value:0.75}]};
    let rack=vec![
        RackSpec{path:clap,index:0,track:Some(0),instrument:false,vst3:false,settings:Some(settings("org.rgm.fixture.gain".into(),0.25))},
        RackSpec{path:vst3.clone(),index:0,track:Some(1),instrument:false,vst3:true,settings:Some(settings(list[0].id.clone(),0.5))},
        RackSpec{path:vst3,index:0,track:None,instrument:false,vst3:true,settings:Some(settings(list[0].id.clone(),0.25))}
    ];
    let mut p=Project::demo();p.bpm=240;p.metronome=false;p.tracks[0].fx.bus=1;
    p.native_rack=Arc::new(rack.iter().map(|r|SavedInsert{track:r.track,instrument:false,vst3:r.vst3,name:"Mixed fixture".into(),settings:r.settings.clone().unwrap(),bypass:false}).collect());
    p.save(&project).unwrap();let loaded=Project::load(&project).unwrap();assert_eq!(loaded.native_rack,p.native_rack);
    std::fs::write(&request,serde_json::to_vec(&rack).unwrap()).unwrap();
    assert!(std::process::Command::new(app).arg("--clap-rack-export").arg(&project).arg("pattern").arg(&request).arg(&wav).status().unwrap().success());
    let actual=hound::WavReader::open(wav).unwrap().samples::<i16>().collect::<Result<Vec<_>,_>>().unwrap();
    let mut engine=LiveSequencer::new(loaded,Mode::Pattern,false).unwrap();let mut expected=Vec::new();let mut frame_index=0;
    let fx=|v:f32,g:f32|v.clamp(-1.,1.)*g*0.5+v*0.5;
    while let Some(mut frame)=engine.next_mix_frame(){
        let (a,b)=if frame_index<256{(0.25,0.5)}else{(0.75,0.75)};
        frame.channels[0]=frame.channels[0].map(|v|fx(v,a));frame.channels[1]=frame.channels[1].map(|v|fx(v,b));
        expected.extend(engine.finish_mix(frame).map(|v|(fx(v,a).clamp(-1.,1.)*i16::MAX as f32).round()as i16));frame_index+=1;
    }
    assert_eq!(actual.len(),expected.len());assert!(actual.iter().zip(expected).all(|(a,b)|(*a as i32-b as i32).abs()<=1));
}
