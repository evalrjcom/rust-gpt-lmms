//! Responsive exports: one immutable job, bounded native worker lifetime,
//! explicit cancel, and parent-owned temporary outputs. No FLTK calls here.
use rust_gpt_lmms::{Project,Mode,TRACKS,clap_effect::{self,RackSpec}};
use std::{path::{Path,PathBuf},ffi::OsStr,sync::{Arc,atomic::{AtomicBool,Ordering},mpsc::{self,Receiver,TryRecvError}},time::{Duration,Instant},process::{Command,Stdio}};
#[derive(Clone,Copy)]pub enum Kind{Wav,Stems}
pub struct Job{cancel:Arc<AtomicBool>,result:Receiver<Result<String,String>>,started:Instant}
impl Job{
    pub fn start(destination:PathBuf,project:Project,mode:Mode,rack:Vec<RackSpec>,kind:Kind)->Result<Self,String>{
        let cancel=Arc::new(AtomicBool::new(false));let flag=cancel.clone();let(tx,result)=mpsc::sync_channel(1);
        std::thread::Builder::new().name("export-supervisor".into()).stack_size(16*1024*1024).spawn(move||{
            let value=execute(&destination,&project,mode,&rack,kind,&flag);
            let _=tx.send(value);
        }).map_err(|e|e.to_string())?;
        Ok(Self{cancel,result,started:Instant::now()})
    }
    pub fn cancel(&self){self.cancel.store(true,Ordering::Release);}
    pub fn cancelling(&self)->bool{self.cancel.load(Ordering::Acquire)}
    pub fn seconds(&self)->u64{self.started.elapsed().as_secs()}
    pub fn poll(&self)->Option<Result<String,String>>{
        match self.result.try_recv(){Ok(r)=>Some(r),Err(TryRecvError::Empty)=>None,Err(TryRecvError::Disconnected)=>Some(Err("Export worker supervisor stopped".into()))}
    }
}
impl Drop for Job{fn drop(&mut self){self.cancel();}}
fn check(flag:&AtomicBool)->Result<(),String>{if flag.load(Ordering::Acquire){Err("Export cancelled".into())}else{Ok(())}}
fn worker(args:&[&OsStr],seconds:u64,flag:&AtomicBool)->Result<(),String>{
    check(flag)?;
    let mut child=Command::new(std::env::current_exe().map_err(|e|e.to_string())?).args(args)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e|e.to_string())?;
    let deadline=Instant::now()+Duration::from_secs(seconds);
    loop{
        if flag.load(Ordering::Acquire)||Instant::now()>=deadline{let _=child.kill();let _=child.wait();return if flag.load(Ordering::Acquire){Err("Export cancelled".into())}else{Err("Export timed out".into())};}
        match child.try_wait(){Ok(Some(s))=>return if s.success(){check(flag)}else{Err(format!("Export worker failed ({s})"))},Ok(None)=>{},Err(e)=>{let _=child.kill();let _=child.wait();return Err(e.to_string());}}
        std::thread::sleep(Duration::from_millis(25));
    }
}
fn publish_stems(stage:&Path,destination:&Path,flag:&AtomicBool)->Result<(),String>{
    let names:Vec<_>=(0..TRACKS).map(|i|format!("track-{:02}.wav",i+1)).collect();
    for name in &names{
        if destination.join(name).exists(){return Err(format!("Refusing to overwrite {name}"));}
        if !stage.join(name).is_file(){return Err(format!("Missing staged stem {name}"));}
    }
    check(flag)?;
    // Commit is intentionally non-cancellable once publication starts. The
    // worker never sees the final destination. Roll back newly linked files
    // if any no-clobber operation fails.
    let mut installed=Vec::new();
    for name in &names{let path=destination.join(name);
        if let Err(e)=std::fs::hard_link(stage.join(name),&path){
            for p in installed{let _=std::fs::remove_file(p);}
            return Err(format!("Stem publication failed (hard links required): {e}"));
        }installed.push(path);
    }Ok(())
}
fn execute(destination:&Path,project:&Project,mode:Mode,rack:&[RackSpec],kind:Kind,flag:&AtomicBool)->Result<String,String>{
    check(flag)?;clap_effect::validate_rack(rack)?;
    let dir=match kind{Kind::Wav=>destination.parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or_else(||Path::new(".")),Kind::Stems=>destination};
    if !dir.is_dir(){return Err("Export destination directory missing".into());}
    if matches!(kind,Kind::Stems){for i in 0..TRACKS{if dir.join(format!("track-{:02}.wav",i+1)).exists(){return Err("Stem files already exist; choose an empty directory".into());}}}
    // Parent owns all paths, including worker output: cancellation removes
    // staged files even if the child was terminated abruptly.
    let stage=tempfile::tempdir_in(dir).map_err(|e|e.to_string())?;
    let project_path=stage.path().join("project.rgm");let config=stage.path().join("rack.json");
    project.save(&project_path)?;
    std::fs::write(&config,serde_json::to_vec(rack).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
    let mode=match mode{Mode::Song=>"song",Mode::Pattern=>"pattern",Mode::Session=>"session"};
    match kind{
        Kind::Wav=>{
            let out=stage.path().join("mix.wav");
            worker(&[OsStr::new("--clap-rack-export"),project_path.as_os_str(),OsStr::new(mode),config.as_os_str(),out.as_os_str()],300,flag)?;
            let mut file=tempfile::NamedTempFile::new_in(dir).map_err(|e|e.to_string())?;
            std::io::copy(&mut std::fs::File::open(&out).map_err(|e|e.to_string())?,file.as_file_mut()).map_err(|e|e.to_string())?;
            file.as_file().sync_all().map_err(|e|e.to_string())?;check(flag)?;
            file.persist(destination).map_err(|e|e.to_string())?;Ok("Stereo WAV exported".into())
        },
        Kind::Stems=>{
            let out=stage.path().join("stems");std::fs::create_dir(&out).map_err(|e|e.to_string())?;
            worker(&[OsStr::new("--clap-stems"),project_path.as_os_str(),OsStr::new(mode),config.as_os_str(),out.as_os_str()],900,flag)?;
            publish_stems(&out,destination,flag)?;Ok(format!("Exported {TRACKS} stems"))
        }
    }
}
#[cfg(test)]mod tests{use super::*;
#[test]fn cancelled_and_colliding_stems_do_not_publish(){
    let temp=tempfile::tempdir().unwrap();let src=temp.path().join("src");let dst=temp.path().join("dst");std::fs::create_dir(&src).unwrap();std::fs::create_dir(&dst).unwrap();
    for i in 0..TRACKS{std::fs::write(src.join(format!("track-{:02}.wav",i+1)),b"new").unwrap();}
    let flag=AtomicBool::new(true);assert!(publish_stems(&src,&dst,&flag).is_err());assert_eq!(std::fs::read_dir(&dst).unwrap().count(),0);
    flag.store(false,Ordering::Release);std::fs::write(dst.join("track-02.wav"),b"original").unwrap();
    assert!(publish_stems(&src,&dst,&flag).is_err());assert_eq!(std::fs::read(dst.join("track-02.wav")).unwrap(),b"original");assert_eq!(std::fs::read_dir(&dst).unwrap().count(),1);
    std::fs::remove_file(dst.join("track-02.wav")).unwrap();publish_stems(&src,&dst,&flag).unwrap();assert_eq!(std::fs::read_dir(&dst).unwrap().count(),TRACKS);
}
#[test]fn pre_cancelled_job_never_creates_destination_files(){
    let temp=tempfile::tempdir().unwrap();let path=temp.path().join("existing.wav");std::fs::write(&path,b"original").unwrap();
    assert!(execute(&path,&Project::demo(),Mode::Pattern,&[],Kind::Wav,&AtomicBool::new(true)).is_err());
    assert_eq!(std::fs::read(path).unwrap(),b"original");assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(),1);
}
}
