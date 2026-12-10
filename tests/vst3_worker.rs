#![cfg(feature="desktop")]
use rust_gpt_lmms::{clap_effect::{read_pcm,write_pcm,read_json},vst3_effect::Descriptor};
#[test]fn vst3_native_worker_scan_render_and_identity(){
    let Some(path)=std::env::var_os("RGM_VST3_FIXTURE")else{return;};let path=std::fs::canonicalize(path).unwrap();
    let tmp=tempfile::tempdir().unwrap();let scan=tmp.path().join("scan.json");let input=tmp.path().join("input.raw");let output=tmp.path().join("output.raw");let app=env!("CARGO_BIN_EXE_rust-gpt-lmms");
    assert!(std::process::Command::new(app).arg("--vst3-scan").arg(&path).arg(&scan).status().unwrap().success());
    let list:Vec<Descriptor>=read_json(&scan).unwrap();assert_eq!(list.len(),1);let d=&list[0];assert_eq!(d.name,"RGM VST3 Gain");
    let pcm:Vec<_>=(0..777).map(|i|[10000+i*4,-8000-i*4]).collect();write_pcm(&input,&pcm).unwrap();
    let run=|id:&str,wet:&str|std::process::Command::new(app).arg("--vst3-render").arg(&path).arg(d.index.to_string()).arg(id).arg(&input).arg(&output).arg(wet).status().unwrap().success();
    assert!(run(&d.id,"0.5"));let rendered=read_pcm(&output).unwrap();
    assert_eq!(rendered,pcm.iter().map(|v|[(v[0] as i32*3/4)as i16,(v[1] as i32*3/4)as i16]).collect::<Vec<_>>());
    let before=std::fs::read(&output).unwrap();assert!(!run("bad-id","1"));assert_eq!(std::fs::read(&output).unwrap(),before);
    assert!(!run(&d.id,"NaN"));assert_eq!(std::fs::read(output).unwrap(),before);
}
