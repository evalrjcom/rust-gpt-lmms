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
    let params=temp.path().join("params.json");let settings=temp.path().join("settings.rgpreset");
    assert!(std::process::Command::new(app).arg("--clap-params").arg(&path).arg("0").arg(&params).status().unwrap().success());
    let params:Vec<rust_gpt_lmms::clap_effect::Parameter>=rust_gpt_lmms::clap_effect::read_json(&params).unwrap();assert_eq!(params[0].id,17);assert_eq!(params[0].value,0.5);
    let mut config=rust_gpt_lmms::clap_effect::Settings{plugin_id:d[0].id.clone(),values:vec![(17,0.25)],wet:0.5,native_state:None};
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
