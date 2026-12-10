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
// Host-owned VST3 messages and attributes used by controller/processor
// connections and native editor notifications. Bound allocations per message;
// returned binary pointers remain valid until that attribute is replaced.
enum Attribute{Int(i64),Float(f64),Text(Vec<u16>),Binary(Vec<u8>)}
struct Attributes(RefCell<std::collections::BTreeMap<Vec<u8>,Attribute>>);
impl Class for Attributes{type Interfaces=(IAttributeList,);}
impl Attributes{
    fn new()->Self{Self(RefCell::new(std::collections::BTreeMap::new()))}
    unsafe fn key(id:*const std::ffi::c_char)->Option<Vec<u8>>{
        if id.is_null(){return None;}for n in 0..=255{if *id.add(n)==0{return Some(std::slice::from_raw_parts(id.cast::<u8>(),n).to_vec());}}None
    }
    fn size(a:&Attribute)->usize{match a{Attribute::Int(_)|Attribute::Float(_)=>8,Attribute::Text(t)=>t.len()*2,Attribute::Binary(b)=>b.len()}}
    unsafe fn put(&self,id:*const std::ffi::c_char,value:Attribute)->tresult{
        let Some(key)=Self::key(id)else{return kInvalidArgument;};
        let mut attrs=self.0.borrow_mut();
        if !attrs.contains_key(&key)&&attrs.len()>=256{return kResultFalse;}
        let total:usize=attrs.iter().filter(|(k,_)|**k!=key).map(|(_,a)|Self::size(a)).sum();
        if total+Self::size(&value)>1024*1024{return kResultFalse;}
        attrs.insert(key,value);kResultOk
    }
}
impl IAttributeListTrait for Attributes{
    unsafe fn setInt(&self,id:*const std::ffi::c_char,value:i64)->tresult{self.put(id,Attribute::Int(value))}
    unsafe fn getInt(&self,id:*const std::ffi::c_char,out:*mut i64)->tresult{
        if out.is_null(){return kInvalidArgument;}let Some(key)=Self::key(id)else{return kInvalidArgument;};
        if let Some(Attribute::Int(v))=self.0.borrow().get(&key){*out=*v;kResultOk}else{kResultFalse}
    }
    unsafe fn setFloat(&self,id:*const std::ffi::c_char,value:f64)->tresult{self.put(id,Attribute::Float(value))}
    unsafe fn getFloat(&self,id:*const std::ffi::c_char,out:*mut f64)->tresult{
        if out.is_null(){return kInvalidArgument;}let Some(key)=Self::key(id)else{return kInvalidArgument;};
        if let Some(Attribute::Float(v))=self.0.borrow().get(&key){*out=*v;kResultOk}else{kResultFalse}
    }
    unsafe fn setString(&self,id:*const std::ffi::c_char,text:*const TChar)->tresult{
        if text.is_null(){return kInvalidArgument;}
        for n in 0..=16383{if *text.add(n)==0{return self.put(id,Attribute::Text(std::slice::from_raw_parts(text,n+1).to_vec()));}}kResultFalse
    }
    unsafe fn getString(&self,id:*const std::ffi::c_char,out:*mut TChar,size:u32)->tresult{
        let n=size as usize/2;if out.is_null()||n==0{return kInvalidArgument;}let Some(key)=Self::key(id)else{return kInvalidArgument;};
        if let Some(Attribute::Text(v))=self.0.borrow().get(&key){let len=v.len().min(n);ptr::copy_nonoverlapping(v.as_ptr(),out,len);*out.add(len-1)=0;if v.len()<=n{kResultOk}else{kResultFalse}}else{kResultFalse}
    }
    unsafe fn setBinary(&self,id:*const std::ffi::c_char,data:*const c_void,size:u32)->tresult{
        if size>1024*1024||size>0&&data.is_null(){return kInvalidArgument;}
        self.put(id,Attribute::Binary(if size==0{Vec::new()}else{std::slice::from_raw_parts(data.cast::<u8>(),size as usize).to_vec()}))
    }
    unsafe fn getBinary(&self,id:*const std::ffi::c_char,out:*mut *const c_void,size:*mut u32)->tresult{
        if out.is_null()||size.is_null(){return kInvalidArgument;}*out=ptr::null();*size=0;
        let Some(key)=Self::key(id)else{return kInvalidArgument;};
        if let Some(Attribute::Binary(v))=self.0.borrow().get(&key){*out=v.as_ptr().cast();*size=v.len()as u32;kResultOk}else{kResultFalse}
    }
}
struct Message{id:RefCell<Vec<std::ffi::c_char>>,attributes:ComPtr<IAttributeList>}
impl Class for Message{type Interfaces=(IMessage,);}
impl IMessageTrait for Message{
    unsafe fn getMessageID(&self)->FIDString{self.id.borrow().as_ptr()}
    unsafe fn setMessageID(&self,id:FIDString){
        let mut v=self.id.borrow_mut();v.clear();
        if !id.is_null(){for n in 0..255{let c=*id.add(n);if c==0{break;}v.push(c);}}v.push(0);
    }
    unsafe fn getAttributes(&self)->*mut IAttributeList{self.attributes.as_ptr()}
}
struct Host;
impl Class for Host{type Interfaces=(IHostApplication,);}
impl IHostApplicationTrait for Host{
    unsafe fn getName(&self,name:*mut String128)->tresult{if name.is_null(){return kInvalidArgument;}*name=[0;128];for(i,c)in "Rust GPT LMMS".encode_utf16().enumerate(){(*name)[i]=c;}kResultOk}
    unsafe fn createInstance(&self,cid:*mut TUID,iid:*mut TUID,out:*mut *mut c_void)->tresult{
        if out.is_null(){return kInvalidArgument;}*out=ptr::null_mut();if cid.is_null()||iid.is_null(){return kInvalidArgument;}
        let cid=std::slice::from_raw_parts(cid.cast::<u8>(),16);
        let object=if cid==IMessage::IID.as_slice(){
            let Some(attributes)=ComWrapper::new(Attributes::new()).to_com_ptr::<IAttributeList>()else{return kResultFalse;};
            ComWrapper::new(Message{id:RefCell::new(vec![0]),attributes}).to_com_ptr::<FUnknown>()
        }else if cid==IAttributeList::IID.as_slice(){ComWrapper::new(Attributes::new()).to_com_ptr::<FUnknown>()}else{return kNoInterface;};
        let Some(object)=object else{return kResultFalse;};let raw=object.as_ptr();((*(*raw).vtbl).queryInterface)(raw,iid,out)
    }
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

// The host owns input parameter queues throughout each process invocation.
// No native pointers or borrowed buffers escape the worker.
struct ParamQueue{ id:ParamID, points:Vec<(i32,ParamValue)> }
impl Class for ParamQueue{type Interfaces=(IParamValueQueue,);}
impl IParamValueQueueTrait for ParamQueue{
    unsafe fn getParameterId(&self)->ParamID{self.id}
    unsafe fn getPointCount(&self)->i32{self.points.len()as i32}
    unsafe fn getPoint(&self,i:i32,offset:*mut i32,value:*mut ParamValue)->tresult{
        if i<0||offset.is_null()||value.is_null(){return kInvalidArgument;}let Some(&(at,v))=self.points.get(i as usize)else{return kInvalidArgument;};*offset=at;*value=v;kResultOk
    }
    unsafe fn addPoint(&self,_:i32,_:ParamValue,_:*mut i32)->tresult{kNotImplemented}
}
struct Changes(Vec<ComPtr<IParamValueQueue>>);
impl Class for Changes{type Interfaces=(IParameterChanges,);}
impl IParameterChangesTrait for Changes{
    unsafe fn getParameterCount(&self)->i32{self.0.len()as i32}
    unsafe fn getParameterData(&self,i:i32)->*mut IParamValueQueue{if i<0{return ptr::null_mut();}self.0.get(i as usize).map_or(ptr::null_mut(),|p|p.as_ptr())}
    unsafe fn addParameterData(&self,_:*const ParamID,_:*mut i32)->*mut IParamValueQueue{ptr::null_mut()}
}
fn changes(values:&[(u32,i32,f64)])->Result<ComPtr<IParameterChanges>,String>{
    let mut grouped=std::collections::BTreeMap::<u32,Vec<(i32,f64)>>::new();
    for &(id,offset,value) in values{
        let points=grouped.entry(id).or_default();
        if let Some(last)=points.last_mut(){if offset<last.0{return Err("Parameter offsets out of order".into());}if offset==last.0{last.1=value;continue;}}
        points.push((offset,value));
    }
    let mut queues=Vec::with_capacity(grouped.len());for (id,points) in grouped{queues.push(ComWrapper::new(ParamQueue{id,points}).to_com_ptr::<IParamValueQueue>().ok_or("Queue creation failed")?);}
    ComWrapper::new(Changes(queues)).to_com_ptr::<IParameterChanges>().ok_or("Parameter changes creation failed".into())
}
// Frame-based automation is transport-relative and repeats only when a new
// worker starts. Offsets are in the fixed 44.1 kHz host sample clock.
fn block_values(s:&Settings,frame:u64,cursor:&mut usize)->Vec<(u32,i32,f64)>{
    let mut values=Vec::new();
    if frame==0{values.extend(s.values.iter().map(|&(id,v)|(id,0,v)));}
    while let Some(p)=s.automation.get(*cursor){
        if p.frame>=frame+N as u64{break;}
        if p.frame>=frame{values.push((p.id,(p.frame-frame)as i32,p.value));}
        *cursor+=1;
    }values
}
fn validate_automation(s:&Settings,params:&[Parameter])->Result<(),String>{
    for p in &s.automation{check_values(&[(p.id,p.value)],params)?;}Ok(())
}
#[derive(Clone,Debug,Serialize,Deserialize)]
pub struct Parameter{pub id:u32,pub name:String,pub value:f64,pub steps:i32}
struct Handler(RefCell<Vec<(u32,f64)>>);
impl Class for Handler{type Interfaces=(IComponentHandler,);}
impl IComponentHandlerTrait for Handler{
    unsafe fn beginEdit(&self,_:ParamID)->tresult{kResultOk}
    unsafe fn performEdit(&self,id:ParamID,value:ParamValue)->tresult{
        if !value.is_finite()||!(0.0..=1.).contains(&value){return kInvalidArgument;}
        let mut edits=self.0.borrow_mut();if let Some(x)=edits.iter_mut().find(|x|x.0==id){x.1=value;}else if edits.len()<256{edits.push((id,value));}else{return kResultFalse;}kResultOk
    }
    unsafe fn endEdit(&self,_:ParamID)->tresult{kResultOk}
    unsafe fn restartComponent(&self,_:i32)->tresult{kNotImplemented}
}
struct Controller{raw:ComPtr<IEditController>,separate:bool,connected:Option<(ComPtr<IConnectionPoint>,ComPtr<IConnectionPoint>)>,handler:ComWrapper<Handler>}
impl Drop for Controller{fn drop(&mut self){unsafe{
    let _=self.raw.setComponentHandler(ptr::null_mut());
    if let Some((a,b))=self.connected.take(){let _=a.disconnect(b.as_ptr());let _=b.disconnect(a.as_ptr());}
    if self.separate{let _=self.raw.terminate();}
}}}
unsafe fn controller(component:&ComPtr<IComponent>,factory:&ComPtr<IPluginFactory>,host:&ComPtr<IHostApplication>)->Result<Option<Controller>,String>{
    let (raw,separate)=if let Some(c)=component.cast::<IEditController>(){(c,false)}else{
        let mut id:TUID=[0;16];if component.getControllerClassId(&mut id)!=kResultOk{return Ok(None);}
        let mut raw:*mut IEditController=ptr::null_mut();
        ok(factory.createInstance(id.as_ptr(),IEditController::IID.as_ptr().cast(),(&mut raw as *mut *mut IEditController).cast()),"create controller")?;
        let c=ComPtr::from_raw(raw).ok_or("Null VST3 controller")?;ok(c.initialize(host.as_ptr().cast()),"initialize controller")?;(c,true)
    };
    let handler=ComWrapper::new(Handler(RefCell::new(Vec::new())));
    let mut result=Controller{raw,separate,connected:None,handler};
    let h=result.handler.to_com_ptr::<IComponentHandler>().ok_or("Handler creation failed")?;
    ok(result.raw.setComponentHandler(h.as_ptr()),"set component handler")?;
    if separate{if let (Some(a),Some(b))=(component.cast::<IConnectionPoint>(),result.raw.cast::<IConnectionPoint>()){
        ok(a.connect(b.as_ptr()),"connect component")?;if let Err(e)=ok(b.connect(a.as_ptr()),"connect controller"){let _=a.disconnect(b.as_ptr());return Err(e);}result.connected=Some((a,b));
    }}
    Ok(Some(result))
}
unsafe fn parameters(c:&ComPtr<IEditController>)->Result<Vec<Parameter>,String>{
    let n=c.getParameterCount();if !(0..=16384).contains(&n){return Err("Invalid VST3 parameter count".into());}
    let mut out=Vec::new();
    for i in 0..n{let mut info:ParameterInfo=std::mem::zeroed();if c.getParameterInfo(i,&mut info)!=kResultOk{continue;}
        // SDK read-only (bit 1), hidden (bit 4). Only writable visible values.
        if info.flags&18!=0||info.stepCount<0{continue;}
        let value=c.getParamNormalized(info.id);
        if !value.is_finite()||!(0.0..=1.).contains(&value)||out.iter().any(|p:&Parameter|p.id==info.id){continue;}
        let name=String::from_utf16_lossy(&info.title[..info.title.iter().position(|&x|x==0).unwrap_or(info.title.len())]);
        out.push(Parameter{id:info.id,name,value,steps:info.stepCount});if out.len()==256{break;}
    }Ok(out)
}
fn check_values(values:&[(u32,f64)],params:&[Parameter])->Result<(),String>{
    let mut seen=std::collections::HashSet::new();
    for &(id,v) in values{if !seen.insert(id){return Err("Duplicate VST3 parameter ID".into());}let p=params.iter().find(|p|p.id==id).ok_or("Unknown or non-writable VST3 parameter")?;
        if !v.is_finite()||!(0.0..=1.).contains(&v)||p.steps>0&&(v*p.steps as f64-(v*p.steps as f64).round()).abs()>1e-6{return Err(format!("Invalid normalized value for {}",p.name));}
    }Ok(())
}
// Legacy RC21 state is raw component bytes. New envelope is bounded to one
// MiB including both streams. A magic header distinguishes formats.
const STATE_MAGIC:&[u8;8]=b"RGMVST3\x01";
fn unpack_state(encoded:&str)->Result<(Vec<u8>,Option<Vec<u8>>),String>{
    let b=STANDARD.decode(encoded).map_err(|_|"Invalid VST3 state encoding")?;if b.len()>STATE_LIMIT{return Err("VST3 state too large".into());}
    if !b.starts_with(STATE_MAGIC){return Ok((b,None));}
    if b.len()<16{return Err("Truncated VST3 state envelope".into());}
    let n=u32::from_le_bytes(b[8..12].try_into().unwrap())as usize;let m=u32::from_le_bytes(b[12..16].try_into().unwrap())as usize;
    if 16usize.checked_add(n).and_then(|x|x.checked_add(m))!=Some(b.len()){return Err("Invalid VST3 state lengths".into());}
    Ok((b[16..16+n].to_vec(),if m==0{None}else{Some(b[16+n..].to_vec())}))
}
fn pack_state(component:Vec<u8>,controller:Option<Vec<u8>>)->Result<String,String>{
    let c=controller.unwrap_or_default();if component.len()+c.len()+16>STATE_LIMIT{return Err("Combined VST3 state exceeds 1 MiB".into());}
    let mut b=Vec::with_capacity(16+component.len()+c.len());b.extend_from_slice(STATE_MAGIC);b.extend_from_slice(&(component.len()as u32).to_le_bytes());b.extend_from_slice(&(c.len()as u32).to_le_bytes());b.extend(component);b.extend(c);Ok(STANDARD.encode(b))
}
fn state_input(bytes:Vec<u8>)->Result<ComPtr<IBStream>,String>{ComWrapper::new(StateStream(RefCell::new((bytes,0)))).to_com_ptr::<IBStream>().ok_or("State stream creation failed".into())}
unsafe fn capture_state(mut get:impl FnMut(*mut IBStream)->tresult)->Result<Option<Vec<u8>>,String>{
    let stream=ComWrapper::new(StateStream(RefCell::new((Vec::new(),0))));let p=stream.to_com_ptr::<IBStream>().ok_or("State stream creation failed")?;
    let status=get(p.as_ptr());if status==kNotImplemented{return Ok(None);}ok(status,"capture state")?;
    let bytes=stream.0.borrow().0.clone();Ok(Some(bytes))
}
unsafe fn sync_controller(component:&ComPtr<IComponent>,c:&Controller,stored:Option<Vec<u8>>,values:&[(u32,f64)])->Result<(),String>{
    if let Some(bytes)=capture_state(|s|component.getState(s))?{
        let stream=state_input(bytes)?;let status=c.raw.setComponentState(stream.as_ptr());if status!=kNotImplemented{ok(status,"sync controller state")?;}
    }
    if let Some(bytes)=stored{let stream=state_input(bytes)?;ok(c.raw.setState(stream.as_ptr()),"restore controller state")?;}
    check_values(values,&parameters(&c.raw)?)?;for &(id,value) in values{if (c.raw.getParamNormalized(id)-value).abs()>1e-9{ok(c.raw.setParamNormalized(id,value),"set controller parameter")?;}}Ok(())
}
/// Edit/inspect on a stopped, explicitly authorized component. The callback
/// can use its native editor view or a generic parameter dialog. Capture
/// opaque state plus normalized parameter values only after Apply.
pub unsafe fn configure(path:&Path,index:i32,settings:&Settings,mut edit:impl FnMut(&ComPtr<IEditController>,&[Parameter])->Result<Option<Vec<(u32,f64)>>,String>)->Result<Option<Settings>,String>{
    validate_settings(settings,false)?;
    let module=Module::open(path)?;let factory=module.factory()?;
    let (_,cid)=classes(&factory)?.into_iter().find(|(d,_)|d.index==index&&d.id==settings.plugin_id).ok_or("VST3 class identity changed")?;
    let host=ComWrapper::new(Host).to_com_ptr::<IHostApplication>().ok_or("Host creation failed")?;
    let mut raw:*mut IComponent=ptr::null_mut();ok(factory.createInstance(cid.as_ptr(),IComponent::IID.as_ptr().cast(),(&mut raw as *mut *mut IComponent).cast()),"create component")?;
    let component=ComPtr::from_raw(raw).ok_or("VST3 component null")?;ok(component.initialize(host.as_ptr().cast()),"initialize")?;
    let instance=Instance{component,processor:None,active:false,processing:false,buses:[false;2],event_bus:false};
    let mut stored=None;if let Some(s)=&settings.native_state{let (bytes,c)=unpack_state(s)?;let stream=state_input(bytes)?;ok(instance.component.setState(stream.as_ptr()),"restore component state")?;stored=c;}
    let c=controller(&instance.component,&factory,&host)?.ok_or("Plugin exposes no edit controller")?;
    sync_controller(&instance.component,&c,stored,&settings.values)?;
    let initial=parameters(&c.raw)?;validate_automation(settings,&initial)?;let Some(edits)=edit(&c.raw,&initial)?else{return Ok(None);};
    // Do not echo every untouched controller parameter into the controller.
    // Some instruments expose MIDI-mapped pseudo-parameters that can be read
    // but cannot be assigned through setParamNormalized. Preserve explicit
    // saved overrides, actual GUI changes and explicit generic edits only.
    let mut values=settings.values.clone();
    let merge=|values:&mut Vec<(u32,f64)>,id:u32,value:f64|{
        if let Some(v)=values.iter_mut().find(|v|v.0==id){v.1=value;}else{values.push((id,value));}
    };
    for p in parameters(&c.raw)?{if let Some(old)=initial.iter().find(|x|x.id==p.id){if (old.value-p.value).abs()>1e-9{merge(&mut values,p.id,p.value);}}}
    for (id,value) in c.handler.0.borrow().iter().copied(){merge(&mut values,id,value);}
    check_values(&edits,&initial)?;
    for (id,value) in edits{if (c.raw.getParamNormalized(id)-value).abs()>1e-9{ok(c.raw.setParamNormalized(id,value),"apply explicit controller value")?;}merge(&mut values,id,value);}
    check_values(&values,&initial)?;
    let component=capture_state(|s|instance.component.getState(s))?;
    let controller_state=capture_state(|s|c.raw.getState(s))?;
    let native_state=match component{Some(bytes)=>Some(pack_state(bytes,controller_state)?),None=>{if controller_state.is_some(){return Err("Controller state cannot be persisted without component state".into());}None}};
    let result=Settings{plugin_id:settings.plugin_id.clone(),values,wet:settings.wet,native_state,automation:settings.automation.clone()};result.validate()?;Ok(Some(result))
}
pub fn validate_settings(s:&Settings,instrument:bool)->Result<(),String>{
    s.validate()?;if let Some(state)=&s.native_state{unpack_state(state)?;}if s.plugin_id.len()!=32||!s.plugin_id.bytes().all(|b|b.is_ascii_hexdigit())||s.values.iter().any(|(_,v)|!(0.0..=1.).contains(v))||s.automation.iter().any(|p|!(0.0..=1.).contains(&p.value))||instrument&&s.wet!=1.{return Err("Invalid VST3 settings".into());}Ok(())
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
    let mut stored=None;
    if let Some(state)=&settings.native_state{let (bytes,c)=unpack_state(state)?;let stream=state_input(bytes)?;ok(instance.component.setState(stream.as_ptr()),"restore component state")?;stored=c;}
    let controller=controller(&instance.component,&factory,&host)?;
    if let Some(c)=&controller{sync_controller(&instance.component,c,stored,&settings.values)?;validate_automation(settings,&parameters(&c.raw)?)?;}
    else if stored.is_some()||!settings.values.is_empty()||!settings.automation.is_empty(){return Err("Saved VST3 settings require an edit controller".into());}
    let mut frame=0u64;let mut cursor=0usize;
    instance.processor=Some(instance.component.cast::<IAudioProcessor>().ok_or("No VST3 audio processor")?);
    let p=instance.processor.as_ref().unwrap();
    let inputs=if instrument{0}else{1};
    if instance.component.getBusCount(0,0)!=inputs||instance.component.getBusCount(0,1)!=1{return Err("Unsupported VST3 audio bus configuration".into());}
    let mut input_arr:SpeakerArrangement=3;let mut output_arr:SpeakerArrangement=3;
    // Prefer the advertised instrument output layout. kMono is kSpeakerM,
    // not the left-only speaker bit. Effects remain stereo.
    if instrument{let mut info:BusInfo=std::mem::zeroed();ok(instance.component.getBusInfo(0,1,0,&mut info),"instrument bus info")?;
        output_arr=match info.channelCount{1=>1<<19,2=>3,_=>return Err("Instrument must expose mono or stereo output".into())};
    }
    ok(p.setBusArrangements(if instrument{ptr::null_mut()}else{&mut input_arr},inputs,&mut output_arr,1),"audio arrangement")?;
    let mut output_channels=2;
    for dir in 0..2{if instrument&&dir==0{continue;}
        let mut info:BusInfo=std::mem::zeroed();ok(instance.component.getBusInfo(0,dir,0,&mut info),"bus info")?;
        if dir==1&&instrument&&info.channelCount==1{output_channels=1;}else if info.channelCount!=2{return Err("Unsupported VST3 audio channel count".into());}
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
        let mut output=AudioBusBuffers{numChannels:output_channels,silenceFlags:0,__field0:AudioBusBuffers__type0{channelBuffers32:bp.as_mut_ptr()}};
        let mut data:ProcessData=std::mem::zeroed();data.processMode=mode;data.symbolicSampleSize=0;data.numSamples=N as i32;data.numInputs=inputs;data.numOutputs=1;
        data.inputs=if instrument{ptr::null_mut()}else{&mut input};data.outputs=&mut output;data.inputEvents=if instrument{events.as_ptr()}else{ptr::null_mut()};
        let values=block_values(settings,frame,&mut cursor);
        let parameter_changes=if values.is_empty(){None}else{Some(changes(&values)?)};
        if let Some(c)=&parameter_changes{data.inputParameterChanges=c.as_ptr();}
        ok(p.process(&mut data),"process")?;
        if p.getLatencySamples()as usize!=delay{return Err("Dynamic VST3 latency unsupported".into());}
        let mut result=[[0.;2];N];
        for i in 0..N{for ch in 0..2{let source=ch.min(output_channels as usize-1);let x=if output.silenceFlags&(1<<source)!=0{0.}else{b[source][i]};if !x.is_finite(){return Err("Non-finite VST3 output".into());}result[i][ch]=x.clamp(-1.,1.);}}
        frame=frame.checked_add(N as u64).ok_or("VST3 sample clock overflow")?;pending=next(delay,Some(&result))?;
    }
    ok(p.setProcessing(0),"stop processing")?;instance.processing=false;
    ok(instance.component.setActive(0),"deactivate")?;instance.active=false;Ok(())
}
/// # Safety
/// Trusted native worker only.
pub unsafe fn process(path:&Path,index:i32,id:&str,pcm:&[[i16;2]],wet:f32)->Result<Vec<[i16;2]>,String>{
    if pcm.is_empty()||pcm.len()>super::media::MAX_AUDIO_FRAMES||!wet.is_finite()||!(0.0..=1.).contains(&wet){return Err("Invalid VST3 render request".into());}
    let settings=Settings{plugin_id:id.into(),values:Vec::new(),wet:wet as f64,native_state:None,automation:Vec::new()};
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

#[cfg(test)]mod automation_tests{
    use super::*;use crate::clap_effect::AutomationPoint;
    fn settings()->Settings{Settings{plugin_id:"00112233445566778899aabbccddeeff".into(),values:vec![(17,0.5)],wet:1.,native_state:None,
        automation:vec![AutomationPoint{frame:0,id:17,value:0.25},AutomationPoint{frame:255,id:17,value:0.75},AutomationPoint{frame:256,id:17,value:1.}]}}
    #[test]fn offsets_and_queue_override(){
        let s=settings();validate_settings(&s,false).unwrap();let mut cursor=0;
        let values=block_values(&s,0,&mut cursor);let c=changes(&values).unwrap();
        unsafe{assert_eq!(c.getParameterCount(),1);let raw=c.getParameterData(0);assert!(!raw.is_null());let q=&*raw;
            let mut offset=0;let mut value=0.;
            assert_eq!(((*q.vtbl).getPointCount)(raw),2);
            assert_eq!(((*q.vtbl).getPoint)(raw,0,&mut offset,&mut value),kResultOk);assert_eq!((offset,value),(0,0.25));
            assert_eq!(((*q.vtbl).getPoint)(raw,1,&mut offset,&mut value),kResultOk);assert_eq!((offset,value),(255,0.75));}
        assert_eq!(block_values(&s,256,&mut cursor),vec![(17,0,1.)]);assert!(block_values(&s,512,&mut cursor).is_empty());
    }
    #[test]fn envelope_and_validation(){
        let state=pack_state(vec![1,2],Some(vec![3,4])).unwrap();assert_eq!(unpack_state(&state).unwrap(),(vec![1,2],Some(vec![3,4])));
        assert_eq!(unpack_state(&STANDARD.encode([7,8])).unwrap(),(vec![7,8],None));
        assert!(unpack_state(&STANDARD.encode(STATE_MAGIC)).is_err());
        assert!(pack_state(vec![0;STATE_LIMIT],None).is_err());
        let mut s=settings();s.automation.swap(0,1);assert!(validate_settings(&s,false).is_err());
        let mut s=settings();s.automation[0].value=1.1;assert!(validate_settings(&s,false).is_err());
        let mut s=settings();s.automation.push(s.automation.last().unwrap().clone());assert!(validate_settings(&s,false).is_err());
    }
}

#[cfg(test)]mod host_message_tests{
    use super::*;
    #[test]fn host_factory_message_and_attribute_roundtrip(){unsafe{
        let host=ComWrapper::new(Host).to_com_ptr::<IHostApplication>().unwrap();
        let mut cid:TUID=IMessage::IID.map(|b|b as i8);let mut iid=cid;let mut raw=ptr::null_mut();
        assert_eq!(host.createInstance(&mut cid,&mut iid,&mut raw),kResultOk);
        let msg=ComPtr::<IMessage>::from_raw(raw.cast()).unwrap();
        msg.setMessageID(b"test\0".as_ptr().cast());assert_eq!(std::ffi::CStr::from_ptr(msg.getMessageID()).to_bytes(),b"test");
        let attrs=vst3::ComRef::from_raw(msg.getAttributes()).unwrap();let key=b"value\0".as_ptr().cast();
        assert_eq!(attrs.setInt(key,17),kResultOk);let mut i=0;assert_eq!(attrs.getInt(key,&mut i),kResultOk);assert_eq!(i,17);
        assert_eq!(attrs.setFloat(key,0.75),kResultOk);let mut n=0.;assert_eq!(attrs.getFloat(key,&mut n),kResultOk);assert_eq!(n,0.75);
        assert_eq!(attrs.getInt(key,&mut i),kResultFalse);
        let text=[65u16,66,0];let mut out=[0u16;3];assert_eq!(attrs.setString(key,text.as_ptr()),kResultOk);
        assert_eq!(attrs.getString(key,out.as_mut_ptr(),6),kResultOk);assert_eq!(out,text);
        let b=[1u8,2,3,4];assert_eq!(attrs.setBinary(key,b.as_ptr().cast(),4),kResultOk);
        let mut p=ptr::null();let mut size=0;assert_eq!(attrs.getBinary(key,&mut p,&mut size),kResultOk);assert_eq!(size,4);assert_eq!(std::slice::from_raw_parts(p.cast::<u8>(),4),b);
        assert_eq!(attrs.setBinary(key,b.as_ptr().cast(),1024*1024+1),kInvalidArgument);
        let mut bad=[0i8;16];let mut raw=ptr::null_mut();assert_eq!(host.createInstance(&mut bad,&mut iid,&mut raw),kNoInterface);assert!(raw.is_null());
    }}
}
