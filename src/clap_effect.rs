//! Restricted offline CLAP stereo effect host.
//! Native libraries execute code with the user's privileges. Only call these
//! functions in an explicitly authorized worker process or with our test fixture.
//! This is not a sandbox, a real-time insert host, or a general CLAP instrument host.
use clap_sys::{
    audio_buffer::clap_audio_buffer, entry::clap_plugin_entry,
    events::{clap_event_header,clap_input_events,clap_output_events},
    ext::audio_ports::{clap_audio_port_info,clap_plugin_audio_ports},
    factory::plugin_factory::clap_plugin_factory, host::clap_host,
    plugin::clap_plugin, process::{clap_process,CLAP_PROCESS_ERROR},
    version::CLAP_VERSION,
};
use serde::{Deserialize,Serialize};
use std::{ffi::{c_char,c_void,CStr,CString},path::Path,ptr,
    sync::atomic::{AtomicBool,Ordering}};
const BLOCK:usize=256;
const MAX_PLUGINS:u32=256;
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct Descriptor{pub index:u32,pub id:String,pub name:String}

struct Entry{raw:*const clap_plugin_entry,_lib:libloading::Library}
impl Entry{
    unsafe fn open(path:&Path)->Result<Self,String>{
        if !path.is_absolute()||!path.is_file()||!path.extension().is_some_and(|e|e.eq_ignore_ascii_case("clap")){
            return Err("Select an absolute path to a trusted .clap library file".into());
        }
        let path_c=CString::new(path.to_str().ok_or("Plugin path must be UTF-8")?).map_err(|_|"Invalid plugin path")?;
        let lib=libloading::Library::new(path).map_err(|e|e.to_string())?;
        let raw=*lib.get::<*const clap_plugin_entry>(b"clap_entry\0").map_err(|e|e.to_string())?;
        let e=raw.as_ref().ok_or("Null CLAP entry")?;
        if e.clap_version.major!=1{return Err("Unsupported CLAP major version".into());}
        let init=e.init.ok_or("Missing entry init")?;
        if e.deinit.is_none()||e.get_factory.is_none(){return Err("Incomplete CLAP entry".into());}
        if !init(path_c.as_ptr()){return Err("CLAP entry initialization failed".into());}
        Ok(Self{raw,_lib:lib})
    }
    unsafe fn factory(&self)->Result<&clap_plugin_factory,String>{
        let ptr=((*self.raw).get_factory.unwrap())(b"clap.plugin-factory\0".as_ptr().cast());
        (ptr as *const clap_plugin_factory).as_ref().ok_or("No CLAP plugin factory".into())
    }
}
impl Drop for Entry{fn drop(&mut self){unsafe{((*self.raw).deinit.unwrap())();}}}
unsafe fn string(p:*const c_char)->Result<String,String>{
    if p.is_null(){return Err("Missing plugin descriptor string".into());}
    let s=CStr::from_ptr(p).to_string_lossy();if s.len()>4096{return Err("Plugin descriptor string too long".into());}Ok(s.into_owned())
}
unsafe fn list(factory:&clap_plugin_factory)->Result<Vec<Descriptor>,String>{
    let count=factory.get_plugin_count.ok_or("Missing factory count")?(factory);
    let get=factory.get_plugin_descriptor.ok_or("Missing factory descriptor")?;
    if count==0||count>MAX_PLUGINS{return Err("Unsupported plugin count".into());}
    let mut out=Vec::new();
    for i in 0..count{let d=get(factory,i).as_ref().ok_or("Missing descriptor")?;
        if d.clap_version.major==1{out.push(Descriptor{index:i,id:string(d.id)?,name:string(d.name)?});}}
    Ok(out)
}
/// # Safety
/// The selected library is arbitrary native code. Use only explicitly trusted files.
pub unsafe fn scan(path:&Path)->Result<Vec<Descriptor>,String>{
    let e=Entry::open(path)?;list(e.factory()?)
}
struct Requests{restart:AtomicBool,callback:AtomicBool}
unsafe extern "C" fn extension(_: *const clap_host,_:*const c_char)->*const c_void{ptr::null()}
unsafe extern "C" fn restart(h:*const clap_host){if let Some(r)=((*h).host_data as *const Requests).as_ref(){r.restart.store(true,Ordering::Release);}}
unsafe extern "C" fn callback(h:*const clap_host){if let Some(r)=((*h).host_data as *const Requests).as_ref(){r.callback.store(true,Ordering::Release);}}
unsafe extern "C" fn request_process(_: *const clap_host){}
unsafe extern "C" fn event_count(_: *const clap_input_events)->u32{0}
unsafe extern "C" fn event_get(_: *const clap_input_events,_:u32)->*const clap_event_header{ptr::null()}
unsafe extern "C" fn event_push(_: *const clap_output_events,_:*const clap_event_header)->bool{false}
struct Instance{raw:*const clap_plugin,active:bool,started:bool}
impl Drop for Instance{
    fn drop(&mut self){unsafe{
        let p=&*self.raw;
        if self.started{if let Some(f)=p.stop_processing{f(self.raw);}}
        if self.active{if let Some(f)=p.deactivate{f(self.raw);}}
        if let Some(f)=p.destroy{f(self.raw);}
    }}
}
unsafe fn validate_ports(p:*const clap_plugin)->Result<(),String>{
    let ext=(*p).get_extension.ok_or("Missing plugin extension API")?;
    let ports=(ext(p,b"clap.audio-ports\0".as_ptr().cast()) as *const clap_plugin_audio_ports).as_ref().ok_or("Plugin has no audio port extension")?;
    let count=ports.count.ok_or("Missing audio port count")?;
    let get=ports.get.ok_or("Missing audio port information")?;
    for input in [true,false]{
        if count(p,input)!=1{return Err("Only one stereo input and one stereo output are supported".into());}
        let mut info:clap_audio_port_info=std::mem::zeroed();
        if !get(p,0,input,&mut info)||info.channel_count!=2{return Err("Only stereo effects are supported".into());}
    }
    Ok(())
}
/// # Safety
/// The selected library must be trusted. This function invokes its native ABI.
/// Processing uses default plugin parameters, fixed-size blocks, no MIDI or state.
/// The caller must isolate the native library from the main DAW process.
pub unsafe fn process(path:&Path,index:u32,pcm:&[[i16;2]])->Result<Vec<[i16;2]>,String>{
    if pcm.is_empty()||pcm.len()>super::media::MAX_AUDIO_FRAMES{return Err("Invalid clip duration".into());}
    let entry=Entry::open(path)?;
    let factory=entry.factory()?;
    let descriptor=list(factory)?.into_iter().find(|d|d.index==index).ok_or("Plugin index unavailable")?;
    let id=CString::new(descriptor.id).map_err(|_|"Invalid plugin ID")?;
    let mut requests=Requests{restart:AtomicBool::new(false),callback:AtomicBool::new(false)};
    let host=clap_host{clap_version:CLAP_VERSION,host_data:(&mut requests as *mut Requests).cast(),
        name:b"Rust GPT LMMS\0".as_ptr().cast(),vendor:b"Rust GPT LMMS\0".as_ptr().cast(),
        url:b"https://github.com/evalrjcom/rust-gpt-lmms\0".as_ptr().cast(),version:b"1.0\0".as_ptr().cast(),
        get_extension:Some(extension),request_restart:Some(restart),request_process:Some(request_process),request_callback:Some(callback)};
    let p=factory.create_plugin.ok_or("Missing factory create")?(factory,&host,id.as_ptr());
    let raw=p.as_ref().ok_or("Plugin creation failed")?;
    if raw.destroy.is_none(){return Err("Missing plugin destroy".into())};
    let mut instance=Instance{raw:p,active:false,started:false};
    let init=raw.init.ok_or("Missing plugin init")?;
    if !init(p){return Err("Plugin init failed".into());}
    validate_ports(p)?;
    if raw.deactivate.is_none()||raw.stop_processing.is_none(){return Err("Incomplete processing lifecycle".into());}
    if !raw.activate.ok_or("Missing activate")?(p,super::RATE as f64,1,BLOCK as u32){return Err("Plugin activation failed".into());}
    instance.active=true;
    if !raw.start_processing.ok_or("Missing start processing")?(p){return Err("Plugin start failed".into());}
    instance.started=true;
    let run=raw.process.ok_or("Missing process callback")?;
    let events=clap_input_events{ctx:ptr::null_mut(),size:Some(event_count),get:Some(event_get)};
    let out_events=clap_output_events{ctx:ptr::null_mut(),try_push:Some(event_push)};
    let mut output=Vec::with_capacity(pcm.len());
    let mut input=[[0.0f32;BLOCK];2];let mut result=[[0.0f32;BLOCK];2];
    for (i,chunk) in pcm.chunks(BLOCK).enumerate(){
        if requests.restart.load(Ordering::Acquire){return Err("Plugin requested an unsupported restart".into());}
        if requests.callback.swap(false,Ordering::AcqRel){if let Some(f)=raw.on_main_thread{f(p);}}
        for ch in 0..2{input[ch].fill(0.);result[ch].fill(0.);for (j,x) in chunk.iter().enumerate(){input[ch][j]=x[ch]as f32/32768.;}}
        let mut input_ptrs=[input[0].as_mut_ptr(),input[1].as_mut_ptr()];
        let mut output_ptrs=[result[0].as_mut_ptr(),result[1].as_mut_ptr()];
        let input_buffer=clap_audio_buffer{data32:input_ptrs.as_mut_ptr(),data64:ptr::null_mut(),channel_count:2,latency:0,constant_mask:0};
        let mut output_buffer=clap_audio_buffer{data32:output_ptrs.as_mut_ptr(),data64:ptr::null_mut(),channel_count:2,latency:0,constant_mask:0};
        let block=clap_process{steady_time:(i*BLOCK)as i64,frames_count:chunk.len()as u32,transport:ptr::null(),
            audio_inputs:&input_buffer,audio_outputs:&mut output_buffer,audio_inputs_count:1,audio_outputs_count:1,in_events:&events,out_events:&out_events};
        let status=run(p,&block);
        if status==CLAP_PROCESS_ERROR{return Err("Plugin processing failed".into());}
        for j in 0..chunk.len(){let mut frame=[0i16;2];for ch in 0..2{
            let k=if output_buffer.constant_mask&(1u64<<ch)!=0{0}else{j};
            let v=result[ch][k];if !v.is_finite(){return Err("Plugin emitted non-finite audio".into());}
            frame[ch]=(v.clamp(-1.,32767./32768.)*32768.).round()as i16;
        }output.push(frame);}
    }
    if requests.restart.load(Ordering::Acquire){return Err("Plugin requested an unsupported restart".into());}
    drop(instance);Ok(output)
}
pub fn write_pcm(path:&Path,pcm:&[[i16;2]])->Result<(),String>{
    use std::io::Write;
    if pcm.len()>super::media::MAX_AUDIO_FRAMES{return Err("PCM too long".into());}
    let mut f=std::io::BufWriter::new(std::fs::File::create(path).map_err(|e|e.to_string())?);
    for frame in pcm{for x in frame{f.write_all(&x.to_le_bytes()).map_err(|e|e.to_string())?;}}
    f.flush().map_err(|e|e.to_string())
}
pub fn read_pcm(path:&Path)->Result<Vec<[i16;2]>,String>{
    let size=std::fs::metadata(path).map_err(|e|e.to_string())?.len();
    if size==0||size%4!=0||size>super::media::MAX_AUDIO_FRAMES as u64*4{return Err("Invalid PCM size".into());}
    use std::io::Read;
    let mut bytes=Vec::with_capacity(size as usize);
    std::fs::File::open(path).map_err(|e|e.to_string())?.take(size+1).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
    if bytes.len()!=size as usize{return Err("PCM file changed size".into());}
    Ok(bytes.chunks_exact(4).map(|x|[i16::from_le_bytes([x[0],x[1]]),i16::from_le_bytes([x[2],x[3]])]).collect())
}
