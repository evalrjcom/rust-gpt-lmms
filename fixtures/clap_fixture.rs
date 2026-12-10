//! Original, deterministic test-only CLAP stereo gain effect.
use clap_sys::{entry::clap_plugin_entry,version::CLAP_VERSION,plugin::{clap_plugin,clap_plugin_descriptor},host::clap_host,
factory::plugin_factory::clap_plugin_factory,ext::audio_ports::{clap_plugin_audio_ports,clap_audio_port_info},process::{clap_process,clap_process_status,CLAP_PROCESS_CONTINUE,CLAP_PROCESS_ERROR}};
use std::{ffi::{c_char,c_void,CStr},ptr};
use clap_sys::{ext::params::{clap_plugin_params,clap_param_info,CLAP_PARAM_IS_AUTOMATABLE},events::{clap_input_events,clap_output_events,clap_event_param_value,CLAP_EVENT_PARAM_VALUE,CLAP_CORE_EVENT_SPACE_ID}};
use clap_sys::{ext::{state::clap_plugin_state,latency::clap_plugin_latency},stream::{clap_istream,clap_ostream}};
use clap_sys::{events::{clap_event_note,clap_event_midi,CLAP_EVENT_MIDI,CLAP_EVENT_NOTE_ON,CLAP_EVENT_NOTE_OFF},ext::note_ports::{clap_plugin_note_ports,clap_note_port_info,CLAP_NOTE_DIALECT_MIDI}};
const INSTRUMENT_ID:&[u8]=b"org.rgm.fixture.instrument\0";
const DELAY:usize=7;
const ID:&[u8]=b"org.rgm.fixture.gain\0";
unsafe extern "C" fn entry_init(_: *const c_char)->bool{true}
unsafe extern "C" fn entry_deinit(){}
unsafe extern "C" fn entry_factory(id:*const c_char)->*const c_void{if CStr::from_ptr(id).to_bytes()==b"clap.plugin-factory"{ptr::addr_of!(FACTORY).cast()}else{ptr::null()}}
static mut FEATURES:[*const c_char;3]=[b"audio-effect\0".as_ptr().cast(),b"stereo\0".as_ptr().cast(),ptr::null()];
static mut DESC:clap_plugin_descriptor=clap_plugin_descriptor{clap_version:CLAP_VERSION,id:ID.as_ptr().cast(),name:b"RGm Fixture Gain\0".as_ptr().cast(),vendor:b"RGm\0".as_ptr().cast(),url:b"\0".as_ptr().cast(),manual_url:b"\0".as_ptr().cast(),support_url:b"\0".as_ptr().cast(),version:b"1\0".as_ptr().cast(),description:b"Test-only half gain\0".as_ptr().cast(),features:ptr::addr_of!(FEATURES).cast()};
static mut INST_FEATURES:[*const c_char;3]=[b"instrument\0".as_ptr().cast(),b"stereo\0".as_ptr().cast(),ptr::null()];
static mut INST_DESC:clap_plugin_descriptor=clap_plugin_descriptor{clap_version:CLAP_VERSION,id:INSTRUMENT_ID.as_ptr().cast(),name:b"RGM Fixture Instrument\0".as_ptr().cast(),vendor:b"RGM\0".as_ptr().cast(),url:b"\0".as_ptr().cast(),manual_url:b"\0".as_ptr().cast(),support_url:b"\0".as_ptr().cast(),version:b"1\0".as_ptr().cast(),description:b"Test-only note generator\0".as_ptr().cast(),features:ptr::addr_of!(INST_FEATURES).cast()};
unsafe extern "C" fn count(_: *const clap_plugin_factory)->u32{2}
unsafe extern "C" fn descriptor(_: *const clap_plugin_factory,i:u32)->*const clap_plugin_descriptor{match i{0=>ptr::addr_of!(DESC),1=>ptr::addr_of!(INST_DESC),_=>ptr::null()}}
struct Lifecycle{host:*const clap_host,gui_created:bool,timer:Option<u32>,initialized:bool,active:bool,started:bool,gain:f64,delay:[[f32;2];DELAY],pos:usize,instrument:bool,voices:[f32;128]}
unsafe fn state(p:*const clap_plugin)->&'static mut Lifecycle{&mut *((*p).plugin_data as *mut Lifecycle)}
unsafe extern "C" fn init(p:*const clap_plugin)->bool{state(p).initialized=true;true}
unsafe extern "C" fn destroy(p:*const clap_plugin){let p=Box::from_raw(p as *mut clap_plugin);drop(Box::from_raw(p.plugin_data as *mut Lifecycle));}
unsafe extern "C" fn activate(p:*const clap_plugin,rate:f64,min:u32,max:u32)->bool{let s=state(p);s.delay=[[0.;2];DELAY];s.pos=0;s.voices=[0.;128];s.active=s.initialized&&rate==44100.&&min==1&&max==256;s.active}
unsafe extern "C" fn deactivate(p:*const clap_plugin){state(p).active=false;}
unsafe extern "C" fn start(p:*const clap_plugin)->bool{let s=state(p);s.started=s.active;s.started}
unsafe extern "C" fn stop(p:*const clap_plugin){state(p).started=false;}
unsafe extern "C" fn reset(_: *const clap_plugin){}
unsafe extern "C" fn process(p:*const clap_plugin,q:*const clap_process)->clap_process_status{
    if !state(p).started{return CLAP_PROCESS_ERROR;}let q=&*q;
    if state(p).instrument{return instrument_process(p,q);}
    if q.audio_inputs_count!=1||q.audio_outputs_count!=1{return CLAP_PROCESS_ERROR;}
    let s=state(p);let e=&*q.in_events;let n=e.size.unwrap()(e);let mut at=0;
    let a=&*q.audio_inputs;let b=&mut *q.audio_outputs;
    for i in 0..q.frames_count as usize{
        while at<n{let h=e.get.unwrap()(e,at);if h.is_null(){return CLAP_PROCESS_ERROR;}if (*h).time>i as u32{break;}
            if (*h).space_id==CLAP_CORE_EVENT_SPACE_ID&&(*h).type_==CLAP_EVENT_PARAM_VALUE{let v=&*(h as *const clap_event_param_value);if v.param_id==17{s.gain=v.value.clamp(0.,2.);}}at+=1;
        }
        for ch in 0..2{let input=*a.data32.add(ch);let output=*b.data32.add(ch);*output.add(i)=s.delay[s.pos][ch];s.delay[s.pos][ch]=*input.add(i)*s.gain as f32;}s.pos=(s.pos+1)%DELAY;
    }
    CLAP_PROCESS_CONTINUE
}
unsafe fn instrument_process(p:*const clap_plugin,q:&clap_process)->clap_process_status{
    if q.audio_inputs_count!=0||q.audio_outputs_count!=1{return CLAP_PROCESS_ERROR;}
    let b=&mut *q.audio_outputs;if b.channel_count!=1{return CLAP_PROCESS_ERROR;}let e=&*q.in_events;let count=e.size.unwrap()(e);let mut at=0;
    let s=state(p);
    for i in 0..q.frames_count{
        while at<count{let h=e.get.unwrap()(e,at);if h.is_null(){return CLAP_PROCESS_ERROR;}if (*h).time>i{break;}
            if (*h).space_id==CLAP_CORE_EVENT_SPACE_ID&&(*h).type_==CLAP_EVENT_MIDI{let n=&*(h as *const clap_event_midi);if n.data[1]<128{s.voices[n.data[1]as usize]=if n.data[0]&0xf0==0x90{n.data[2]as f32/127.*0.25}else{0.};}}
            if (*h).space_id==CLAP_CORE_EVENT_SPACE_ID&&(*h).type_==CLAP_EVENT_PARAM_VALUE{let v=&*(h as *const clap_event_param_value);if v.param_id==17{s.gain=v.value.clamp(0.,2.);}}
            at+=1;
        }
        let amp=(s.voices.iter().sum::<f32>()*s.gain as f32*2.).min(0.9);let v=if (q.steady_time+i as i64)%2==0{amp}else{-amp};
        *(*b.data32).add(i as usize)=v;
    }CLAP_PROCESS_CONTINUE
}
unsafe extern "C" fn port_count(p: *const clap_plugin,input:bool)->u32{if state(p).instrument&&input{0}else{1}}
unsafe extern "C" fn port_get(p: *const clap_plugin,i:u32,input:bool,info:*mut clap_audio_port_info)->bool{if i!=0{return false;}let x=&mut *info;*x=std::mem::zeroed();x.id=if input{0}else{1};x.channel_count=if state(p).instrument{1}else{2};x.port_type=if state(p).instrument{b"mono\0".as_ptr().cast()}else{b"stereo\0".as_ptr().cast()};x.in_place_pair=u32::MAX;true}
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
unsafe extern "C" fn save(p:*const clap_plugin,out:*const clap_ostream)->bool{let b=state(p).gain.to_le_bytes();(*out).write.unwrap()(out,b.as_ptr().cast(),8)==8}
unsafe extern "C" fn load(p:*const clap_plugin,input:*const clap_istream)->bool{
    let mut b=[0u8;8];let mut pos=0;while pos<8{let n=(*input).read.unwrap()(input,b[pos..].as_mut_ptr().cast(),(8-pos)as u64);if n<=0||n as usize>8-pos{return false;}pos+=n as usize;}
    let gain=f64::from_le_bytes(b);if !gain.is_finite()||!(0.0..=2.).contains(&gain){return false;}state(p).gain=gain;true
}
static mut STATE:clap_plugin_state=clap_plugin_state{save:Some(save),load:Some(load)};
unsafe extern "C" fn latency(p: *const clap_plugin)->u32{if state(p).instrument{0}else{DELAY as u32}}
static mut LATENCY:clap_plugin_latency=clap_plugin_latency{get:Some(latency)};
unsafe extern "C" fn note_count(p:*const clap_plugin,input:bool)->u32{if state(p).instrument&&input{1}else{0}}
unsafe extern "C" fn note_info(p:*const clap_plugin,i:u32,input:bool,out:*mut clap_note_port_info)->bool{if i!=0||!input||!state(p).instrument{return false;}let n=&mut *out;*n=std::mem::zeroed();n.id=0;n.supported_dialects=CLAP_NOTE_DIALECT_MIDI;n.preferred_dialect=CLAP_NOTE_DIALECT_MIDI;true}
static mut NOTE_PORTS:clap_plugin_note_ports=clap_plugin_note_ports{count:Some(note_count),get:Some(note_info)};
unsafe extern "C" fn extension(_: *const clap_plugin,id:*const c_char)->*const c_void{match CStr::from_ptr(id).to_bytes(){b"clap.gui"=>ptr::addr_of!(GUI).cast(),b"clap.timer-support"=>ptr::addr_of!(GUI_TIMER).cast(),b"clap.note-ports"=>ptr::addr_of!(NOTE_PORTS).cast(),b"clap.audio-ports"=>ptr::addr_of!(PORTS).cast(),b"clap.params"=>ptr::addr_of!(PARAMS).cast(),b"clap.state"=>ptr::addr_of!(STATE).cast(),b"clap.latency"=>ptr::addr_of!(LATENCY).cast(),_=>ptr::null()}}
unsafe extern "C" fn main_thread(_: *const clap_plugin){}
unsafe extern "C" fn create(_: *const clap_plugin_factory,host:*const clap_host,id:*const c_char)->*const clap_plugin{
    let name=CStr::from_ptr(id).to_bytes_with_nul();let instrument=name==INSTRUMENT_ID;if !instrument&&name!=ID{return ptr::null();}
    let data=Box::into_raw(Box::new(Lifecycle{host,gui_created:false,timer:None,initialized:false,active:false,started:false,gain:0.5,delay:[[0.;2];DELAY],pos:0,instrument,voices:[0.;128]})).cast();
    Box::into_raw(Box::new(clap_plugin{desc:if instrument{ptr::addr_of!(INST_DESC)}else{ptr::addr_of!(DESC)},plugin_data:data,init:Some(init),destroy:Some(destroy),activate:Some(activate),deactivate:Some(deactivate),start_processing:Some(start),stop_processing:Some(stop),reset:Some(reset),process:Some(process),get_extension:Some(extension),on_main_thread:Some(main_thread)}))
}
static mut FACTORY:clap_plugin_factory=clap_plugin_factory{get_plugin_count:Some(count),get_plugin_descriptor:Some(descriptor),create_plugin:Some(create)};
#[no_mangle]
pub static clap_entry:clap_plugin_entry=clap_plugin_entry{clap_version:CLAP_VERSION,init:Some(entry_init),deinit:Some(entry_deinit),get_factory:Some(entry_factory)};

// No real OS window: deterministic ABI fixture exercises GUI creation,
// timer registration, main-thread callback, close acknowledgement and state.
use clap_sys::ext::{gui::{clap_plugin_gui,clap_host_gui},timer_support::{clap_plugin_timer_support,clap_host_timer_support}};
unsafe fn host_ext(p:*const clap_plugin,id:&[u8])->*const c_void{let h=state(p).host;(*h).get_extension.unwrap()(h,id.as_ptr().cast())}
unsafe extern "C" fn gui_supported(_: *const clap_plugin,_:*const c_char,floating:bool)->bool{floating}
unsafe extern "C" fn gui_create(p:*const clap_plugin,_:*const c_char,floating:bool)->bool{let s=state(p);if !floating||s.active||s.gui_created{return false;}s.gui_created=true;true}
unsafe extern "C" fn gui_destroy(p:*const clap_plugin){let h=state(p).host;if let Some(id)=state(p).timer.take(){let ext=host_ext(p,b"clap.timer-support\0")as *const clap_host_timer_support;if !ext.is_null(){let _=(*ext).unregister_timer.unwrap()(h,id);}}state(p).gui_created=false;}
unsafe extern "C" fn gui_show(p:*const clap_plugin)->bool{
    if !state(p).gui_created{return false;}let h=state(p).host;let ext=host_ext(p,b"clap.timer-support\0")as *const clap_host_timer_support;
    if ext.is_null(){return false;}let mut id=0;if !(*ext).register_timer.unwrap()(h,10,&mut id){return false;}state(p).timer=Some(id);true
}
unsafe extern "C" fn gui_hide(p:*const clap_plugin)->bool{state(p).gui_created}
unsafe extern "C" fn gui_timer(p:*const clap_plugin,id:u32){
    if state(p).timer!=Some(id)||!state(p).gui_created{return;}
    state(p).gain=0.75;let h=state(p).host;let ext=host_ext(p,b"clap.gui\0")as *const clap_host_gui;
    if !ext.is_null(){(*ext).closed.unwrap()(h,true);}
}
static mut GUI_TIMER:clap_plugin_timer_support=clap_plugin_timer_support{on_timer:Some(gui_timer)};
static mut GUI:clap_plugin_gui=clap_plugin_gui{is_api_supported:Some(gui_supported),get_preferred_api:None,create:Some(gui_create),destroy:Some(gui_destroy),set_scale:None,get_size:None,can_resize:None,get_resize_hints:None,adjust_size:None,set_size:None,set_parent:None,set_transient:None,suggest_title:None,show:Some(gui_show),hide:Some(gui_hide)};
