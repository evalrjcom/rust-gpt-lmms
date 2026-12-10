use rust_gpt_lmms::{Project,clap_effect::{SavedInsert,Settings,Descriptor,resolve_saved_insert}};
use std::sync::Arc;
fn insert()->SavedInsert{SavedInsert{vst3:false,track:Some(3),instrument:true,name:"Portable instrument".into(),settings:Settings{automation:Vec::new(),plugin_id:"test.portable.instrument".into(),values:vec![(17,0.25)],wet:1.,native_state:Some("AQIDBA==".into())},bypass:false}}
#[test]fn native_rack_project_roundtrip_without_paths(){
    let dir=tempfile::tempdir().unwrap();let path=dir.path().join("portable.rgm");let mut p=Project::demo();p.native_rack=Arc::new(vec![insert()]);
    p.save(&path).unwrap();let saved=std::fs::read_to_string(&path).unwrap();let json:serde_json::Value=serde_json::from_str(&saved).unwrap();
    let item=&json["native_rack"][0];assert!(item.get("path").is_none());assert!(item.get("index").is_none());
    let loaded=Project::load(&path).unwrap();assert_eq!(loaded.native_rack,p.native_rack);
    let mut bad=json.clone();bad["native_rack"][0]["path"]=serde_json::json!("/untrusted/plugin.clap");assert!(serde_json::from_value::<Project>(bad).is_err());
    // Old files remain valid and contain no native rack until explicitly edited.
    let mut old=json;old.as_object_mut().unwrap().remove("native_rack");let p:Project=serde_json::from_value(old).unwrap();p.validate().unwrap();assert!(p.native_rack.is_empty());
}
#[test]fn saved_rack_rejects_invalid_targets_and_identity(){
    let mut p=Project::demo();let a=insert();p.native_rack=Arc::new(vec![a.clone(),a.clone()]);assert!(p.validate().is_err());
    let mut bad=a.clone();bad.track=None;p.native_rack=Arc::new(vec![bad]);assert!(p.validate().is_err());
    let mut bad=a.clone();bad.settings.native_state=Some("not base64!".into());p.native_rack=Arc::new(vec![bad]);assert!(p.validate().is_err());
    let good=Descriptor{index:19,id:a.settings.plugin_id.clone(),name:a.name.clone()};let other=Descriptor{index:0,id:"different".into(),name:a.name.clone()};
    assert!(resolve_saved_insert(&a,&[other.clone()]).is_err());
    let mut collision=good.clone();collision.name="Different product with same ID".into();assert!(resolve_saved_insert(&a,&[collision]).is_err());
    assert_eq!(resolve_saved_insert(&a,&[other,good.clone()]).unwrap().index,19);
    assert!(resolve_saved_insert(&a,&[good.clone(),good]).is_err());
}
