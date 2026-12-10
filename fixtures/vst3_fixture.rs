//! Original test-only VST3 stereo gain with five frames of latency.
#![allow(non_snake_case)]
use vst3::{Class,ComWrapper,Interface,Steinberg::{*,Vst::*}};
use std::{ffi::c_void,cell::{Cell,RefCell},ptr};
const CID:TUID=[42,11,23,34,45,56,67,78,89,90,12,23,34,45,56,67];
struct Factory;
impl Class for Factory{type Interfaces=(IPluginFactory,);}
fn copy_field(dst:&mut [i8],src:&[u8]){for (a,&b) in dst.iter_mut().zip(src){*a=b as i8;}}
impl IPluginFactoryTrait for Factory{
    unsafe fn getFactoryInfo(&self,info:*mut PFactoryInfo)->tresult{if info.is_null(){return kInvalidArgument;}*info=std::mem::zeroed();copy_field(&mut (*info).vendor,b"RGM test fixture");kResultOk}
    unsafe fn countClasses(&self)->i32{1}
    unsafe fn getClassInfo(&self,i:i32,out:*mut PClassInfo)->tresult{if i!=0||out.is_null(){return kInvalidArgument;}*out=std::mem::zeroed();(*out).cid=CID;(*out).cardinality=1;copy_field(&mut (*out).name,b"RGM VST3 Gain");copy_field(&mut (*out).category,b"Audio Module Class");kResultOk}
    unsafe fn createInstance(&self,cid:FIDString,iid:FIDString,out:*mut *mut c_void)->tresult{
        if out.is_null(){return kInvalidArgument;}*out=ptr::null_mut();
        if cid.is_null()||iid.is_null()||*(cid as *const TUID)!=CID||*(iid as *const TUID)!=IComponent::IID{return kNoInterface;}
        let p=ComWrapper::new(Effect::new()).to_com_ptr::<IComponent>().unwrap();*out=p.into_raw().cast();kResultOk
    }
}
struct Effect{initialized:Cell<bool>,active:Cell<bool>,processing:Cell<bool>,buses:Cell<u8>,delay:RefCell<([[f32;2];5],usize)>}
impl Effect{fn new()->Self{Self{initialized:Cell::new(false),active:Cell::new(false),processing:Cell::new(false),buses:Cell::new(0),delay:RefCell::new(([[0.;2];5],0))}}}
impl Class for Effect{type Interfaces=(IComponent,IAudioProcessor);}
impl IPluginBaseTrait for Effect{
    unsafe fn initialize(&self,host:*mut FUnknown)->tresult{if host.is_null()||self.initialized.replace(true){kResultFalse}else{kResultOk}}
    unsafe fn terminate(&self)->tresult{if self.active.get()||self.processing.get(){return kResultFalse;}self.initialized.set(false);kResultOk}
}
impl IComponentTrait for Effect{
    unsafe fn getControllerClassId(&self,_:*mut TUID)->tresult{kNotImplemented}
    unsafe fn setIoMode(&self,_:IoMode)->tresult{kResultOk}
    unsafe fn getBusCount(&self,t:MediaType,d:BusDirection)->i32{if t==0&&(0..=1).contains(&d){1}else{0}}
    unsafe fn getBusInfo(&self,t:MediaType,d:BusDirection,i:i32,b:*mut BusInfo)->tresult{
        if t!=0||!(0..=1).contains(&d)||i!=0||b.is_null(){return kInvalidArgument;}*b=std::mem::zeroed();(*b).channelCount=2;(*b).mediaType=t;(*b).direction=d;kResultOk
    }
    unsafe fn getRoutingInfo(&self,_:*mut RoutingInfo,_:*mut RoutingInfo)->tresult{kNotImplemented}
    unsafe fn activateBus(&self,t:MediaType,d:BusDirection,i:i32,on:TBool)->tresult{if t!=0||!(0..=1).contains(&d)||i!=0{return kInvalidArgument;}let bit=1u8<<d;self.buses.set(if on!=0{self.buses.get()|bit}else{self.buses.get()&!bit});kResultOk}
    unsafe fn setActive(&self,on:TBool)->tresult{
        if on!=0&&(!self.initialized.get()||self.buses.get()!=3){return kResultFalse;}
        if on==0&&self.processing.get(){return kResultFalse;}
        self.active.set(on!=0);if on!=0{*self.delay.borrow_mut()=([[0.;2];5],0);}kResultOk
    }
    unsafe fn setState(&self,_:*mut IBStream)->tresult{kNotImplemented}
    unsafe fn getState(&self,_:*mut IBStream)->tresult{kNotImplemented}
}
impl IAudioProcessorTrait for Effect{
    unsafe fn setBusArrangements(&self,a:*mut SpeakerArrangement,ni:i32,b:*mut SpeakerArrangement,no:i32)->tresult{if ni==1&&no==1&&!a.is_null()&&!b.is_null()&&*a==3&&*b==3{kResultOk}else{kResultFalse}}
    unsafe fn getBusArrangement(&self,_:BusDirection,i:i32,a:*mut SpeakerArrangement)->tresult{if i!=0||a.is_null(){return kInvalidArgument;}*a=3;kResultOk}
    unsafe fn canProcessSampleSize(&self,s:i32)->tresult{if s==0{kResultOk}else{kResultFalse}}
    unsafe fn getLatencySamples(&self)->u32{5}
    unsafe fn setupProcessing(&self,s:*mut ProcessSetup)->tresult{if s.is_null()||(*s).sampleRate!=44100.||(*s).maxSamplesPerBlock!=256||(*s).symbolicSampleSize!=0{kResultFalse}else{kResultOk}}
    unsafe fn setProcessing(&self,on:TBool)->tresult{if on!=0&&!self.active.get(){return kResultFalse;}self.processing.set(on!=0);kResultOk}
    unsafe fn process(&self,p:*mut ProcessData)->tresult{
        if p.is_null()||!self.processing.get(){return kResultFalse;}let p=&mut *p;
        if p.numInputs!=1||p.numOutputs!=1||p.numSamples<1||p.numSamples>256{return kInvalidArgument;}
        let a=(*p.inputs).__field0.channelBuffers32;let b=(*p.outputs).__field0.channelBuffers32;let mut state=self.delay.borrow_mut();
        for i in 0..p.numSamples as usize{let pos=state.1;for ch in 0..2{*(*b.add(ch)).add(i)=state.0[pos][ch];state.0[pos][ch]=*(*a.add(ch)).add(i)*0.5;}state.1=(pos+1)%5;}
        (*p.outputs).silenceFlags=0;kResultOk
    }
    unsafe fn getTailSamples(&self)->u32{0}
}
#[no_mangle]pub extern "system" fn GetPluginFactory()->*mut IPluginFactory{ComWrapper::new(Factory).to_com_ptr::<IPluginFactory>().unwrap().into_raw()}
#[cfg(target_os="linux")]#[no_mangle]pub extern "C" fn ModuleEntry(_: *mut c_void)->bool{true}
#[cfg(target_os="linux")]#[no_mangle]pub extern "C" fn ModuleExit()->bool{true}
#[cfg(target_os="windows")]#[no_mangle]pub extern "system" fn InitDll()->bool{true}
#[cfg(target_os="windows")]#[no_mangle]pub extern "system" fn ExitDll()->bool{true}
