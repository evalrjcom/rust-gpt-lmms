//! Restricted VST3 offline stereo effect host. Native code is authorized by
//! explicit selection and executed only in a separate process (not a sandbox).
use std::{ffi::c_void,path::{Path,PathBuf},ptr};
use serde::{Deserialize,Serialize};
use vst3::{Class,ComPtr,ComWrapper,Interface,Steinberg::{*,Vst::*}};
const N:usize=256;
const MAX_LATENCY:usize=88200;
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct Descriptor{pub index:i32,pub id:String,pub name:String}
fn field(s:&[i8])->String{String::from_utf8_lossy(&s.iter().take_while(|&&b|b!=0).map(|&b|b as u8).collect::<Vec<_>>()).into_owned()}
fn id_string(id:&TUID)->String{id.iter().map(|&b|format!("{:02x}",b as u8)).collect()}
fn ok(code:tresult,what:&str)->Result<(),String>{if code==kResultOk{Ok(())}else{Err(format!("VST3 {what} failed ({code})"))}}
fn ext(path:&Path,s:&str)->bool{path.extension().is_some_and(|x|x.eq_ignore_ascii_case(s))}
/// Resolve the exact standard x64 bundle path without searching arbitrary
/// subdirectories or following a bundle symlink outside the chosen bundle.
pub fn binary_path(path:&Path)->Result<PathBuf,String>{
    if !path.is_absolute(){return Err("Select an absolute VST3 path".into());}
    #[cfg(not(all(target_arch="x86_64",any(target_os="windows",target_os="linux"))))]
    {let _=path;return Err("VST3 currently supports x64 Windows/Linux".into());}
    #[cfg(all(target_arch="x86_64",any(target_os="windows",target_os="linux")))]
    {
        if path.is_file(){
            if !(ext(path,"vst3")||cfg!(target_os="linux")&&ext(path,"so")){return Err("Choose a VST3 binary or bundle".into());}
            return path.canonicalize().map_err(|e|e.to_string());
        }
        if !path.is_dir()||!ext(path,"vst3"){return Err("Choose a .vst3 bundle directory".into());}
        let root=path.canonicalize().map_err(|e|e.to_string())?;
        let name=path.file_stem().ok_or("Missing bundle name")?;
        #[cfg(target_os="windows")]let (arch,suffix)=("x86_64-win","vst3");
        #[cfg(target_os="linux")]let (arch,suffix)=("x86_64-linux","so");
        let mut file=std::ffi::OsString::from(name);file.push(".");file.push(suffix);
        let binary=root.join("Contents").join(arch).join(file).canonicalize().map_err(|e|e.to_string())?;
        if !binary.starts_with(&root)||!binary.is_file(){return Err("VST3 bundle binary escapes bundle or is missing".into());}Ok(binary)
    }
}
struct Module{lib:libloading::Library,exit:Option<unsafe extern "system" fn()->bool>}
impl Module{
    unsafe fn open(path:&Path)->Result<Self,String>{
        let path=binary_path(path)?;
        #[cfg(target_os="linux")]
        let lib={
            let local=libloading::os::unix::Library::new(&path).map_err(|e|e.to_string())?;
            let handle=local.into_raw();let local=libloading::os::unix::Library::from_raw(handle);
            let entry=*local.get::<unsafe extern "C" fn(*mut c_void)->bool>(b"ModuleEntry\0").map_err(|e|e.to_string())?;
            let _exit=local.get::<unsafe extern "C" fn()->bool>(b"ModuleExit\0").map_err(|e|e.to_string())?;
            if !entry(handle){return Err("VST3 ModuleEntry failed".into());}
            libloading::Library::from(local)
        };
        #[cfg(target_os="windows")]
        let lib=libloading::Library::new(&path).map_err(|e|e.to_string())?;
        #[cfg(not(any(target_os="linux",target_os="windows")))]
        let lib=libloading::Library::new(&path).map_err(|e|e.to_string())?;
        #[cfg(target_os="windows")]
        let exit={
            let init=lib.get::<unsafe extern "system" fn()->bool>(b"InitDll\0").ok().map(|s|*s);
            let exit=lib.get::<unsafe extern "system" fn()->bool>(b"ExitDll\0").ok().map(|s|*s);
            if init.is_some()!=exit.is_some(){return Err("Incomplete VST3 module lifecycle".into());}
            if let Some(init)=init{if !init(){return Err("VST3 InitDll failed".into());}}exit
        };
        #[cfg(target_os="linux")]let exit=Some(*lib.get::<unsafe extern "system" fn()->bool>(b"ModuleExit\0").map_err(|e|e.to_string())?);
        #[cfg(not(any(target_os="linux",target_os="windows")))]let exit=None;
        Ok(Self{lib,exit})
    }
    unsafe fn factory(&self)->Result<ComPtr<IPluginFactory>,String>{
        let get=self.lib.get::<unsafe extern "system" fn()->*mut IPluginFactory>(b"GetPluginFactory\0").map_err(|e|e.to_string())?;
        ComPtr::from_raw(get()).ok_or("VST3 factory returned null".into())
    }
}
impl Drop for Module{fn drop(&mut self){if let Some(exit)=self.exit{unsafe{let _=exit();}}}}
unsafe fn classes(f:&ComPtr<IPluginFactory>)->Result<Vec<(Descriptor,TUID)>,String>{
    let n=f.countClasses();if !(1..=256).contains(&n){return Err("Unsupported VST3 class count".into());}
    let mut result=Vec::new();
    for i in 0..n{let mut info:PClassInfo=std::mem::zeroed();ok(f.getClassInfo(i,&mut info),"class info")?;
        if field(&info.category)=="Audio Module Class"{
            let d=Descriptor{index:i,id:id_string(&info.cid),name:field(&info.name)};
            if d.name.is_empty()||result.iter().any(|(other,_):&(Descriptor,TUID)|other.id==d.id){return Err("Empty or duplicate VST3 audio class".into());}
            result.push((d,info.cid));
        }
    }Ok(result)
}
/// # Safety
/// The selected binary must be trusted; run only in the native worker.
pub unsafe fn scan(path:&Path)->Result<Vec<Descriptor>,String>{let module=Module::open(path)?;let factory=module.factory()?;Ok(classes(&factory)?.into_iter().map(|(d,_)|d).collect())}
struct Host;
impl Class for Host{type Interfaces=(IHostApplication,);}
impl IHostApplicationTrait for Host{
    unsafe fn getName(&self,name:*mut String128)->tresult{if name.is_null(){return kInvalidArgument;}*name=[0;128];for(i,c)in "Rust GPT LMMS".encode_utf16().enumerate(){(*name)[i]=c;}kResultOk}
    unsafe fn createInstance(&self,_:*mut TUID,_:*mut TUID,out:*mut *mut c_void)->tresult{if !out.is_null(){*out=ptr::null_mut();}kNoInterface}
}
struct Instance{component:ComPtr<IComponent>,processor:Option<ComPtr<IAudioProcessor>>,active:bool,processing:bool,buses:[bool;2],event_bus:bool}
impl Drop for Instance{fn drop(&mut self){unsafe{
    if self.processing{if let Some(p)=&self.processor{let _=p.setProcessing(0);}}
    if self.active{let _=self.component.setActive(0);}
    for d in 0..2{if self.buses[d]{let _=self.component.activateBus(0,d as i32,0,0);}}
    if self.event_bus{let _=self.component.activateBus(1,0,0,0);}
    self.processor.take();let _=self.component.terminate();
}}}
use super::clap_effect::{self,Settings,StreamBlock,NoteEvent,MAX_NOTE_EVENTS};
use std::cell::RefCell;
use base64::{Engine as _,engine::general_purpose::STANDARD};
struct EventList(RefCell<Vec<Event>>);
impl Class for EventList{type Interfaces=(IEventList,);}
impl IEventListTrait for EventList{
    unsafe fn getEventCount(&self)->i32{self.0.borrow().len()as i32}
    unsafe fn getEvent(&self,index:i32,out:*mut Event)->tresult{if index<0||out.is_null(){return kInvalidArgument;}if let Some(e)=self.0.borrow().get(index as usize){*out=*e;kResultOk}else{kInvalidArgument}}
    unsafe fn addEvent(&self,event:*mut Event)->tresult{if event.is_null(){return kInvalidArgument;}let mut list=self.0.borrow_mut();if list.len()>=MAX_NOTE_EVENTS{return kResultFalse;}list.push(*event);kResultOk}
}
fn note_events(notes:&[NoteEvent])->Result<Vec<Event>,String>{
    if notes.len()>MAX_NOTE_EVENTS{return Err("VST3 note budget exceeded".into());}
    let mut result=Vec::with_capacity(notes.len());let mut previous=0;
    for n in notes{if n.time<previous||n.time as usize>=N||n.key>127||n.velocity>127{return Err("Invalid VST3 note event".into());}previous=n.time;
        let mut e:Event=unsafe{std::mem::zeroed()};e.sampleOffset=n.time as i32;
        e.r#type=if n.velocity==0{1}else{0};
        e.__field0=if n.velocity==0{Event__type0{noteOff:NoteOffEvent{channel:0,pitch:n.key as i16,velocity:0.,noteId:n.key as i32,tuning:0.}}}else{Event__type0{noteOn:NoteOnEvent{channel:0,pitch:n.key as i16,tuning:0.,velocity:n.velocity as f32/127.,length:0,noteId:n.key as i32}}};
        result.push(e);
    }Ok(result)
}
const STATE_LIMIT:usize=1024*1024;
struct StateStream(RefCell<(Vec<u8>,usize)>);
impl Class for StateStream{type Interfaces=(IBStream,);}
impl IBStreamTrait for StateStream{
    unsafe fn read(&self,buf:*mut c_void,n:i32,out:*mut i32)->tresult{
        if !out.is_null(){*out=0;}if n<0||n>0&&buf.is_null(){return kInvalidArgument;}
        let mut s=self.0.borrow_mut();let count=(n as usize).min(s.0.len().saturating_sub(s.1));
        if count>0{ptr::copy_nonoverlapping(s.0.as_ptr().add(s.1),buf.cast(),count);s.1+=count;}
        if !out.is_null(){*out=count as i32;}kResultOk
    }
    unsafe fn write(&self,buf:*mut c_void,n:i32,out:*mut i32)->tresult{
        if !out.is_null(){*out=0;}if n<0||n>0&&buf.is_null(){return kInvalidArgument;}let mut s=self.0.borrow_mut();
        let pos=s.1;let Some(end)=pos.checked_add(n as usize)else{return kInvalidArgument;};if end>STATE_LIMIT{return kResultFalse;}
        if end>s.0.len(){s.0.resize(end,0);}if n>0{ptr::copy_nonoverlapping(buf.cast::<u8>(),s.0.as_mut_ptr().add(pos),n as usize);}s.1=end;
        if !out.is_null(){*out=n;}kResultOk
    }
    unsafe fn seek(&self,pos:i64,mode:i32,out:*mut i64)->tresult{
        let mut s=self.0.borrow_mut();let base=match mode{0=>0,1=>s.1 as i64,2=>s.0.len()as i64,_=>return kInvalidArgument};
        let Some(next)=base.checked_add(pos)else{return kInvalidArgument;};if !(0..=STATE_LIMIT as i64).contains(&next){return kInvalidArgument;}s.1=next as usize;if !out.is_null(){*out=next;}kResultOk
    }
    unsafe fn tell(&self,out:*mut i64)->tresult{if out.is_null(){return kInvalidArgument;}*out=self.0.borrow().1 as i64;kResultOk}
}
pub fn validate_settings(s:&Settings,instrument:bool)->Result<(),String>{
    s.validate()?;if s.plugin_id.len()!=32||!s.plugin_id.bytes().all(|b|b.is_ascii_hexdigit())||!s.values.is_empty()||instrument&&s.wet!=1.{return Err("Invalid VST3 settings (component state only)".into());}Ok(())
}
/// # Safety
/// Trusted plugin only; load/process on a native worker. A persistent processor
/// serves both live and offline rendering through a single block interface.
pub unsafe fn blocks(path:&Path,index:i32,settings:&Settings,instrument:bool,realtime:bool,mut next:impl FnMut(usize,Option<&StreamBlock>)->Result<Option<(StreamBlock,Vec<NoteEvent>)>,String>)->Result<(),String>{
    validate_settings(settings,instrument)?;
    let module=Module::open(path)?;let factory=module.factory()?;
    let (_,cid)=classes(&factory)?.into_iter().find(|(d,_)|d.index==index&&d.id==settings.plugin_id).ok_or("VST3 class identity changed")?;
    let host=ComWrapper::new(Host).to_com_ptr::<IHostApplication>().ok_or("Host creation failed")?;
    let mut raw:*mut IComponent=ptr::null_mut();
    ok(factory.createInstance(cid.as_ptr(),IComponent::IID.as_ptr().cast(),(&mut raw as *mut *mut IComponent).cast()),"create component")?;
    let component=ComPtr::from_raw(raw).ok_or("VST3 component null")?;
    ok(component.initialize(host.as_ptr().cast()),"initialize")?;
    let mut instance=Instance{component,processor:None,active:false,processing:false,buses:[false;2],event_bus:false};
    if let Some(state)=&settings.native_state{let bytes=STANDARD.decode(state).map_err(|_|"Invalid component state")?;
        if bytes.len()>STATE_LIMIT{return Err("VST3 state too large".into());}
        let stream=ComWrapper::new(StateStream(RefCell::new((bytes,0)))).to_com_ptr::<IBStream>().ok_or("State stream creation failed")?;
        ok(instance.component.setState(stream.as_ptr()),"restore component state")?;
    }
    instance.processor=Some(instance.component.cast::<IAudioProcessor>().ok_or("No VST3 audio processor")?);
    let p=instance.processor.as_ref().unwrap();
    let inputs=if instrument{0}else{1};
    if instance.component.getBusCount(0,0)!=inputs||instance.component.getBusCount(0,1)!=1{return Err("Unsupported VST3 audio bus configuration".into());}
    let mut input_arr:SpeakerArrangement=3;let mut output_arr:SpeakerArrangement=3;
    ok(p.setBusArrangements(if instrument{ptr::null_mut()}else{&mut input_arr},inputs,&mut output_arr,1),"stereo arrangement")?;
    for dir in 0..2{if instrument&&dir==0{continue;}
        let mut info:BusInfo=std::mem::zeroed();ok(instance.component.getBusInfo(0,dir,0,&mut info),"bus info")?;
        if info.channelCount!=2{return Err("Only stereo VST3 audio supported".into());}
        ok(instance.component.activateBus(0,dir,0,1),"activate bus")?;instance.buses[dir as usize]=true;
    }
    if instrument{
        if instance.component.getBusCount(1,0)!=1{return Err("Instrument requires one event input bus".into());}
        ok(instance.component.activateBus(1,0,0,1),"activate event bus")?;instance.event_bus=true;
    }
    ok(p.canProcessSampleSize(0),"float processing")?;
    let mode=if realtime{0}else{2};
    let mut setup=ProcessSetup{processMode:mode,symbolicSampleSize:0,maxSamplesPerBlock:N as i32,sampleRate:super::RATE as f64};
    ok(p.setupProcessing(&mut setup),"setup processing")?;
    ok(instance.component.setActive(1),"activate")?;instance.active=true;
    let delay=p.getLatencySamples()as usize;if delay>MAX_LATENCY{return Err("VST3 latency exceeds two seconds".into());}
    ok(p.setProcessing(1),"start processing")?;instance.processing=true;
    let mut a=[[0f32;N];2];let mut b=[[0f32;N];2];let mut pending=next(delay,None)?;
    while let Some((block,notes))=pending.take(){
        let events=ComWrapper::new(EventList(RefCell::new(note_events(&notes)?))).to_com_ptr::<IEventList>().ok_or("Event list creation failed")?;
        for ch in 0..2{b[ch].fill(0.);for i in 0..N{let x=block[i][ch];if !x.is_finite(){return Err("Invalid VST3 input".into());}a[ch][i]=x.clamp(-1.,1.);}}
        let mut ap=[a[0].as_mut_ptr(),a[1].as_mut_ptr()];let mut bp=[b[0].as_mut_ptr(),b[1].as_mut_ptr()];
        let mut input=AudioBusBuffers{numChannels:2,silenceFlags:0,__field0:AudioBusBuffers__type0{channelBuffers32:ap.as_mut_ptr()}};
        let mut output=AudioBusBuffers{numChannels:2,silenceFlags:0,__field0:AudioBusBuffers__type0{channelBuffers32:bp.as_mut_ptr()}};
        let mut data:ProcessData=std::mem::zeroed();data.processMode=mode;data.symbolicSampleSize=0;data.numSamples=N as i32;data.numInputs=inputs;data.numOutputs=1;
        data.inputs=if instrument{ptr::null_mut()}else{&mut input};data.outputs=&mut output;data.inputEvents=if instrument{events.as_ptr()}else{ptr::null_mut()};
        ok(p.process(&mut data),"process")?;
        if p.getLatencySamples()as usize!=delay{return Err("Dynamic VST3 latency unsupported".into());}
        let mut result=[[0.;2];N];
        for i in 0..N{for ch in 0..2{let x=if output.silenceFlags&(1<<ch)!=0{0.}else{b[ch][i]};if !x.is_finite(){return Err("Non-finite VST3 output".into());}result[i][ch]=x.clamp(-1.,1.);}}
        pending=next(delay,Some(&result))?;
    }
    ok(p.setProcessing(0),"stop processing")?;instance.processing=false;
    ok(instance.component.setActive(0),"deactivate")?;instance.active=false;Ok(())
}
/// # Safety
/// Trusted native worker only.
pub unsafe fn process(path:&Path,index:i32,id:&str,pcm:&[[i16;2]],wet:f32)->Result<Vec<[i16;2]>,String>{
    if pcm.is_empty()||pcm.len()>super::media::MAX_AUDIO_FRAMES||!wet.is_finite()||!(0.0..=1.).contains(&wet){return Err("Invalid VST3 render request".into());}
    let settings=Settings{plugin_id:id.into(),values:Vec::new(),wet:wet as f64,native_state:None};
    let mut result=Vec::with_capacity(pcm.len());let(mut submitted,mut processed)=(0,0);
    blocks(path,index,&settings,false,false,|delay,previous|{
        if let Some(block)=previous{for x in block{if processed>=delay&&processed-delay<pcm.len(){let dry=pcm[processed-delay];result.push(std::array::from_fn(|ch|(x[ch]*wet*32768.+dry[ch]as f32*(1.-wet)).round().clamp(i16::MIN as f32,i16::MAX as f32)as i16));}processed+=1;}}
        if submitted>=pcm.len()+delay{return Ok(None);}
        let block=std::array::from_fn(|i|pcm.get(submitted+i).map_or([0.;2],|x|x.map(|v|v as f32/32768.)));submitted+=N;Ok(Some((block,Vec::new())))
    })?;
    if result.len()!=pcm.len(){return Err("VST3 render duration mismatch".into());}Ok(result)
}
/// # Safety
/// Trusted native worker only. Uses the existing bounded CLAP-neutral
/// audio/note IPC protocol, without mixing or latency correction in the child.
pub unsafe fn stream(path:&Path,index:i32,settings:&Settings,instrument:bool,reader:&mut impl std::io::Read,writer:&mut impl std::io::Write)->Result<(),String>{
    let mut notes=Vec::new();
    blocks(path,index,settings,instrument,true,|delay,previous|{
        if let Some(block)=previous{clap_effect::write_block(writer,block).map_err(|e|e.to_string())?;}
        else{writer.write_all(b"RGM1").and_then(|_|writer.write_all(&(delay as u32).to_le_bytes())).and_then(|_|writer.flush()).map_err(|e|e.to_string())?;}
        if instrument{
            if !clap_effect::read_note_block(reader,&mut notes)?{return Ok(None);}
            Ok(Some(([[0.;2];N],notes.iter().map(|e|NoteEvent{time:e.header.time as u16,key:e.key as u8,velocity:e.velocity.mul_add(127.,0.).round()as u8}).collect())))
        }else{Ok(clap_effect::read_block(reader).map_err(|e|e.to_string())?.map(|x|(x,Vec::new())))}
    })
}
#[cfg(test)]mod tests{use super::*;
#[test]fn bundle_resolution_is_exact(){
    let temp=tempfile::tempdir().unwrap();let bundle=temp.path().join("Test.vst3");
    #[cfg(target_os="windows")]let binary=bundle.join("Contents/x86_64-win/Test.vst3");
    #[cfg(target_os="linux")]let binary=bundle.join("Contents/x86_64-linux/Test.so");
    #[cfg(any(target_os="linux",target_os="windows"))]{std::fs::create_dir_all(binary.parent().unwrap()).unwrap();std::fs::write(&binary,b"not executed").unwrap();assert_eq!(binary_path(&bundle).unwrap(),binary.canonicalize().unwrap());}
    assert!(binary_path(Path::new("relative.vst3")).is_err());assert!(binary_path(&temp.path().join("missing.vst3")).is_err());
}
}
