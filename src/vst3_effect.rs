//! Restricted VST3 offline stereo effect host. Native code is authorized by
//! explicit selection and executed only in a separate process (not a sandbox).
use std::{ffi::{c_void,OsStr},path::{Path,PathBuf},ptr};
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
struct Instance{component:ComPtr<IComponent>,processor:Option<ComPtr<IAudioProcessor>>,active:bool,processing:bool,buses:[bool;2]}
impl Drop for Instance{fn drop(&mut self){unsafe{
    if self.processing{if let Some(p)=&self.processor{let _=p.setProcessing(0);}}
    if self.active{let _=self.component.setActive(0);}
    for d in 0..2{if self.buses[d]{let _=self.component.activateBus(0,d as i32,0,0);}}
    self.processor.take();let _=self.component.terminate();
}}}
/// # Safety
/// Native library must be explicitly trusted. Invoke in a bounded worker.
/// Default settings, one stereo input/output, 32-bit float, 44.1kHz,
/// compensated fixed latency. No controller, event input, automation or tails.
pub unsafe fn process(path:&Path,index:i32,id:&str,pcm:&[[i16;2]],wet:f32)->Result<Vec<[i16;2]>,String>{
    if pcm.is_empty()||pcm.len()>super::media::MAX_AUDIO_FRAMES||!wet.is_finite()||!(0.0..=1.).contains(&wet){return Err("Invalid VST3 render request".into());}
    let module=Module::open(path)?;let factory=module.factory()?;
    let (d,cid)=classes(&factory)?.into_iter().find(|(d,_)|d.index==index&&d.id==id).ok_or("VST3 class identity changed")?;
    let _=d;
    let host=ComWrapper::new(Host).to_com_ptr::<IHostApplication>().ok_or("Host creation failed")?;
    let mut raw: *mut IComponent=ptr::null_mut();
    ok(factory.createInstance(cid.as_ptr(),IComponent::IID.as_ptr(),(&mut raw as *mut *mut IComponent).cast()),"create component")?;
    let component=ComPtr::from_raw(raw).ok_or("VST3 component null")?;
    ok(component.initialize(host.as_ptr().cast()),"initialize")?;
    let mut instance=Instance{component,processor:None,active:false,processing:false,buses:[false;2]};
    instance.processor=Some(instance.component.cast::<IAudioProcessor>().ok_or("No VST3 audio processor")?);
    let p=instance.processor.as_ref().unwrap();
    for dir in 0..2{if instance.component.getBusCount(0,dir)!=1{return Err("Only one audio input/output bus supported".into());}}
    let mut input_arr:SpeakerArrangement=3;let mut output_arr:SpeakerArrangement=3;
    ok(p.setBusArrangements(&mut input_arr,1,&mut output_arr,1),"stereo arrangement")?;
    for dir in 0..2{
        let mut info:BusInfo=std::mem::zeroed();ok(instance.component.getBusInfo(0,dir,0,&mut info),"bus info")?;
        if info.channelCount!=2{return Err("Only stereo VST3 effects supported".into());}
        ok(instance.component.activateBus(0,dir,0,1),"activate bus")?;instance.buses[dir as usize]=true;
    }
    ok(p.canProcessSampleSize(0),"float processing")?;
    let mut setup=ProcessSetup{processMode:2,symbolicSampleSize:0,maxSamplesPerBlock:N as i32,sampleRate:super::RATE as f64};
    ok(p.setupProcessing(&mut setup),"setup processing")?;
    ok(instance.component.setActive(1),"activate")?;instance.active=true;
    let delay=p.getLatencySamples()as usize;if delay>MAX_LATENCY{return Err("VST3 latency exceeds two seconds".into());}
    ok(p.setProcessing(1),"start processing")?;instance.processing=true;
    let mut result=Vec::with_capacity(pcm.len());let total=pcm.len()+delay;
    let mut a=[[0f32;N];2];let mut b=[[0f32;N];2];let mut offset=0usize;
    while offset<total{
        let n=(total-offset).min(N);
        for ch in 0..2{a[ch].fill(0.);b[ch].fill(0.);for i in 0..n{if let Some(src)=pcm.get(offset+i){a[ch][i]=src[ch]as f32/32768.;}}}
        let mut ap=[a[0].as_mut_ptr(),a[1].as_mut_ptr()];let mut bp=[b[0].as_mut_ptr(),b[1].as_mut_ptr()];
        let mut input=AudioBusBuffers{numChannels:2,silenceFlags:0,__field0:AudioBusBuffers__type0{channelBuffers32:ap.as_mut_ptr()}};
        let mut output=AudioBusBuffers{numChannels:2,silenceFlags:0,__field0:AudioBusBuffers__type0{channelBuffers32:bp.as_mut_ptr()}};
        let mut data:ProcessData=std::mem::zeroed();data.processMode=2;data.symbolicSampleSize=0;data.numSamples=n as i32;data.numInputs=1;data.numOutputs=1;data.inputs=&mut input;data.outputs=&mut output;
        ok(p.process(&mut data),"process")?;
        if p.getLatencySamples()as usize!=delay{return Err("Dynamic VST3 latency unsupported".into());}
        for i in 0..n{
            let index=offset+i;if index<delay{continue;}let dry=pcm[index-delay];let mut frame=[0i16;2];
            for ch in 0..2{let x=if output.silenceFlags&(1<<ch)!=0{0.}else{b[ch][i]};
                if !x.is_finite(){return Err("Non-finite VST3 output".into());}
                frame[ch]=(x*wet*32768.+dry[ch]as f32*(1.-wet)).round().clamp(i16::MIN as f32,i16::MAX as f32)as i16;
            }result.push(frame);
        }offset+=n;
    }
    ok(p.setProcessing(0),"stop processing")?;instance.processing=false;
    ok(instance.component.setActive(0),"deactivate")?;instance.active=false;
    if result.len()!=pcm.len(){return Err("VST3 render duration mismatch".into());}Ok(result)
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
