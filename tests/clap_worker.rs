#![cfg(feature="desktop")]
use rust_gpt_lmms::clap_effect::{read_pcm,write_pcm,Descriptor};
#[test]
fn fixture_worker_lifecycle_and_audio(){
    let Some(path)=std::env::var_os("RGM_CLAP_FIXTURE")else{eprintln!("Fixture unavailable; CI runs this test with the compiled library");return;};
    let path=std::fs::canonicalize(path).unwrap();let temp=tempfile::tempdir().unwrap();
    let listing=temp.path().join("list.json");let input=temp.path().join("input.raw");let output=temp.path().join("out.raw");
    let app=env!("CARGO_BIN_EXE_rust-gpt-lmms");
    assert!(std::process::Command::new(app).arg("--clap-scan").arg(&path).arg(&listing).status().unwrap().success());
    let d:Vec<Descriptor>=serde_json::from_slice(&std::fs::read(listing).unwrap()).unwrap();assert_eq!(d[0].id,"org.rgm.fixture.gain");
    let pcm=vec![[20000,-16000];777];write_pcm(&input,&pcm).unwrap();
    assert!(std::process::Command::new(app).arg("--clap-render").arg(&path).arg("0").arg(&input).arg(&output).status().unwrap().success());
    assert_eq!(read_pcm(&output).unwrap(),vec![[10000,-8000];777]);
    assert!(!std::process::Command::new(app).arg("--clap-render").arg(&path).arg("99").arg(&input).arg(&output).status().unwrap().success());
}
