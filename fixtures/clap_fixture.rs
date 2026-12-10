//! Original, deterministic test-only CLAP stereo gain effect.
use clap_sys::{entry::clap_plugin_entry,version::CLAP_VERSION,plugin::{clap_plugin,clap_plugin_descriptor},host::clap_host,
factory::plugin_factory::clap_plugin_factory,ext::audio_ports::{clap_plugin_audio_ports,clap_audio_port_info},process::{clap_process,clap_process_status,CLAP_PROCESS_CONTINUE,CLAP_PROCESS_ERROR}};
use std::{ffi::{c_char,c_void,CStr},ptr};
use clap_sys::{ext::params::{clap_plugin_params,clap_param_info,CLAP_PARAM_IS_AUTOMATABLE},events::{clap_input_events,clap_output_events,clap_event_param_value,CLAP_EVENT_PARAM_VALUE,CLAP_CORE_EVENT_SPACE_ID}};
const ID:&[u8]=b"org.rgm.fixture.gain\0";
unsafe extern "C" fn entry_init(_: *const c_char)->bool{true}
unsafe extern "C" fn entry_deinit(){}
unsafe extern "C" fn entry_factory(id:*const c_char)->*const c_void{if CStr::from_ptr(id).to_bytes()==b"clap.plugin-factory"{ptr::addr_of!(FACTORY).cast()}else{ptr::null()}}
static mut FEATURES:[*const c_char;3]=[b"audio-effect\0".as_ptr().cast(),b"stereo\0".as_ptr().cast(),ptr::null()];
static mut DESC:clap_plugin_descriptor=clap_plugin_descriptor{clap_version:CLAP_VERSION,id:ID.as_ptr().cast(),name:b"RGm Fixture Gain\0".as_ptr().cast(),vendor:b"RGm\0".as_ptr().cast(),url:b"\0".as_ptr().cast(),manual_url:b"\0".as_ptr().cast(),support_url:b"\0".as_ptr().cast(),version:b"1\0".as_ptr().cast(),description:b"Test-only half gain\0".as_ptr().cast(),features:ptr::addr_of!(FEATURES).cast()};
unsafe extern "C" fn count(_: *const clap_plugin_factory)->u32{1}
unsafe extern "C" fn descriptor(_: *const clap_plugin_factory,i:u32)->*const clap_plugin_descriptor{if i==0{ptr::addr_of!(DESC)}else{ptr::null()}}
struct Lifecycle{initialized:bool,active:bool,started:bool,gain:f64}
unsafe fn state(p:*const clap_plugin)->&'static mut Lifecycle{&mut *((*p).plugin_data as *mut Lifecycle)}
unsafe extern "C" fn init(p:*const clap_plugin)->bool{state(p).initialized=true;true}
unsafe extern "C" fn destroy(p:*const clap_plugin){let p=Box::from_raw(p as *mut clap_plugin);drop(Box::from_raw(p.plugin_data as *mut Lifecycle));}
unsafe extern "C" fn activate(p:*const clap_plugin,rate:f64,min:u32,max:u32)->bool{let s=state(p);s.active=s.initialized&&rate==44100.&&min==1&&max==256;s.active}
unsafe extern "C" fn deactivate(p:*const clap_plugin){state(p).active=false;}
unsafe extern "C" fn start(p:*const clap_plugin)->bool{let s=state(p);s.started=s.active;s.started}
unsafe extern "C" fn stop(p:*const clap_plugin){state(p).started=false;}
unsafe extern "C" fn reset(_: *const clap_plugin){}
unsafe extern "C" fn process(p:*const clap_plugin,q:*const clap_process)->clap_process_status{
    if !state(p).started{return CLAP_PROCESS_ERROR;}let q=&*q;
    if q.audio_inputs_count!=1||q.audio_outputs_count!=1{return CLAP_PROCESS_ERROR;}
    if let Some(e)=q.in_events.as_ref(){apply_events(p,e);}
    let gain=state(p).gain as f32;
    let a=&*q.audio_inputs;let b=&mut *q.audio_outputs;
    for ch in 0..2{let input=*a.data32.add(ch);let output=*b.data32.add(ch);for i in 0..q.frames_count as usize{*output.add(i)=*input.add(i)*gain;}}
    CLAP_PROCESS_CONTINUE
}
unsafe extern "C" fn port_count(_: *const clap_plugin,_:bool)->u32{1}
unsafe extern "C" fn port_get(_: *const clap_plugin,i:u32,input:bool,info:*mut clap_audio_port_info)->bool{if i!=0{return false;}let x=&mut *info;*x=std::mem::zeroed();x.id=if input{0}else{1};x.channel_count=2;x.port_type=b"stereo\0".as_ptr().cast();x.in_place_pair=u32::MAX;true}
static mut PORTS:clap_plugin_audio_ports=clap_plugin_audio_ports{count:Some(port_count),get:Some(port_get)};
unsafe fn apply_events(p:*const clap_plugin,e:&clap_input_events){let n=e.size.unwrap()(e);for i in 0..n{let h=e.get.unwrap()(e,i);if !h.is_null()&&(*h).space_id==CLAP_CORE_EVENT_SPACE_ID&&(*h).type_==CLAP_EVENT_PARAM_VALUE{let v=&*(h as *const clap_event_param_value);if v.param_id==17{state(p).gain=v.value.clamp(0.,2.);}}}}
unsafe extern "C" fn param_count(_: *const clap_plugin)->u32{1}
unsafe extern "C" fn param_info(_: *const clap_plugin,i:u32,out:*mut clap_param_info)->bool{
    if i!=0{return false;}let q=&mut *out;*q=std::mem::zeroed();q.id=17;q.flags=CLAP_PARAM_IS_AUTOMATABLE;q.min_value=0.;q.max_value=2.;q.default_value=0.5;
    for (i,b) in b"Gain".iter().enumerate(){q.name[i]=*b as c_char;}true
}
unsafe extern "C" fn param_value(p:*const clap_plugin,id:u32,out:*mut f64)->bool{if id!=17{return false;}*out=state(p).gain;true}
unsafe extern "C" fn flush(p:*const clap_plugin,input:*const clap_input_events,_:*const clap_output_events){if let Some(i)=input.as_ref(){apply_events(p,i);}}
static mut PARAMS:clap_plugin_params=clap_plugin_params{count:Some(param_count),get_info:Some(param_info),get_value:Some(param_value),value_to_text:None,text_to_value:None,flush:Some(flush)};
unsafe extern "C" fn extension(_: *const clap_plugin,id:*const c_char)->*const c_void{match CStr::from_ptr(id).to_bytes(){b"clap.audio-ports"=>ptr::addr_of!(PORTS).cast(),b"clap.params"=>ptr::addr_of!(PARAMS).cast(),_=>ptr::null()}}
unsafe extern "C" fn main_thread(_: *const clap_plugin){}
unsafe extern "C" fn create(_: *const clap_plugin_factory,_:*const clap_host,id:*const c_char)->*const clap_plugin{
    if CStr::from_ptr(id).to_bytes_with_nul()!=ID{return ptr::null();}
    let data=Box::into_raw(Box::new(Lifecycle{initialized:false,active:false,started:false,gain:0.5})).cast();
    Box::into_raw(Box::new(clap_plugin{desc:ptr::addr_of!(DESC),plugin_data:data,init:Some(init),destroy:Some(destroy),activate:Some(activate),deactivate:Some(deactivate),start_processing:Some(start),stop_processing:Some(stop),reset:Some(reset),process:Some(process),get_extension:Some(extension),on_main_thread:Some(main_thread)}))
}
static mut FACTORY:clap_plugin_factory=clap_plugin_factory{get_plugin_count:Some(count),get_plugin_descriptor:Some(descriptor),create_plugin:Some(create)};
#[no_mangle]
pub static clap_entry:clap_plugin_entry=clap_plugin_entry{clap_version:CLAP_VERSION,init:Some(entry_init),deinit:Some(entry_deinit),get_factory:Some(entry_factory)};
