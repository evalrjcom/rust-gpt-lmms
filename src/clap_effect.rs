//! Restricted offline CLAP stereo effect host.
//! Native libraries execute code with the user's privileges. Only call these
//! functions in an explicitly authorized worker process or with our test fixture.
//! This is not a sandbox, a real-time insert host, or a general CLAP instrument host.
use clap_sys::{
    audio_buffer::clap_audio_buffer, entry::clap_plugin_entry,
    events::{clap_event_header,clap_input_events,clap_output_events,clap_event_param_value,clap_event_note,clap_event_midi,CLAP_EVENT_MIDI,CLAP_CORE_EVENT_SPACE_ID,CLAP_EVENT_PARAM_VALUE,CLAP_EVENT_NOTE_ON,CLAP_EVENT_NOTE_OFF},
    ext::params::{clap_plugin_params,clap_param_info,CLAP_PARAM_IS_READONLY,CLAP_PARAM_IS_STEPPED,CLAP_PARAM_IS_HIDDEN},
    ext::audio_ports::{clap_audio_port_info,clap_plugin_audio_ports},
    ext::{state::clap_plugin_state,latency::clap_plugin_latency,note_ports::{clap_plugin_note_ports,clap_note_port_info,CLAP_NOTE_DIALECT_CLAP,CLAP_NOTE_DIALECT_MIDI}},
    stream::{clap_istream,clap_ostream},
    factory::plugin_factory::clap_plugin_factory, host::clap_host,
    plugin::clap_plugin, process::{clap_process,CLAP_PROCESS_ERROR},
    version::CLAP_VERSION,
};
use serde::{Deserialize,Serialize};
use base64::{Engine as _,engine::general_purpose::STANDARD};
use std::{ffi::{c_char,c_void,CStr,CString},path::Path,ptr,
    sync::atomic::{AtomicBool,Ordering}};
const BLOCK:usize=256;
const MAX_PLUGINS:u32=256;
const MAX_STATE:usize=1024*1024;
const MAX_LATENCY:usize=44100*2;
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct Descriptor{pub index:u32,pub id:String,pub name:String}
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct Parameter{pub id:u32,pub name:String,pub min:f64,pub max:f64,pub value:f64,pub stepped:bool}
#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]
pub struct Settings{pub plugin_id:String,pub values:Vec<(u32,f64)>,pub wet:f64,#[serde(default,skip_serializing_if="Option::is_none")]pub native_state:Option<String>,#[serde(default,skip_serializing_if="Vec::is_empty")]pub automation:Vec<AutomationPoint>}
#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AutomationPoint{pub frame:u64,pub id:u32,pub value:f64}
impl Settings{pub fn validate(&self)->Result<(),String>{if let Some(state)=&self.native_state{decode_state(state)?;}if self.plugin_id.len()>4096||self.values.len()>256||!self.wet.is_finite()||!(0.0..=1.).contains(&self.wet)||self.values.iter().any(|(_,v)|!v.is_finite()){return Err("Invalid effect settings".into());}let mut ids=std::collections::HashSet::new();if self.values.iter().any(|(id,_)|!ids.insert(*id)){return Err("Duplicate parameter ID".into());}
    if self.automation.len()>4096||self.automation.iter().any(|p|p.frame>super::RATE as u64*3600||!p.value.is_finite())||self.automation.windows(2).any(|w|(w[0].frame,w[0].id)>=(w[1].frame,w[1].id)){return Err("Invalid automation points: sort by frame/ID, no duplicates, maximum 4096".into());}Ok(())}
    pub fn validate_clap(&self)->Result<(),String>{self.validate()}
}
pub fn read_json<T:serde::de::DeserializeOwned>(path:&Path)->Result<T,String>{use std::io::Read;let mut b=Vec::new();std::fs::File::open(path).map_err(|e|e.to_string())?.take(2*1024*1024+1).read_to_end(&mut b).map_err(|e|e.to_string())?;if b.len()>2*1024*1024{return Err("Settings file too large".into());}serde_json::from_slice(&b).map_err(|e|e.to_string())}
pub fn save_settings(path:&Path,s:&Settings)->Result<(),String>{use std::io::Write;s.validate()?;let dir=path.parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or_else(||Path::new("."));let mut f=tempfile::NamedTempFile::new_in(dir).map_err(|e|e.to_string())?;serde_json::to_writer_pretty(f.as_file_mut(),s).map_err(|e|e.to_string())?;f.flush().map_err(|e|e.to_string())?;f.as_file().sync_all().map_err(|e|e.to_string())?;f.persist(path).map_err(|e|e.to_string())?;Ok(())}

fn decode_state(s:&str)->Result<Vec<u8>,String>{if s.len()>MAX_STATE*4/3+4{return Err("Native state exceeds 1 MiB".into());}let b=STANDARD.decode(s).map_err(|_|"Invalid native state encoding")?;if b.len()>MAX_STATE{return Err("Native state exceeds 1 MiB".into());}Ok(b)}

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
unsafe extern "C" fn event_count(list: *const clap_input_events)->u32{let v=((*list).ctx as *const Vec<clap_event_param_value>).as_ref();v.map_or(0,|v|v.len()as u32)}
unsafe extern "C" fn event_get(list: *const clap_input_events,i:u32)->*const clap_event_header{let Some(v)=((*list).ctx as *const Vec<clap_event_param_value>).as_ref()else{return ptr::null();};v.get(i as usize).map_or(ptr::null(),|x|&x.header)}
unsafe fn parameter_info(p:*const clap_plugin)->Result<Vec<(Parameter,*mut c_void)>,String>{
    let ext=(*p).get_extension.ok_or("Missing plugin extension API")?;
    let Some(params)=(ext(p,b"clap.params\0".as_ptr().cast())as *const clap_plugin_params).as_ref()else{return Ok(Vec::new());};
    let count=params.count.ok_or("Missing parameter count")?(p);
    if count>16384{return Err("Plugin parameter count exceeds limit".into());}
    let info=params.get_info.ok_or("Missing parameter info")?;
    let value=params.get_value.ok_or("Missing parameter value")?;
    let mut result=Vec::new();
    for i in 0..count{let mut x:clap_param_info=std::mem::zeroed();if !info(p,i,&mut x){continue;}
        if x.flags&(CLAP_PARAM_IS_READONLY|CLAP_PARAM_IS_HIDDEN)!=0{continue;}
        let mut v=x.default_value;if !value(p,x.id,&mut v)||!v.is_finite(){v=x.default_value;}
        if !x.min_value.is_finite()||!x.max_value.is_finite()||x.min_value>x.max_value||!v.is_finite(){continue;}
        let name=String::from_utf8_lossy(&x.name.iter().take_while(|&&v|v!=0).map(|&v|v as u8).collect::<Vec<_>>()).into_owned();
        result.push((Parameter{id:x.id,name,min:x.min_value,max:x.max_value,value:v.clamp(x.min_value,x.max_value),stepped:x.flags&CLAP_PARAM_IS_STEPPED!=0},x.cookie));
        if result.len()==256{break;}
    }Ok(result)
}
// Resolve and validate automation before activation. Cookies are owned by the
// current plugin instance; never persist them in the project.
unsafe fn automation_events(p:*const clap_plugin,s:Option<&Settings>)->Result<Vec<(u64,clap_event_param_value)>,String>{
    let Some(s)=s else{return Ok(Vec::new());};
    if s.automation.is_empty(){return Ok(Vec::new());}
    let info=parameter_info(p)?;
    let mut events=Vec::with_capacity(s.automation.len());
    for a in &s.automation{
        let (meta,cookie)=info.iter().find(|(x,_)|x.id==a.id).ok_or("Unknown CLAP automation parameter")?;
        if a.value<meta.min||a.value>meta.max||(meta.stepped&&a.value.fract()!=0.){return Err(format!("Automation value out of range for {}",meta.name));}
        events.push((a.frame,clap_event_param_value{header:clap_event_header{size:std::mem::size_of::<clap_event_param_value>()as u32,time:0,space_id:CLAP_CORE_EVENT_SPACE_ID,type_:CLAP_EVENT_PARAM_VALUE,flags:0},param_id:a.id,cookie:*cookie,note_id:-1,port_index:-1,channel:-1,key:-1,value:a.value}));
    }Ok(events)
}
fn append_automation(out:&mut Vec<clap_event_param_value>,scheduled:&[(u64,clap_event_param_value)],cursor:&mut usize,start:u64,count:usize){
    while let Some((frame,event))=scheduled.get(*cursor){
        if *frame>=start+count as u64{break;}
        if *frame>=start{let mut e=*event;e.header.time=(*frame-start)as u32;
            // A scheduled point at zero overrides the preset's initial value.
            if let Some(prior)=out.iter_mut().find(|x|x.header.time==e.header.time&&x.param_id==e.param_id){*prior=e;}else{out.push(e);}
        }*cursor+=1;
    }
}
// Both kinds of events remain alive until process returns. The sorted header
// pointers are built after filling the vectors, so no reallocation invalidates them.
unsafe extern "C" fn mixed_count(list:*const clap_input_events)->u32{
    ((*list).ctx as *const Vec<*const clap_event_header>).as_ref().map_or(0,|v|v.len()as u32)
}
unsafe extern "C" fn mixed_get(list:*const clap_input_events,i:u32)->*const clap_event_header{
    ((*list).ctx as *const Vec<*const clap_event_header>).as_ref().and_then(|v|v.get(i as usize)).copied().unwrap_or(ptr::null())
}
fn host_for(requests:&mut Requests)->clap_host{clap_host{clap_version:CLAP_VERSION,host_data:(requests as *mut Requests).cast(),
    name:b"Rust GPT LMMS\0".as_ptr().cast(),vendor:b"Rust GPT LMMS\0".as_ptr().cast(),url:b"https://github.com/evalrjcom/rust-gpt-lmms\0".as_ptr().cast(),version:b"1.0\0".as_ptr().cast(),
    get_extension:Some(extension),request_restart:Some(restart),request_process:Some(request_process),request_callback:Some(callback)}}
unsafe fn instance_for(factory:&clap_plugin_factory,host:&clap_host,id:&str)->Result<Instance,String>{
    let id=CString::new(id).map_err(|_|"Invalid plugin ID")?;
    let p=factory.create_plugin.ok_or("Missing factory create")?(factory,host,id.as_ptr());
    let raw=p.as_ref().ok_or("Plugin creation failed")?;
    if raw.destroy.is_none(){return Err("Missing plugin destroy".into());}
    let instance=Instance{raw:p,active:false,started:false};
    if !raw.init.ok_or("Missing plugin init")?(p){return Err("Plugin init failed".into());}
    Ok(instance)
}
/// # Safety
/// Execute trusted native code only in an explicitly authorized worker.
pub unsafe fn parameters(path:&Path,index:u32)->Result<Vec<Parameter>,String>{
    let entry=Entry::open(path)?;let factory=entry.factory()?;
    let descriptor=list(factory)?.into_iter().find(|d|d.index==index).ok_or("Plugin index unavailable")?;
    let mut requests=Requests{restart:AtomicBool::new(false),callback:AtomicBool::new(false)};
    let host=host_for(&mut requests);let instance=instance_for(factory,&host,&descriptor.id)?;
    validate_ports(instance.raw)?;
    Ok(parameter_info(instance.raw)?.into_iter().map(|(p,_)|p).collect())
}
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
struct StateWriter{bytes:Vec<u8>,failed:bool}
struct StateReader<'a>{bytes:&'a [u8],pos:usize}
unsafe extern "C" fn write_state(stream:*const clap_ostream,buf:*const c_void,size:u64)->i64{
    let w=&mut *((*stream).ctx as *mut StateWriter);
    if size==0{return 0;}
    if buf.is_null()||size>(MAX_STATE-w.bytes.len())as u64{w.failed=true;return -1;}
    w.bytes.extend_from_slice(std::slice::from_raw_parts(buf.cast::<u8>(),size as usize));size as i64
}
unsafe extern "C" fn read_state(stream:*const clap_istream,buf:*mut c_void,size:u64)->i64{
    let r=&mut *((*stream).ctx as *mut StateReader<'_>);
    let n=size.min((r.bytes.len()-r.pos)as u64)as usize;
    if n==0{return 0;}if buf.is_null(){return -1;}
    ptr::copy_nonoverlapping(r.bytes.as_ptr().add(r.pos),buf.cast::<u8>(),n);r.pos+=n;n as i64
}
unsafe fn state_extension(p:*const clap_plugin)->Option<&'static clap_plugin_state>{let ext=(*p).get_extension?;(ext(p,b"clap.state\0".as_ptr().cast())as *const clap_plugin_state).as_ref()}
unsafe fn load_state(p:*const clap_plugin,encoded:&str)->Result<(),String>{
    let bytes=decode_state(encoded)?;let ext=state_extension(p).ok_or("Plugin does not support native state")?;
    let mut reader=StateReader{bytes:&bytes,pos:0};
    let input=clap_istream{ctx:(&mut reader as *mut StateReader<'_>).cast(),read:Some(read_state)};
    if !ext.load.ok_or("Missing state load")?(p,&input){return Err("Plugin rejected native state".into());}Ok(())
}
unsafe fn save_state(p:*const clap_plugin)->Result<Option<String>,String>{
    let Some(ext)=state_extension(p)else{return Ok(None);};
    let mut writer=StateWriter{bytes:Vec::new(),failed:false};let out=clap_ostream{ctx:(&mut writer as *mut StateWriter).cast(),write:Some(write_state)};
    if !ext.save.ok_or("Missing state save")?(p,&out)||writer.failed{return Err("Plugin state save failed or exceeds 1 MiB".into());}
    Ok(Some(STANDARD.encode(writer.bytes)))
}
unsafe fn latency(p:*const clap_plugin)->Result<usize,String>{
    let ext=(*p).get_extension.ok_or("Missing plugin extension API")?;
    let Some(l)=(ext(p,b"clap.latency\0".as_ptr().cast())as *const clap_plugin_latency).as_ref()else{return Ok(0);};
    let n=l.get.ok_or("Missing latency getter")?(p)as usize;
    if n>MAX_LATENCY{return Err("Plugin latency exceeds two seconds".into());}Ok(n)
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
/// Processing uses fixed-size blocks, optional parameter values, no MIDI or opaque plugin state.
/// The caller must isolate the native library from the main DAW process.
pub unsafe fn process(path:&Path,index:u32,pcm:&[[i16;2]])->Result<Vec<[i16;2]>,String>{process_settings(path,index,pcm,None)}
/// # Safety
/// Execute trusted native code only in a separate worker.
pub unsafe fn process_settings(path:&Path,index:u32,pcm:&[[i16;2]],settings:Option<&Settings>)->Result<Vec<[i16;2]>,String>{Ok(render_with_state(path,index,pcm,settings,false)?.0)}
/// # Safety
/// Execute trusted native code only in a separate worker. Optional state is captured after processing has stopped.
pub unsafe fn render_with_state(path:&Path,index:u32,pcm:&[[i16;2]],settings:Option<&Settings>,capture_state:bool)->Result<(Vec<[i16;2]>,Option<String>),String>{
    if pcm.is_empty()||pcm.len()>super::media::MAX_AUDIO_FRAMES{return Err("Invalid clip duration".into());}
    let entry=Entry::open(path)?;
    let factory=entry.factory()?;
    let descriptor=list(factory)?.into_iter().find(|d|d.index==index).ok_or("Plugin index unavailable")?;
    let mut requests=Requests{restart:AtomicBool::new(false),callback:AtomicBool::new(false)};
    let host=host_for(&mut requests);let mut instance=instance_for(factory,&host,&descriptor.id)?;
    let p=instance.raw;let raw=&*p;
    if let Some(s)=settings{s.validate()?;if s.plugin_id!=descriptor.id{return Err("Preset belongs to a different plugin ID".into());}if let Some(state)=&s.native_state{load_state(p,state)?;}}
    validate_ports(p)?;
    let mut parameter_events=Vec::new();
    if let Some(s)=settings{
        s.validate()?;if s.plugin_id!=descriptor.id{return Err("Preset belongs to a different plugin ID".into());}
        let info=parameter_info(p)?;
        for &(id,v) in &s.values{let (meta,cookie)=info.iter().find(|(x,_)|x.id==id).ok_or("Unknown or read-only parameter")?;
            if v<meta.min||v>meta.max||(meta.stepped&&v.fract()!=0.){return Err(format!("Parameter {} out of range",meta.name));}
            parameter_events.push(clap_event_param_value{header:clap_event_header{size:std::mem::size_of::<clap_event_param_value>()as u32,time:0,space_id:CLAP_CORE_EVENT_SPACE_ID,type_:CLAP_EVENT_PARAM_VALUE,flags:0},param_id:id,cookie:*cookie,note_id:-1,port_index:-1,channel:-1,key:-1,value:v});
        }
    }
    let scheduled=automation_events(p,settings)?;let mut cursor=0;
    let initial=parameter_events;let mut parameter_events=Vec::with_capacity(initial.len()+scheduled.len());
    let wet=settings.map_or(1.,|s|s.wet)as f32;
    if raw.deactivate.is_none()||raw.stop_processing.is_none(){return Err("Incomplete processing lifecycle".into());}
    if !raw.activate.ok_or("Missing activate")?(p,super::RATE as f64,1,BLOCK as u32){return Err("Plugin activation failed".into());}
    instance.active=true;
    let delay=latency(p)?;
    if !raw.start_processing.ok_or("Missing start processing")?(p){return Err("Plugin start failed".into());}
    instance.started=true;
    let run=raw.process.ok_or("Missing process callback")?;
    let mut events=clap_input_events{ctx:ptr::null_mut(),size:Some(event_count),get:Some(event_get)};
    let out_events=clap_output_events{ctx:ptr::null_mut(),try_push:Some(event_push)};
    let mut output=Vec::with_capacity(pcm.len());
    let mut input=[[0.0f32;BLOCK];2];let mut result=[[0.0f32;BLOCK];2];
    let total=pcm.len()+delay;
    for start in (0..total).step_by(BLOCK){
        let count=(total-start).min(BLOCK);
        if requests.restart.load(Ordering::Acquire){return Err("Plugin requested an unsupported restart".into());}
        if requests.callback.swap(false,Ordering::AcqRel){if let Some(f)=raw.on_main_thread{f(p);}}
        for ch in 0..2{input[ch].fill(0.);result[ch].fill(0.);for j in 0..count{if let Some(x)=pcm.get(start+j){input[ch][j]=x[ch]as f32/32768.;}}}
        let mut input_ptrs=[input[0].as_mut_ptr(),input[1].as_mut_ptr()];
        let mut output_ptrs=[result[0].as_mut_ptr(),result[1].as_mut_ptr()];
        let input_buffer=clap_audio_buffer{data32:input_ptrs.as_mut_ptr(),data64:ptr::null_mut(),channel_count:2,latency:0,constant_mask:0};
        let mut output_buffer=clap_audio_buffer{data32:output_ptrs.as_mut_ptr(),data64:ptr::null_mut(),channel_count:2,latency:0,constant_mask:0};
        parameter_events.clear();if start==0{parameter_events.extend_from_slice(&initial);}
        append_automation(&mut parameter_events,&scheduled,&mut cursor,start as u64,count);
        events.ctx=(&mut parameter_events as *mut Vec<clap_event_param_value>).cast();
        let block=clap_process{steady_time:start as i64,frames_count:count as u32,transport:ptr::null(),
            audio_inputs:&input_buffer,audio_outputs:&mut output_buffer,audio_inputs_count:1,audio_outputs_count:1,in_events:&events,out_events:&out_events};
        let status=run(p,&block);
        if status==CLAP_PROCESS_ERROR{return Err("Plugin processing failed".into());}
        for j in 0..count{if start+j<delay{continue;}let dry=pcm[start+j-delay];let mut frame=[0i16;2];for ch in 0..2{
            let k=if output_buffer.constant_mask&(1u64<<ch)!=0{0}else{j};
            let v=result[ch][k];if !v.is_finite(){return Err("Plugin emitted non-finite audio".into());}
            let mixed=v*wet+dry[ch]as f32/32768.*(1.-wet);frame[ch]=(mixed.clamp(-1.,32767./32768.)*32768.).round()as i16;
        }output.push(frame);}
    }
    if requests.restart.load(Ordering::Acquire){return Err("Plugin requested an unsupported restart".into());}
    if latency(p)?!=delay{return Err("Plugin latency changed during render".into());}
    raw.stop_processing.unwrap()(p);instance.started=false;
    raw.deactivate.unwrap()(p);instance.active=false;
    let state=if capture_state{save_state(p)?}else{None};
    drop(instance);Ok((output,state))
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

/// A bounded one-bar instrument render request. No executable path is serialized.
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct InstrumentRequest{pub pattern:super::Pattern,pub bpm:u16,pub swing:f32}
impl InstrumentRequest{
    fn schedule(&self)->Result<(usize,Vec<(usize,clap_event_note)>),String>{
        use super::{STEPS,PITCHES,LOW_NOTE,ROOT_ROW,RATE};
        if !self.pattern.validate()||!(40..=240).contains(&self.bpm)||!self.swing.is_finite()||!(0.0..=0.45).contains(&self.swing){return Err("Invalid instrument pattern or tempo".into());}
        let step_frames=RATE as f64*60./self.bpm as f64/4.;
        let boundary=|step:usize|((step as f64+if step%2==1{self.swing as f64}else{0.})*step_frames).round()as usize;
        let mut notes=Vec::new();let mut id=0i32;
        for s in 0..STEPS{for row in 0..PITCHES{
            if !self.pattern.notes[row][s]&&!(row==ROOT_ROW&&self.pattern.steps[s]){continue;}
            let length=self.pattern.lengths[row][s].max(1)as usize;
            let end=(s+length).min(STEPS);
            let vel=self.pattern.velocities[row][s];let velocity=if vel==0{100.}else{vel as f64}/127.;
            // End at least one sample before the next boundary; the final note-off
            // must be delivered inside the rendered bar.
            let start=boundary(s);let stop=boundary(end).saturating_sub(1).max(start+1);
            for (frame,kind,v) in [(start,CLAP_EVENT_NOTE_ON,velocity),(stop,CLAP_EVENT_NOTE_OFF,0.)]{
                notes.push((frame,clap_event_note{header:clap_event_header{size:std::mem::size_of::<clap_event_note>()as u32,time:0,space_id:CLAP_CORE_EVENT_SPACE_ID,type_:kind,flags:0},note_id:id,port_index:0,channel:0,key:(LOW_NOTE as usize+row)as i16,velocity:v}));
            }id+=1;
        }}
        if notes.is_empty(){return Err("Selected pattern has no notes".into());}
        notes.sort_by_key(|(frame,n)|(*frame,n.header.type_==CLAP_EVENT_NOTE_ON));
        Ok((boundary(STEPS),notes))
    }
}
unsafe extern "C" fn note_count(list:*const clap_input_events)->u32{((*list).ctx as *const Vec<clap_event_note>).as_ref().map_or(0,|x|x.len()as u32)}
unsafe extern "C" fn note_get(list:*const clap_input_events,i:u32)->*const clap_event_header{((*list).ctx as *const Vec<clap_event_note>).as_ref().and_then(|v|v.get(i as usize)).map_or(ptr::null(),|x|&x.header)}
unsafe fn validate_instrument(p:*const clap_plugin)->Result<(u32,bool),String>{
    let ext=(*p).get_extension.ok_or("Missing plugin extension API")?;
    let audio=(ext(p,b"clap.audio-ports\0".as_ptr().cast())as *const clap_plugin_audio_ports).as_ref().ok_or("Missing audio ports")?;
    let count=audio.count.ok_or("Missing port count")?;
    if count(p,true)!=0||count(p,false)!=1{return Err("Instrument must have no audio inputs and one mono or stereo output".into());}
    let mut info:clap_audio_port_info=std::mem::zeroed();
    if !audio.get.ok_or("Missing port info")?(p,0,false,&mut info)||!(1..=2).contains(&info.channel_count){return Err("Instrument output must be mono or stereo".into());}
    let notes=(ext(p,b"clap.note-ports\0".as_ptr().cast())as *const clap_plugin_note_ports).as_ref().ok_or("Missing note ports")?;
    if notes.count.ok_or("Missing note count")?(p,true)==0{return Err("No instrument note input".into());}
    let mut note:clap_note_port_info=std::mem::zeroed();
    if !notes.get.ok_or("Missing note port info")?(p,0,true,&mut note)||note.supported_dialects&(CLAP_NOTE_DIALECT_CLAP|CLAP_NOTE_DIALECT_MIDI)==0{return Err("First note port must accept CLAP or MIDI 1.0 note events".into());}
    let midi=note.supported_dialects&CLAP_NOTE_DIALECT_MIDI!=0&&(note.preferred_dialect==CLAP_NOTE_DIALECT_MIDI||note.supported_dialects&CLAP_NOTE_DIALECT_CLAP==0);Ok((info.channel_count,midi))
}
// Convert the existing bounded note stream to the plugin's declared dialect.
// Preserve sample offsets, note-off ordering and MIDI velocity.
fn midi_notes(notes:&[clap_event_note],out:&mut Vec<clap_event_midi>){
    out.clear();out.extend(notes.iter().map(|n|clap_event_midi{
        header:clap_event_header{size:std::mem::size_of::<clap_event_midi>()as u32,time:n.header.time,space_id:CLAP_CORE_EVENT_SPACE_ID,type_:CLAP_EVENT_MIDI,flags:0},
        port_index:0,data:[if n.header.type_==CLAP_EVENT_NOTE_OFF{0x80}else{0x90},n.key as u8,(n.velocity*127.).round().clamp(0.,127.)as u8]
    }));
}
/// # Safety
/// Native code must be explicitly trusted. Run only in a worker process.
/// Renders a single pattern, with default instrument settings and fixed latency
/// compensation. Output is exactly one bar; release tails beyond it are truncated.
pub unsafe fn render_instrument(path:&Path,index:u32,request:&InstrumentRequest)->Result<Vec<[i16;2]>,String>{
    let (frames,schedule)=request.schedule()?;
    let entry=Entry::open(path)?;let factory=entry.factory()?;
    let descriptor=list(factory)?.into_iter().find(|d|d.index==index).ok_or("Plugin index unavailable")?;
    let mut requests=Requests{restart:AtomicBool::new(false),callback:AtomicBool::new(false)};
    let host=host_for(&mut requests);let mut instance=instance_for(factory,&host,&descriptor.id)?;
    let p=instance.raw;let raw=&*p;let (channels,use_midi)=validate_instrument(p)?;
    if raw.deactivate.is_none()||raw.stop_processing.is_none(){return Err("Incomplete instrument lifecycle".into());}
    if !raw.activate.ok_or("Missing activation")?(p,super::RATE as f64,1,BLOCK as u32){return Err("Instrument activation failed".into());}instance.active=true;
    let delay=latency(p)?;
    if !raw.start_processing.ok_or("Missing start callback")?(p){return Err("Instrument start failed".into());}instance.started=true;
    let run=raw.process.ok_or("Missing process callback")?;
    let mut output=Vec::with_capacity(frames);let mut next=0;let mut events=Vec::<clap_event_note>::with_capacity(schedule.len());let mut midi=Vec::with_capacity(schedule.len());let mut headers=Vec::<*const clap_event_header>::with_capacity(schedule.len());
    let mut buffer=[[0.0f32;BLOCK];2];
    let out_events=clap_output_events{ctx:ptr::null_mut(),try_push:Some(event_push)};
    for start in (0..frames+delay).step_by(BLOCK){
        if requests.restart.load(Ordering::Acquire){return Err("Instrument requested restart".into());}
        if requests.callback.swap(false,Ordering::AcqRel){if let Some(f)=raw.on_main_thread{f(p);}}
        let count=(frames+delay-start).min(BLOCK);events.clear();
        while next<schedule.len()&&schedule[next].0<start+count{let (at,mut event)=schedule[next];event.header.time=(at-start)as u32;events.push(event);next+=1;}
        headers.clear();if use_midi{midi_notes(&events,&mut midi);headers.extend(midi.iter().map(|e|&e.header as *const _));}else{headers.extend(events.iter().map(|e|&e.header as *const _));}
        let input_events=clap_input_events{ctx:(&mut headers as *mut Vec<*const clap_event_header>).cast(),size:Some(mixed_count),get:Some(mixed_get)};
        for ch in &mut buffer{ch.fill(0.);}
        let mut pointers=[buffer[0].as_mut_ptr(),buffer[1].as_mut_ptr()];
        let mut out=clap_audio_buffer{data32:pointers.as_mut_ptr(),data64:ptr::null_mut(),channel_count:channels,latency:0,constant_mask:0};
        let block=clap_process{steady_time:start as i64,frames_count:count as u32,transport:ptr::null(),audio_inputs:ptr::null(),audio_outputs:&mut out,audio_inputs_count:0,audio_outputs_count:1,in_events:&input_events,out_events:&out_events};
        if run(p,&block)==CLAP_PROCESS_ERROR{return Err("Instrument processing failed".into());}
        for j in 0..count{if start+j<delay{continue;}let mut frame=[0i16;2];for ch in 0..2{let source=ch.min(channels as usize-1);let k=if out.constant_mask&(1u64<<source)!=0{0}else{j};let v=buffer[source][k];if !v.is_finite(){return Err("Instrument emitted non-finite output".into());}frame[ch]=(v.clamp(-1.,32767./32768.)*32768.).round()as i16;}output.push(frame);}
    }
    if requests.restart.load(Ordering::Acquire)||latency(p)?!=delay{return Err("Instrument requested reconfiguration".into());}
    drop(instance);Ok(output)
}
#[cfg(test)]mod instrument_tests{use super::*;
#[test]fn swing_schedule_and_velocity(){let mut p=super::super::Pattern::default();p.notes[0][1]=true;p.lengths[0][1]=2;p.velocities[0][1]=64;let r=InstrumentRequest{pattern:p,bpm:120,swing:0.2};let(n,e)=r.schedule().unwrap();assert_eq!(n,88200);assert_eq!(e.len(),2);assert_eq!(e[0].0,6615);assert_eq!(e[1].0,17639);assert!((e[0].1.velocity-64./127.).abs()<1e-10);assert_eq!(e[0].1.key,super::super::LOW_NOTE as i16);}
}

/// Fixed-size float stereo protocol for the live master worker. The parent
/// owns deadlines and can terminate the worker. No file paths in the protocol.
pub const STREAM_BLOCK:usize=BLOCK;
pub type StreamBlock=[[f32;2];STREAM_BLOCK];
pub fn read_block(r:&mut impl std::io::Read)->std::io::Result<Option<StreamBlock>>{
    let mut bytes=[0u8;BLOCK*8];match r.read(&mut bytes[..1])?{0=>return Ok(None),_=>{}}
    r.read_exact(&mut bytes[1..])?;
    let mut out=[[0.;2];BLOCK];for(i,b)in bytes.chunks_exact(8).enumerate(){out[i]=[f32::from_le_bytes(b[..4].try_into().unwrap()),f32::from_le_bytes(b[4..].try_into().unwrap())];}
    Ok(Some(out))
}
pub fn write_block(w:&mut impl std::io::Write,b:&StreamBlock)->std::io::Result<()>{
    let mut bytes=[0u8;BLOCK*8];for(i,x)in b.iter().enumerate(){bytes[i*8..i*8+4].copy_from_slice(&x[0].to_le_bytes());bytes[i*8+4..i*8+8].copy_from_slice(&x[1].to_le_bytes());}
    w.write_all(&bytes)?;w.flush()
}
/// # Safety
/// This executes explicitly trusted native code; invoke only in a worker.
/// Default-parameter stereo effect, persistent instance, fixed block size.
/// A changing latency or restart ends the worker and triggers dry fallback.
pub unsafe fn stream_effect(path:&Path,index:u32,reader:&mut impl std::io::Read,writer:&mut impl std::io::Write)->Result<(),String>{
    stream_effect_settings(path,index,None,reader,writer)
}
/// # Safety
/// Execute explicitly trusted native code in a worker process only.
pub unsafe fn stream_effect_settings(path:&Path,index:u32,settings:Option<&Settings>,reader:&mut impl std::io::Read,writer:&mut impl std::io::Write)->Result<(),String>{
    effect_blocks(path,index,settings,|delay,previous|{
        if let Some(block)=previous{write_block(writer,block).map_err(|e|e.to_string())?;}
        else{writer.write_all(b"RGM1").and_then(|_|writer.write_all(&(delay as u32).to_le_bytes())).and_then(|_|writer.flush()).map_err(|e|e.to_string())?;}
        read_block(reader).map_err(|e|e.to_string())
    })
}
// Single persistent float DSP path shared by live playback and master export.
unsafe fn effect_blocks(path:&Path,index:u32,settings:Option<&Settings>,mut next:impl FnMut(usize,Option<&StreamBlock>)->Result<Option<StreamBlock>,String>)->Result<(),String>{
    let entry=Entry::open(path)?;let factory=entry.factory()?;
    let d=list(factory)?.into_iter().find(|d|d.index==index).ok_or("Plugin index unavailable")?;
    let mut requests=Requests{restart:AtomicBool::new(false),callback:AtomicBool::new(false)};
    let host=host_for(&mut requests);let mut instance=instance_for(factory,&host,&d.id)?;
    let p=instance.raw;let raw=&*p;
    let mut parameter_events=Vec::new();
    if let Some(s)=settings{s.validate_clap()?;if s.plugin_id!=d.id{return Err("Preset belongs to another plugin".into());}if let Some(state)=&s.native_state{load_state(p,state)?;}
        let info=parameter_info(p)?;for &(id,v) in &s.values{let (meta,cookie)=info.iter().find(|(x,_)|x.id==id).ok_or("Unknown parameter")?;
            if v<meta.min||v>meta.max||(meta.stepped&&v.fract()!=0.){return Err("Parameter out of range".into());}
            parameter_events.push(clap_event_param_value{header:clap_event_header{size:std::mem::size_of::<clap_event_param_value>()as u32,time:0,space_id:CLAP_CORE_EVENT_SPACE_ID,type_:CLAP_EVENT_PARAM_VALUE,flags:0},param_id:id,cookie:*cookie,note_id:-1,port_index:-1,channel:-1,key:-1,value:v});}}
    let scheduled=automation_events(p,settings)?;let mut cursor=0;
    let initial=parameter_events;let mut parameter_events=Vec::with_capacity(initial.len()+scheduled.len());
    validate_ports(p)?;
    if raw.deactivate.is_none()||raw.stop_processing.is_none(){return Err("Incomplete lifecycle".into());}
    if !raw.activate.ok_or("Missing activation")?(p,super::RATE as f64,1,BLOCK as u32){return Err("Activation failed".into());}instance.active=true;
    let delay=latency(p)?;
    if !raw.start_processing.ok_or("Missing start callback")?(p){return Err("Start failed".into());}instance.started=true;
    let run=raw.process.ok_or("Missing process callback")?;
    let mut events=clap_input_events{ctx:ptr::null_mut(),size:Some(event_count),get:Some(event_get)};
    let out_events=clap_output_events{ctx:ptr::null_mut(),try_push:Some(event_push)};
    let mut input=[[0.;BLOCK];2];let mut result=[[0.;BLOCK];2];let mut time=0i64;
    let mut pending=next(delay,None)?;
    while let Some(block)=pending.take(){
        parameter_events.clear();if time==0{parameter_events.extend_from_slice(&initial);}
        append_automation(&mut parameter_events,&scheduled,&mut cursor,time as u64,BLOCK);
        events.ctx=(&mut parameter_events as *mut Vec<clap_event_param_value>).cast();
        if requests.restart.load(Ordering::Acquire){return Err("Plugin requested restart".into());}
        if requests.callback.swap(false,Ordering::AcqRel){if let Some(f)=raw.on_main_thread{f(p);}}
        for ch in 0..2{result[ch].fill(0.);for i in 0..BLOCK{let v=block[i][ch];if !v.is_finite(){return Err("Invalid input".into());}input[ch][i]=v.clamp(-1.,1.);}}
        let mut a=[input[0].as_mut_ptr(),input[1].as_mut_ptr()];let mut b=[result[0].as_mut_ptr(),result[1].as_mut_ptr()];
        let ib=clap_audio_buffer{data32:a.as_mut_ptr(),data64:ptr::null_mut(),channel_count:2,latency:0,constant_mask:0};
        let mut ob=clap_audio_buffer{data32:b.as_mut_ptr(),data64:ptr::null_mut(),channel_count:2,latency:0,constant_mask:0};
        let q=clap_process{steady_time:time,frames_count:BLOCK as u32,transport:ptr::null(),audio_inputs:&ib,audio_outputs:&mut ob,audio_inputs_count:1,audio_outputs_count:1,in_events:&events,out_events:&out_events};
        if run(p,&q)==CLAP_PROCESS_ERROR||requests.restart.load(Ordering::Acquire)||latency(p)?!=delay{return Err("Plugin processing/reconfiguration failed".into());}
        let mut out=[[0.;2];BLOCK];for ch in 0..2{for i in 0..BLOCK{let v=result[ch][if ob.constant_mask&(1u64<<ch)!=0{0}else{i}];if !v.is_finite(){return Err("Non-finite plugin output".into());}out[i][ch]=v.clamp(-1.,1.);}}
        time=time.saturating_add(BLOCK as i64);pending=next(delay,Some(&out))?;
    }
    drop(instance);Ok(())
}

/// Render a whole project through the same persistent master effect as live
/// playback. No real-time deadline: process as fast as the worker permits.
/// Preserve the original song duration and compensate fixed plugin latency.
/// # Safety
/// The native plugin must be trusted and this must run in a worker process.
pub unsafe fn export_master(path:&Path,index:u32,project:&super::Project,mode:super::Mode,output:&Path,settings:Option<&Settings>)->Result<(),String>{
    project.validate()?;
    let mut p=project.clone();p.metronome=false;
    let mut engine=super::LiveSequencer::new(p,mode,false)?;
    let dir=output.parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or_else(||Path::new("."));
    let mut tmp=tempfile::NamedTempFile::new_in(dir).map_err(|e|e.to_string())?;
    let wet=settings.map_or(1.,|s|s.wet)as f32;
    let mut dry=std::collections::VecDeque::<[f32;2]>::with_capacity(MAX_LATENCY+BLOCK*2);
    let mut ended=false;let mut actual=0usize;let mut submitted=0usize;let mut processed=0usize;let mut written=0usize;
    {
        let mut wav=hound::WavWriter::new(std::io::BufWriter::new(tmp.as_file_mut()),hound::WavSpec{channels:2,sample_rate:super::RATE,bits_per_sample:16,sample_format: hound::SampleFormat::Int}).map_err(|e|e.to_string())?;
        effect_blocks(path,index,settings,|delay,previous|{
            if let Some(block)=previous{
                for &frame in block{
                    if processed>=delay&&processed-delay<actual{
                        let src=dry.pop_front().ok_or("Dry alignment underflow")?;
                        for ch in 0..2{let v=frame[ch]*wet+src[ch]*(1.-wet);if !v.is_finite(){return Err("Invalid output sample".into());}
                            wav.write_sample((v.clamp(-1.,1.)*i16::MAX as f32).round()as i16).map_err(|e|e.to_string())?;}
                        written+=1;
                    }processed+=1;
                }
            }
            if ended&&submitted>=actual+delay{return Ok(None);}
            let mut block=[[0.;2];BLOCK];let mut real=0;
            if !ended{for frame in &mut block{match engine.next_frame(){Some(x)=>{if x.iter().any(|v|!v.is_finite()){return Err("Invalid engine sample".into());}*frame=x;dry.push_back(x);actual+=1;real+=1;},None=>{ended=true;break;}}}}
            if ended&&real==0&&submitted>=actual+delay{return Ok(None);}
            submitted+=BLOCK;Ok(Some(block))
        })?;
        if written!=actual||!dry.is_empty(){return Err("Master output duration mismatch".into());}
        wav.finalize().map_err(|e|e.to_string())?;
    }
    tmp.as_file().sync_all().map_err(|e|e.to_string())?;tmp.persist(output).map_err(|e|e.to_string())?;Ok(())
}

/// Offline channel insert: preserve channel routing, automation and bus/master
/// processing. The selected post-fader channel uses the same persistent plugin
/// block processor as the live insert. All other channels are delayed equally.
/// # Safety
/// Only invoke trusted native code in a worker process.
pub unsafe fn export_channel(path:&Path,index:u32,project:&super::Project,mode:super::Mode,track:usize,output:&Path,settings:Option<&Settings>)->Result<(),String>{
    if track>=super::TRACKS{return Err("Invalid insert track".into());}
    project.validate()?;
    let mut p=project.clone();p.metronome=false;
    let mut engine=super::LiveSequencer::new(p,mode,false)?;
    let dir=output.parent().filter(|p|!p.as_os_str().is_empty()).unwrap_or_else(||Path::new("."));
    let mut tmp=tempfile::NamedTempFile::new_in(dir).map_err(|e|e.to_string())?;
    let wet=settings.map_or(1.,|s|s.wet)as f32;
    let mut dry=std::collections::VecDeque::<super::MixFrame>::with_capacity(MAX_LATENCY+BLOCK*2);
    let mut ended=false;let mut actual=0usize;let mut submitted=0usize;let mut processed=0usize;let mut written=0usize;
    {
        let mut wav=hound::WavWriter::new(std::io::BufWriter::new(tmp.as_file_mut()),hound::WavSpec{channels:2,sample_rate:super::RATE,bits_per_sample:16,sample_format:hound::SampleFormat::Int}).map_err(|e|e.to_string())?;
        effect_blocks(path,index,settings,|delay,previous|{
            if let Some(block)=previous{
                for &frame in block{
                    if processed>=delay&&processed-delay<actual{
                        let mut src=dry.pop_front().ok_or("Channel alignment underflow")?;
                        for ch in 0..2{src.channels[track][ch]=frame[ch]*wet+src.channels[track][ch]*(1.-wet);}
                        for v in engine.finish_mix(src){if !v.is_finite(){return Err("Invalid output sample".into());}wav.write_sample((v.clamp(-1.,1.)*i16::MAX as f32).round()as i16).map_err(|e|e.to_string())?;}
                        written+=1;
                    }processed+=1;
                }
            }
            if ended&&submitted>=actual+delay{return Ok(None);}
            let mut block=[[0.;2];BLOCK];let mut real=0;
            if !ended{for frame in &mut block{match engine.next_mix_frame(){Some(x)=>{let a=x.channels[track];if a.iter().any(|v|!v.is_finite()){return Err("Invalid channel sample".into());}*frame=a;dry.push_back(x);actual+=1;real+=1;},None=>{ended=true;break;}}}}
            if ended&&real==0&&submitted>=actual+delay{return Ok(None);}
            submitted+=BLOCK;Ok(Some(block))
        })?;
        if written!=actual||!dry.is_empty(){return Err("Channel output duration mismatch".into());}
        wav.finalize().map_err(|e|e.to_string())?;
    }
    tmp.as_file().sync_all().map_err(|e|e.to_string())?;tmp.persist(output).map_err(|e|e.to_string())?;Ok(())
}

/// Explicitly selected session rack; only passed to a trusted export worker,
/// never deserialized from an ordinary project file.
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct RackSpec{pub path:std::path::PathBuf,pub index:u32,pub track:Option<usize>,#[serde(default)]pub vst3:bool,#[serde(default)]pub instrument:bool,pub settings:Option<Settings>}
pub const MAX_INSERTS:usize=4;

/// Portable project metadata. Executable paths and descriptor indices are
/// deliberately absent: a user must select a library and resolve its stable
/// plugin identity in the current session before any code or state is loaded.
#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedInsert{
    pub track:Option<usize>,pub instrument:bool,#[serde(default)]pub vst3:bool,pub name:String,
    pub settings:Settings,#[serde(default)]pub bypass:bool,
}
pub fn validate_saved_rack(rack:&[SavedInsert])->Result<(),String>{
    if rack.len()>MAX_INSERTS{return Err("Maximum four saved native inserts".into());}
    let mut seen=std::collections::HashSet::new();
    for item in rack{
        if item.name.is_empty()||item.name.len()>4096||item.settings.plugin_id.is_empty()||
           item.track.is_some_and(|t|t>=super::TRACKS)||!seen.insert(item.track)||
           (item.instrument&&(item.track.is_none()||item.settings.wet!=1.)){
            return Err("Invalid saved native insert".into());
        }
        if item.vst3{super::vst3_effect::validate_settings(&item.settings,item.instrument)?;}else{item.settings.validate_clap()?;}
    }Ok(())
}
/// Resolve stable descriptor ID, never a serialized library path or index.
/// Refuse ambiguous IDs rather than guess.
pub fn resolve_saved_insert<'a>(item:&SavedInsert,descriptors:&'a[Descriptor])->Result<&'a Descriptor,String>{
    let mut matching=descriptors.iter().filter(|d|d.id==item.settings.plugin_id);
    let first=matching.next().ok_or("Selected library does not contain the required plugin ID")?;
    if matching.next().is_some(){return Err("Duplicate plugin ID in selected library".into());}
    // Some external CLAP binaries report the same ID for different products.
    // Require the saved display name as an additional relink guard; renamed
    // plugins must be explicitly added again instead of loading old state.
    if first.name!=item.name{return Err("Plugin ID matched but name differs; add the plugin explicitly instead of relinking".into());}Ok(first)
}
pub fn validate_rack(rack:&[RackSpec])->Result<(),String>{
    if rack.len()>MAX_INSERTS{return Err("Maximum four native inserts".into());}
    let mut seen=std::collections::HashSet::new();
    for x in rack{if (x.instrument&&(x.track.is_none()||x.settings.as_ref().is_some_and(|s|s.wet!=1.)))||x.track.is_some_and(|i|i>=super::TRACKS)||!seen.insert(x.track){return Err("Invalid or duplicate insert target".into());}if let Some(s)=&x.settings{if x.vst3{s.validate()?;}else{s.validate_clap()?;}}if x.vst3{super::vst3_effect::validate_settings(x.settings.as_ref().ok_or("Missing VST3 identity")?,x.instrument)?;}}
    Ok(())
}
// Aligned float stream used for each offline pass. Memory scales with latency,
// not song duration. Each pass must produce exactly as many frames as its source.
unsafe fn aligned_stream(spec:&RackSpec,mut source:impl FnMut()->Result<Option<[f32;2]>,String>,mut sink:impl FnMut([f32;2])->Result<(),String>)->Result<(),String>{
    let wet=spec.settings.as_ref().map_or(1.,|s|s.wet)as f32;
    let mut dry=std::collections::VecDeque::with_capacity(MAX_LATENCY+BLOCK*2);
    let(mut ended,mut actual,mut submitted,mut processed,mut written)=(false,0usize,0usize,0usize,0usize);
    let mut next=|delay:usize,previous:Option<&StreamBlock>|->Result<Option<StreamBlock>,String>{
        if let Some(block)=previous{for &frame in block{
            if processed>=delay&&processed-delay<actual{
                let src:[f32;2]=dry.pop_front().ok_or("Rack dry alignment underflow")?;
                let mixed=std::array::from_fn(|ch|frame[ch]*wet+src[ch]*(1.-wet));
                if mixed.iter().any(|v|!v.is_finite()){return Err("Non-finite rack output".into());}
                sink(mixed)?;written+=1;
            }processed+=1;
        }}
        if ended&&submitted>=actual+delay{return Ok(None);}
        let mut block=[[0.;2];BLOCK];let mut real=0;
        if !ended{for frame in &mut block{match source()?{
            Some(x)=>{if x.iter().any(|v|!v.is_finite()){return Err("Non-finite rack source".into());}*frame=x;dry.push_back(x);actual+=1;real+=1;},
            None=>{ended=true;break;}
        }}}
        if ended&&real==0&&submitted>=actual+delay{return Ok(None);}
        submitted+=BLOCK;Ok(Some(block))
    };
    if spec.vst3{super::vst3_effect::blocks(&spec.path,spec.index as i32,spec.settings.as_ref().ok_or("Missing VST3 settings")?,false,false,|delay,previous|Ok(next(delay,previous)?.map(|b|(b,Vec::new()))))?;}
    else{effect_blocks(&spec.path,spec.index,spec.settings.as_ref(),next)?;}
    if written!=actual||!dry.is_empty(){return Err("Rack output duration mismatch".into());}Ok(())
}
/// # Safety
/// Native libraries must be explicitly trusted. Execute in a separate worker.
/// Render each channel insert to a temporary float stream, replay the
/// deterministic sequencer to combine them through the normal bus/master
/// routing, then process the master. No full-song PCM allocations.
pub unsafe fn export_rack(project:&super::Project,mode:super::Mode,rack:&[RackSpec],output:&Path)->Result<(),String>{
    use std::io::{Read,Write,Seek,SeekFrom};
    validate_rack(rack)?;project.validate()?;
    let mut p=project.clone();p.metronome=false;
    let mut channels=Vec::new();
    for spec in rack.iter().filter(|x|x.track.is_some()){
        let track=spec.track.unwrap();let mut engine=super::LiveSequencer::new(p.clone(),mode,false)?;
        let mut file=tempfile::tempfile().map_err(|e|e.to_string())?;
        {let mut writer=std::io::BufWriter::new(&mut file);
            let mut write=|x:[f32;2]|->Result<(),String>{for v in x{writer.write_all(&v.to_le_bytes()).map_err(|e|e.to_string())?;}Ok(())};
            if spec.instrument{instrument_aligned(spec,&mut engine,track,&mut write)?;}
            else{aligned_stream(spec,||Ok(engine.next_mix_frame().map(|x|x.channels[track])),&mut write)?;}
            writer.flush().map_err(|e|e.to_string())?;}
        file.seek(SeekFrom::Start(0)).map_err(|e|e.to_string())?;
        channels.push((track,std::io::BufReader::new(file)));
    }
    let mut engine=super::LiveSequencer::new(p,mode,false)?;
    let mut source=||->Result<Option<[f32;2]>,String>{
        let Some(mut frame)=engine.next_mix_frame()else{
            for (_,reader)in &mut channels{let mut b=[0];if reader.read(&mut b).map_err(|e|e.to_string())?!=0{return Err("Extra channel frames".into());}}return Ok(None);
        };
        for (track,reader)in &mut channels{let mut b=[0;8];reader.read_exact(&mut b).map_err(|e|e.to_string())?;
            frame.channels[*track]=[f32::from_le_bytes(b[..4].try_into().unwrap()),f32::from_le_bytes(b[4..].try_into().unwrap())];}
        Ok(Some(engine.finish_mix(frame)))
    };
    let dir=output.parent().filter(|x|!x.as_os_str().is_empty()).unwrap_or_else(||Path::new("."));
    let mut tmp=tempfile::NamedTempFile::new_in(dir).map_err(|e|e.to_string())?;
    {let mut wav=hound::WavWriter::new(std::io::BufWriter::new(tmp.as_file_mut()),hound::WavSpec{channels:2,sample_rate:super::RATE,bits_per_sample:16,sample_format:hound::SampleFormat::Int}).map_err(|e|e.to_string())?;
        let mut sink=|frame:[f32;2]|->Result<(),String>{for v in frame{if !v.is_finite(){return Err("Non-finite rack mix".into());}wav.write_sample((v.clamp(-1.,1.)*i16::MAX as f32).round()as i16).map_err(|e|e.to_string())?;}Ok(())};
        if let Some(master)=rack.iter().find(|x|x.track.is_none()){aligned_stream(master,&mut source,&mut sink)?;}else{while let Some(x)=source()?{sink(x)?;}}
        wav.finalize().map_err(|e|e.to_string())?;
    }
    tmp.as_file().sync_all().map_err(|e|e.to_string())?;tmp.persist(output).map_err(|e|e.to_string())?;Ok(())
}

pub fn read_rack(path:&Path)->Result<Vec<RackSpec>,String>{use std::io::Read;let mut data=Vec::new();
    std::fs::File::open(path).map_err(|e|e.to_string())?.take(8*1024*1024+1).read_to_end(&mut data).map_err(|e|e.to_string())?;
    if data.len()>8*1024*1024{return Err("Rack request too large".into());}
    let rack:Vec<RackSpec>=serde_json::from_slice(&data).map_err(|e|e.to_string())?;validate_rack(&rack)?;Ok(rack)
}

/// Live note protocol: sorted sample offsets, MIDI key, velocity (0 = off).
/// Fixed-size packet storage bounds callback work and memory.
pub const MAX_NOTE_EVENTS:usize=512;
#[derive(Clone,Copy,Debug,Default)]
pub struct NoteEvent{pub time:u16,pub key:u8,pub velocity:u8}
pub fn write_note_block(w:&mut impl std::io::Write,events:&[NoteEvent])->std::io::Result<()>{
    if events.len()>MAX_NOTE_EVENTS{return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput,"Too many note events"));}
    w.write_all(&(events.len()as u16).to_le_bytes())?;
    let mut bytes=[0u8;MAX_NOTE_EVENTS*4];
    for (i,e) in events.iter().enumerate(){bytes[i*4..i*4+2].copy_from_slice(&e.time.to_le_bytes());bytes[i*4+2]=e.key;bytes[i*4+3]=e.velocity;}
    w.write_all(&bytes[..events.len()*4])?;w.flush()
}
pub fn read_note_block(r:&mut impl std::io::Read,events:&mut Vec<clap_event_note>)->Result<bool,String>{
    let mut header=[0;2];if r.read(&mut header[..1]).map_err(|e|e.to_string())?==0{return Ok(false);}
    r.read_exact(&mut header[1..]).map_err(|e|e.to_string())?;
    let n=u16::from_le_bytes(header)as usize;if n>MAX_NOTE_EVENTS{return Err("Too many note events".into());}
    let mut bytes=[0u8;MAX_NOTE_EVENTS*4];r.read_exact(&mut bytes[..n*4]).map_err(|e|e.to_string())?;
    events.clear();let mut previous=0u16;
    for x in bytes[..n*4].chunks_exact(4){let time=u16::from_le_bytes([x[0],x[1]]);let key=x[2];let velocity=x[3];
        if time<previous||time as usize>=BLOCK||key>127||velocity>127{return Err("Invalid live note event".into());}previous=time;
        events.push(clap_event_note{header:clap_event_header{size:std::mem::size_of::<clap_event_note>()as u32,time:time as u32,space_id:CLAP_CORE_EVENT_SPACE_ID,type_:if velocity==0{CLAP_EVENT_NOTE_OFF}else{CLAP_EVENT_NOTE_ON},flags:0},note_id:key as i32,port_index:0,channel:0,key:key as i16,velocity:velocity as f64/127.});
    }Ok(true)
}
/// # Safety
/// Trusted native worker only; persistent stereo instrument, default state.
pub unsafe fn stream_instrument(path:&Path,index:u32,reader:&mut impl std::io::Read,writer:&mut impl std::io::Write)->Result<(),String>{
    stream_instrument_settings(path,index,None,reader,writer)
}
/// # Safety
/// Trusted native library only, inside the isolated worker.
pub unsafe fn stream_instrument_settings(path:&Path,index:u32,settings:Option<&Settings>,reader:&mut impl std::io::Read,writer:&mut impl std::io::Write)->Result<(),String>{
    instrument_blocks(path,index,settings,|delay,previous,events|{
        if let Some(block)=previous{write_block(writer,block).map_err(|e|e.to_string())?;}
        else{writer.write_all(b"RGM1").and_then(|_|writer.write_all(&(delay as u32).to_le_bytes())).and_then(|_|writer.flush()).map_err(|e|e.to_string())?;}
        read_note_block(reader,events)
    })
}
unsafe fn instrument_blocks(path:&Path,index:u32,settings:Option<&Settings>,mut next:impl FnMut(usize,Option<&StreamBlock>,&mut Vec<clap_event_note>)->Result<bool,String>)->Result<(),String>{
    let entry=Entry::open(path)?;let factory=entry.factory()?;
    let d=list(factory)?.into_iter().find(|d|d.index==index).ok_or("Plugin index unavailable")?;
    let mut requests=Requests{restart:AtomicBool::new(false),callback:AtomicBool::new(false)};
    let host=host_for(&mut requests);let mut instance=instance_for(factory,&host,&d.id)?;
    let p=instance.raw;let raw=&*p;
    // Parameter flush occurs while inactive, on the plugin's main thread.
    // Native state is restored before parameters and before activation.
    if let Some(s)=settings{
        s.validate_clap()?;if s.plugin_id!=d.id||s.wet!=1.{return Err("Instrument preset identity or wet value mismatch".into());}
        if let Some(state)=&s.native_state{load_state(p,state)?;}
        let info=parameter_info(p)?;let mut values=Vec::new();
        for &(id,v) in &s.values{
            let (meta,cookie)=info.iter().find(|(x,_)|x.id==id).ok_or("Unknown instrument parameter")?;
            if v<meta.min||v>meta.max||(meta.stepped&&v.fract()!=0.){return Err("Instrument parameter out of range".into());}
            values.push(clap_event_param_value{header:clap_event_header{size:std::mem::size_of::<clap_event_param_value>()as u32,time:0,space_id:CLAP_CORE_EVENT_SPACE_ID,type_:CLAP_EVENT_PARAM_VALUE,flags:0},param_id:id,cookie:*cookie,note_id:-1,port_index:-1,channel:-1,key:-1,value:v});
        }
        if !values.is_empty(){
            let ext=raw.get_extension.ok_or("Missing extension API")?;
            let params=(ext(p,b"clap.params\0".as_ptr().cast())as *const clap_plugin_params).as_ref().ok_or("Missing instrument parameters")?;
            let input=clap_input_events{ctx:(&mut values as *mut Vec<clap_event_param_value>).cast(),size:Some(event_count),get:Some(event_get)};
            let output=clap_output_events{ctx:ptr::null_mut(),try_push:Some(event_push)};
            params.flush.ok_or("Instrument lacks parameter flush")?(p,&input,&output);
        }
    }
    let scheduled=automation_events(p,settings)?;let mut cursor=0;
    let mut params=Vec::with_capacity(scheduled.len());let mut headers=Vec::<*const clap_event_header>::with_capacity(MAX_NOTE_EVENTS+scheduled.len());
    let (channels,use_midi)=validate_instrument(p)?;let mut midi=Vec::with_capacity(MAX_NOTE_EVENTS);
    if raw.deactivate.is_none()||raw.stop_processing.is_none(){return Err("Incomplete lifecycle".into());}
    if !raw.activate.ok_or("Missing activation")?(p,super::RATE as f64,1,BLOCK as u32){return Err("Instrument activation failed".into());}instance.active=true;
    let delay=latency(p)?;
    if !raw.start_processing.ok_or("Missing start")?(p){return Err("Instrument start failed".into());}instance.started=true;
    let run=raw.process.ok_or("Missing process")?;
    let mut events=Vec::with_capacity(MAX_NOTE_EVENTS);let mut time=0i64;let mut buffer=[[0.;BLOCK];2];
    let out_events=clap_output_events{ctx:ptr::null_mut(),try_push:Some(event_push)};
    let mut pending=next(delay,None,&mut events)?;
    while pending{
        if requests.restart.load(Ordering::Acquire){return Err("Instrument requested restart".into());}
        if requests.callback.swap(false,Ordering::AcqRel){if let Some(f)=raw.on_main_thread{f(p);}}
        params.clear();append_automation(&mut params,&scheduled,&mut cursor,time as u64,BLOCK);
        headers.clear();headers.extend(params.iter().map(|e|&e.header as *const _));if use_midi{midi_notes(&events,&mut midi);headers.extend(midi.iter().map(|e|&e.header as *const _));}else{headers.extend(events.iter().map(|e|&e.header as *const _));}
        headers.sort_by_key(|&h|(*h).time);
        let input_events=clap_input_events{ctx:(&mut headers as *mut Vec<*const clap_event_header>).cast(),size:Some(mixed_count),get:Some(mixed_get)};
        for ch in &mut buffer{ch.fill(0.);}
        let mut ptrs=[buffer[0].as_mut_ptr(),buffer[1].as_mut_ptr()];
        let mut out=clap_audio_buffer{data32:ptrs.as_mut_ptr(),data64:ptr::null_mut(),channel_count:channels,latency:0,constant_mask:0};
        let q=clap_process{steady_time:time,frames_count:BLOCK as u32,transport:ptr::null(),audio_inputs:ptr::null(),audio_outputs:&mut out,audio_inputs_count:0,audio_outputs_count:1,in_events:&input_events,out_events:&out_events};
        if run(p,&q)==CLAP_PROCESS_ERROR||requests.restart.load(Ordering::Acquire)||latency(p)?!=delay{return Err("Instrument reconfiguration or processing failed".into());}
        let mut block=[[0.;2];BLOCK];
        for ch in 0..2{let source=ch.min(channels as usize-1);for i in 0..BLOCK{let v=buffer[source][if out.constant_mask&(1u64<<source)!=0{0}else{i}];if !v.is_finite(){return Err("Invalid instrument audio".into());}block[i][ch]=v.clamp(-1.,1.);}}
        time=time.saturating_add(BLOCK as i64);events.clear();pending=next(delay,Some(&block),&mut events)?;
    }
    drop(instance);Ok(())
}

// Render a native instrument over the complete deterministic song timeline,
// retaining exact duration and post-fader gains, then feed the same bus mixer.
unsafe fn instrument_aligned(spec:&RackSpec,engine:&mut super::LiveSequencer,track:usize,mut sink:impl FnMut([f32;2])->Result<(),String>)->Result<(),String>{
    engine.set_native_track(Some(track))?;
    let mut gains=std::collections::VecDeque::<[f32;2]>::with_capacity(MAX_LATENCY+BLOCK*2);
    let mut previous_keys=[0u8;128];let(mut ended,mut actual,mut submitted,mut processed,mut written)=(false,0usize,0usize,0usize,0usize);
    let mut next=|delay:usize,previous:Option<&StreamBlock>,events:&mut Vec<clap_event_note>|->Result<bool,String>{
        if let Some(block)=previous{for &frame in block{
            if processed>=delay&&processed-delay<actual{
                let gain=gains.pop_front().ok_or("Instrument gain alignment underflow")?;
                sink([frame[0]*gain[0],frame[1]*gain[1]])?;written+=1;
            }processed+=1;
        }}
        if ended&&submitted>=actual+delay{return Ok(false);}
        let mut real=0;
        for i in 0..BLOCK{
            let notes=if !ended{match engine.next_mix_frame(){
                Some(f)=>{gains.push_back(f.channel_gain[track]);actual+=1;real+=1;engine.native_notes_for(track)},
                None=>{ended=true;[0;128]}
            }}else{[0;128]};
            for(key,&v)in notes.iter().enumerate(){let old=previous_keys[key];if v!=old{
                for velocity in [if old!=0{Some(0)}else{None},if v!=0{Some(v)}else{None}].into_iter().flatten(){
                    if events.len()==MAX_NOTE_EVENTS{return Err("Native instrument event budget exceeded".into());}
                    events.push(clap_event_note{header:clap_event_header{size:std::mem::size_of::<clap_event_note>()as u32,time:i as u32,space_id:CLAP_CORE_EVENT_SPACE_ID,type_:if velocity==0{CLAP_EVENT_NOTE_OFF}else{CLAP_EVENT_NOTE_ON},flags:0},note_id:key as i32,port_index:0,channel:0,key:key as i16,velocity:velocity as f64/127.});
                }previous_keys[key]=v;
            }}
        }
        if ended&&real==0&&submitted>=actual+delay{return Ok(false);}
        submitted+=BLOCK;Ok(true)
    };
    if spec.vst3{let mut events=Vec::with_capacity(MAX_NOTE_EVENTS);super::vst3_effect::blocks(&spec.path,spec.index as i32,spec.settings.as_ref().ok_or("Missing VST3 settings")?,true,false,|delay,previous|{events.clear();if !next(delay,previous,&mut events)?{return Ok(None);}Ok(Some(([[0.;2];BLOCK],events.iter().map(|e|NoteEvent{time:e.header.time as u16,key:e.key as u8,velocity:(e.velocity*127.).round()as u8}).collect())))})?;}
    else{instrument_blocks(&spec.path,spec.index,spec.settings.as_ref(),next)?;}
    if written!=actual||!gains.is_empty(){return Err("Instrument render duration mismatch".into());}Ok(())
}

/// # Safety
/// Trusted native rack only. Render all stems to a private staging directory
/// before publishing any files. A destination collision is never overwritten.
/// Master insert is intentionally excluded from track-isolated stems.
pub unsafe fn export_native_stems(dir:&Path,p:&super::Project,mode:super::Mode,rack:&[RackSpec])->Result<Vec<std::path::PathBuf>,String>{
    validate_rack(rack)?;p.validate()?;
    if !dir.is_dir(){return Err("Stem destination is not a directory".into());}
    let paths:Vec<_>=(0..super::TRACKS).map(|i|dir.join(format!("track-{:02}.wav",i+1))).collect();
    if let Some(path)=paths.iter().find(|p|p.exists()){return Err(format!("Refusing to overwrite {}",path.display()));}
    let stage=tempfile::tempdir_in(dir).map_err(|e|e.to_string())?;
    let solo=p.tracks.iter().any(|t|t.solo&&!t.mute);
    for (i,path) in paths.iter().enumerate(){
        let mut q=p.clone();for(j,t)in q.tracks.iter_mut().enumerate(){t.mute=t.mute||i!=j||(solo&&!t.solo);t.solo=false;}
        let selected:Vec<_>=rack.iter().filter(|s|s.track==Some(i)).cloned().collect();
        let out=stage.path().join(path.file_name().ok_or("Invalid stem filename")?);
        if selected.is_empty(){super::export_wav(&out,&q,mode)?;}else{export_rack(&q,mode,&selected,&out)?;}
    }
    let mut installed=Vec::new();
    for path in &paths{
        let src=stage.path().join(path.file_name().unwrap());
        // Same-volume hard link provides atomic no-clobber publication.
        // On filesystems without links, abort safely instead of overwriting.
        if let Err(e)=std::fs::hard_link(src,path){
            for p in &installed{let _=std::fs::remove_file(p);}
            return Err(format!("Stem publication failed (destination must support hard links): {e}"));
        }installed.push(path.clone());
    }Ok(paths)
}

/// Floating native editor, while the plugin is inactive. This is deliberately
/// separate from audio workers: all GUI and timer callbacks run on the
/// editor process's main thread. No project ever launches an editor itself.
pub mod editor {
    use super::*;
    use clap_sys::ext::{gui::{clap_host_gui,clap_plugin_gui,clap_window,clap_window_handle},timer_support::{clap_host_timer_support,clap_plugin_timer_support},params::clap_host_params};
    use std::{sync::{Mutex,atomic::{AtomicU8,AtomicU32}},time::{Duration,Instant}};
    #[derive(Clone,Copy,PartialEq,Eq)]pub enum Action{Continue,Apply,Cancel}
    struct Timer{id:u32,period:Duration,next:Instant}
    #[repr(C)]
    struct EditorHost{base:Requests,closed:AtomicU8,flush:AtomicBool,timers:Mutex<Vec<Timer>>,next_id:AtomicU32,#[cfg(target_os="linux")]fds:Mutex<Vec<(i32,u32)>>}
    unsafe fn ctx(h:*const clap_host)->&'static EditorHost{&*((*h).host_data as *const EditorHost)}
    unsafe extern "C" fn gui_closed(h:*const clap_host,destroyed:bool){ctx(h).closed.store(if destroyed{2}else{1},Ordering::Release);}
    unsafe extern "C" fn gui_hide(h:*const clap_host)->bool{ctx(h).closed.store(1,Ordering::Release);true}
    unsafe extern "C" fn gui_show(_: *const clap_host)->bool{false}
    unsafe extern "C" fn resize(_: *const clap_host,_:u32,_:u32)->bool{false}
    unsafe extern "C" fn resize_hints(_: *const clap_host){}
    static GUI:clap_host_gui=clap_host_gui{resize_hints_changed:Some(resize_hints),request_resize:Some(resize),request_show:Some(gui_show),request_hide:Some(gui_hide),closed:Some(gui_closed)};
    unsafe extern "C" fn timer_add(h:*const clap_host,ms:u32,out:*mut u32)->bool{
        if out.is_null()||ms==0||ms>60000{return false;}
        let c=ctx(h);let Ok(mut timers)=c.timers.lock()else{return false;};if timers.len()>=32{return false;}
        let id=c.next_id.fetch_add(1,Ordering::Relaxed);if id==u32::MAX{return false;}
        let period=Duration::from_millis(ms as u64);timers.push(Timer{id,period,next:Instant::now()+period});*out=id;true
    }
    unsafe extern "C" fn timer_remove(h:*const clap_host,id:u32)->bool{
        let Ok(mut timers)=ctx(h).timers.lock()else{return false;};let before=timers.len();timers.retain(|t|t.id!=id);before!=timers.len()
    }
    static TIMERS:clap_host_timer_support=clap_host_timer_support{register_timer:Some(timer_add),unregister_timer:Some(timer_remove)};
    unsafe extern "C" fn param_rescan(_: *const clap_host,_:u32){}
    unsafe extern "C" fn param_clear(_: *const clap_host,_:u32,_:u32){}
    unsafe extern "C" fn param_flush(h:*const clap_host){ctx(h).flush.store(true,Ordering::Release);}
    static PARAMS:clap_host_params=clap_host_params{rescan:Some(param_rescan),clear:Some(param_clear),request_flush:Some(param_flush)};
    #[cfg(target_os="linux")]
    use clap_sys::ext::posix_fd_support::{clap_host_posix_fd_support,clap_plugin_posix_fd_support};
    #[cfg(target_os="linux")]
    unsafe extern "C" fn register_fd(h:*const clap_host,fd:i32,flags:u32)->bool{
        if fd<0||flags==0||flags&!7!=0{return false;}let Ok(mut fds)=ctx(h).fds.lock()else{return false;};
        if fds.len()>=64||fds.iter().any(|x|x.0==fd){return false;}fds.push((fd,flags));true
    }
    #[cfg(target_os="linux")]
    unsafe extern "C" fn modify_fd(h:*const clap_host,fd:i32,flags:u32)->bool{
        if flags==0||flags&!7!=0{return false;}let Ok(mut fds)=ctx(h).fds.lock()else{return false;};
        if let Some(x)=fds.iter_mut().find(|x|x.0==fd){x.1=flags;true}else{false}
    }
    #[cfg(target_os="linux")]
    unsafe extern "C" fn unregister_fd(h:*const clap_host,fd:i32)->bool{
        let Ok(mut fds)=ctx(h).fds.lock()else{return false;};let n=fds.len();fds.retain(|x|x.0!=fd);fds.len()!=n
    }
    #[cfg(target_os="linux")]
    static FDS:clap_host_posix_fd_support=clap_host_posix_fd_support{register_fd:Some(register_fd),modify_fd:Some(modify_fd),unregister_fd:Some(unregister_fd)};
    unsafe extern "C" fn editor_extension(_: *const clap_host,id:*const c_char)->*const c_void{
        if id.is_null(){return ptr::null();}
        match CStr::from_ptr(id).to_bytes(){b"clap.gui"=>(&GUI as *const clap_host_gui).cast(),b"clap.timer-support"=>(&TIMERS as *const clap_host_timer_support).cast(),b"clap.params"=>(&PARAMS as *const clap_host_params).cast(),#[cfg(target_os="linux")]b"clap.posix-fd-support"=>(&FDS as *const clap_host_posix_fd_support).cast(),_=>ptr::null()}
    }
    // The editor is inactive; acknowledge parameter notifications without
    // recording automation. Parameter values/state are captured after closing.
    unsafe extern "C" fn accept_event(_: *const clap_output_events,event:*const clap_event_header)->bool{
        !event.is_null()&&(*event).space_id==CLAP_CORE_EVENT_SPACE_ID&&(*event).size>=std::mem::size_of::<clap_event_header>()as u32
    }
    unsafe fn flush(p:*const clap_plugin,values:&mut Vec<clap_event_param_value>)->Result<(),String>{
        let get=(*p).get_extension.ok_or("Missing plugin extensions")?;
        let Some(params)=(get(p,b"clap.params\0".as_ptr().cast())as *const clap_plugin_params).as_ref()else{
            return if values.is_empty(){Ok(())}else{Err("Plugin has no parameters".into())};
        };
        let input=clap_input_events{ctx:(values as *mut Vec<clap_event_param_value>).cast(),size:Some(event_count),get:Some(event_get)};
        let output=clap_output_events{ctx:ptr::null_mut(),try_push:Some(accept_event)};
        params.flush.ok_or("Plugin lacks parameter flush")?(p,&input,&output);Ok(())
    }
    struct GuiGuard<'a>{p:*const clap_plugin,gui:&'a clap_plugin_gui,closed:&'a AtomicU8}
    impl Drop for GuiGuard<'_>{fn drop(&mut self){unsafe{
        // A plugin may already have destroyed its window; destroy is still
        // required as the acknowledgement, but hide is not.
        if self.closed.load(Ordering::Acquire)!=2{if let Some(hide)=self.gui.hide{let _=hide(self.p);}}
        if let Some(destroy)=self.gui.destroy{destroy(self.p);}
    }}}
    /// # Safety
    /// Trusted native code only, in the editor worker on its main thread.
    /// Pump must process native window messages and return a user decision.
    pub unsafe fn edit(path:&Path,index:u32,settings:&Settings,pump:impl FnMut()->Action)->Result<Option<Settings>,String>{edit_with_parent(path,index,settings,None,pump)}
    /// Trusted native worker only. Parent factory is called only for embedded editors.
    pub unsafe fn edit_with_parent(path:&Path,index:u32,settings:&Settings,mut parent:Option<&mut dyn FnMut(u32,u32)->Result<usize,String>>,mut pump:impl FnMut()->Action)->Result<Option<Settings>,String>{
        settings.validate_clap()?;
        let entry=Entry::open(path)?;let factory=entry.factory()?;
        let d=list(factory)?.into_iter().find(|d|d.index==index).ok_or("Plugin index unavailable")?;
        if d.id!=settings.plugin_id{return Err("Plugin identity mismatch".into());}
        let mut context=EditorHost{base:Requests{restart:AtomicBool::new(false),callback:AtomicBool::new(false)},closed:AtomicU8::new(0),flush:AtomicBool::new(false),timers:Mutex::new(Vec::new()),next_id:AtomicU32::new(1),#[cfg(target_os="linux")]fds:Mutex::new(Vec::new())};
        let mut host=host_for(&mut context.base);host.host_data=(&mut context as *mut EditorHost).cast();host.get_extension=Some(editor_extension);
        let instance=instance_for(factory,&host,&d.id)?;let p=instance.raw;let raw=&*p;
        if let Some(state)=&settings.native_state{load_state(p,state)?;}
        let _=automation_events(p,Some(settings))?;
        let info=parameter_info(p)?;let mut events=Vec::new();
        for &(id,v) in &settings.values{
            let (meta,cookie)=info.iter().find(|(x,_)|x.id==id).ok_or("Unknown editor parameter")?;
            if v<meta.min||v>meta.max||(meta.stepped&&v.fract()!=0.){return Err("Editor parameter out of range".into());}
            events.push(clap_event_param_value{header:clap_event_header{size:std::mem::size_of::<clap_event_param_value>()as u32,time:0,space_id:CLAP_CORE_EVENT_SPACE_ID,type_:CLAP_EVENT_PARAM_VALUE,flags:0},param_id:id,cookie:*cookie,note_id:-1,port_index:-1,channel:-1,key:-1,value:v});
        }
        if !events.is_empty(){flush(p,&mut events)?;events.clear();}
        let ext=raw.get_extension.ok_or("Missing plugin extensions")?;
        let gui=(ext(p,b"clap.gui\0".as_ptr().cast())as *const clap_plugin_gui).as_ref().ok_or("Plugin has no native editor")?;
        #[cfg(target_os="windows")]let api=b"win32\0";
        #[cfg(target_os="linux")]let api=b"x11\0";
        #[cfg(not(any(target_os="windows",target_os="linux")))]let api=b"unsupported\0";
        let supported=gui.is_api_supported.ok_or("Missing editor API check")?;
        let (api,floating)=if supported(p,api.as_ptr().cast(),true){(api.as_ptr().cast(),true)}
        else if supported(p,ptr::null(),true){(ptr::null(),true)}
        else if parent.is_some()&&supported(p,api.as_ptr().cast(),false){(api.as_ptr().cast(),false)}
        else{return Err("Plugin does not support the available native editor APIs".into());};
        if gui.destroy.is_none()||gui.hide.is_none(){return Err("Incomplete editor lifecycle".into());}
        if !gui.create.ok_or("Missing editor create")?(p,api,floating){return Err("Editor creation failed".into());}
        let guard=GuiGuard{p,gui,closed:&context.closed};
        if !floating{
            let(mut w,mut h)=(0,0);if !gui.get_size.ok_or("Missing editor size")?(p,&mut w,&mut h)||!(64..=1600).contains(&w)||!(64..=1000).contains(&h){return Err("Invalid embedded editor size".into());}
            let handle=parent.as_mut().ok_or("Missing native parent")?(w,h)?;if handle==0{return Err("Null native parent".into());}
            #[cfg(target_os="windows")]let specific=clap_window_handle{win32:handle as *mut c_void};
            #[cfg(not(target_os="windows"))]let specific=clap_window_handle{x11:handle as _};
            let window=clap_window{api,specific};if !gui.set_parent.ok_or("Missing embedded editor parent")?(p,&window){return Err("Plugin parent attachment failed".into());}
        }
        if floating{if let Some(title)=gui.suggest_title{let text=CString::new(format!("Rust GPT LMMS — {}",d.name)).map_err(|_|"Invalid editor title")?;title(p,text.as_ptr());}}
        if !gui.show.ok_or("Missing editor show")?(p){return Err("Editor show failed".into());}
        let timer=(ext(p,b"clap.timer-support\0".as_ptr().cast())as *const clap_plugin_timer_support).as_ref().and_then(|x|x.on_timer);
        #[cfg(target_os="linux")]
        let on_fd=(ext(p,b"clap.posix-fd-support\0".as_ptr().cast())as *const clap_plugin_posix_fd_support).as_ref().and_then(|x|x.on_fd);
        let decision=loop{
            let choice=pump();
            if choice!=Action::Continue{break choice;}
            if context.closed.load(Ordering::Acquire)!=0{break Action::Apply;}
            if context.base.callback.swap(false,Ordering::AcqRel){if let Some(f)=raw.on_main_thread{f(p);}}
            if context.flush.swap(false,Ordering::AcqRel){flush(p,&mut events)?;}
            #[cfg(target_os="linux")]
            if let Some(callback)=on_fd{
                let registered=context.fds.lock().map_err(|_|"Editor FD lock poisoned")?.clone();
                let mut poll:Vec<libc::pollfd>=registered.iter().map(|&(fd,flags)|libc::pollfd{fd,events:(if flags&1!=0{libc::POLLIN}else{0})|(if flags&2!=0{libc::POLLOUT}else{0}),revents:0}).collect();
                if !poll.is_empty()&&libc::poll(poll.as_mut_ptr(),poll.len()as _,0)>0{for fd in poll{
                    let flags=(if fd.revents&libc::POLLIN!=0{1}else{0})|(if fd.revents&libc::POLLOUT!=0{2}else{0})|(if fd.revents&(libc::POLLERR|libc::POLLHUP|libc::POLLNVAL)!=0{4}else{0});
                    if flags!=0&&context.fds.lock().map_err(|_|"Editor FD lock poisoned")?.iter().any(|x|x.0==fd.fd){callback(p,fd.fd,flags);}
                }}
            }
            if let Some(on_timer)=timer{
                let now=Instant::now();let due={
                    let mut timers=context.timers.lock().map_err(|_|"Editor timer lock poisoned")?;
                    timers.iter_mut().filter_map(|t|if now>=t.next{t.next=now+t.period;Some(t.id)}else{None}).collect::<Vec<_>>()
                };
                for id in due{
                    if context.closed.load(Ordering::Acquire)!=0{break;}
                    let still_registered=context.timers.lock().map_err(|_|"Editor timer lock poisoned")?.iter().any(|t|t.id==id);
                    if still_registered{on_timer(p,id);}
                }
            }
        };
        if decision==Action::Apply&&context.flush.swap(false,Ordering::AcqRel){flush(p,&mut events)?;}
        drop(guard);
        if decision==Action::Cancel{return Ok(None);}
        let native_state=save_state(p)?;
        let values=if native_state.is_some(){Vec::new()}else{parameter_info(p)?.into_iter().map(|(m,_)|(m.id,m.value)).collect()};
        if native_state.is_none()&&values.is_empty(){return Err("Plugin has no persistable state or writable parameters".into());}
        let result=Settings{plugin_id:d.id,values,wet:settings.wet,native_state,automation:settings.automation.clone()};result.validate()?;Ok(Some(result))
    }
}
