//! Original test-only VST3 stereo gain with five frames of latency.
#![allow(non_snake_case)]
use vst3::{Class,ComWrapper,Interface,Steinberg::{*,Vst::*}};
use std::{ffi::c_void,cell::{Cell,RefCell},ptr};
const INST:TUID=[43,11,23,34,45,56,67,78,89,90,12,23,34,45,56,67];
const CID:TUID=[42,11,23,34,45,56,67,78,89,90,12,23,34,45,56,67];
struct Factory;
impl Class for Factory{type Interfaces=(IPluginFactory,);}
fn copy_field(dst:&mut [i8],src:&[u8]){for (a,&b) in dst.iter_mut().zip(src){*a=b as i8;}}
impl IPluginFactoryTrait for Factory{
    unsafe fn getFactoryInfo(&self,info:*mut PFactoryInfo)->tresult{if info.is_null(){return kInvalidArgument;}*info=std::mem::zeroed();copy_field(&mut (*info).vendor,b"RGM test fixture");kResultOk}
    unsafe fn countClasses(&self)->i32{2}
    unsafe fn getClassInfo(&self,i:i32,out:*mut PClassInfo)->tresult{if !(0..=1).contains(&i)||out.is_null(){return kInvalidArgument;}*out=std::mem::zeroed();(*out).cid=if i==0{CID}else{INST};(*out).cardinality=1;copy_field(&mut (*out).name,if i==0{b"RGM VST3 Gain"}else{b"RGM VST3 Instrument"});copy_field(&mut (*out).category,b"Audio Module Class");kResultOk}
    unsafe fn createInstance(&self,cid:FIDString,iid:FIDString,out:*mut *mut c_void)->tresult{
        if out.is_null(){return kInvalidArgument;}*out=ptr::null_mut();
        if cid.is_null()||iid.is_null()||!([CID,INST].contains(&*(cid as *const TUID)))||std::slice::from_raw_parts(iid.cast::<u8>(),16)!=IComponent::IID.as_slice(){return kNoInterface;}
        let p=ComWrapper::new(Effect::new(*(cid as *const TUID)==INST)).to_com_ptr::<IComponent>().unwrap();*out=p.into_raw().cast();kResultOk
    }
}
struct Effect{initialized:Cell<bool>,active:Cell<bool>,processing:Cell<bool>,buses:Cell<u8>,instrument:bool,gain:Cell<f32>,voices:RefCell<[f32;128]>,delay:RefCell<([[f32;2];5],usize)>}
impl Effect{fn new(instrument:bool)->Self{Self{instrument,gain:Cell::new(0.5),voices:RefCell::new([0.;128]),initialized:Cell::new(false),active:Cell::new(false),processing:Cell::new(false),buses:Cell::new(0),delay:RefCell::new(([[0.;2];5],0))}}}
impl Class for Effect{type Interfaces=(IComponent,IAudioProcessor,IEditController);}
impl IPluginBaseTrait for Effect{
    unsafe fn initialize(&self,host:*mut FUnknown)->tresult{if host.is_null()||self.initialized.replace(true){kResultFalse}else{kResultOk}}
    unsafe fn terminate(&self)->tresult{if self.active.get()||self.processing.get(){return kResultFalse;}self.initialized.set(false);kResultOk}
}
impl IComponentTrait for Effect{
    unsafe fn getControllerClassId(&self,_:*mut TUID)->tresult{kNotImplemented}
    unsafe fn setIoMode(&self,_:IoMode)->tresult{kResultOk}
    unsafe fn getBusCount(&self,t:MediaType,d:BusDirection)->i32{if t==0&&(0..=1).contains(&d)&&!(self.instrument&&d==0)||t==1&&d==0&&self.instrument{1}else{0}}
    unsafe fn getBusInfo(&self,t:MediaType,d:BusDirection,i:i32,b:*mut BusInfo)->tresult{
        if self.getBusCount(t,d)!=1||i!=0||b.is_null(){return kInvalidArgument;}*b=std::mem::zeroed();(*b).channelCount=if t==1{16}else if self.instrument{1}else{2};(*b).mediaType=t;(*b).direction=d;kResultOk
    }
    unsafe fn getRoutingInfo(&self,_:*mut RoutingInfo,_:*mut RoutingInfo)->tresult{kNotImplemented}
    unsafe fn activateBus(&self,t:MediaType,d:BusDirection,i:i32,on:TBool)->tresult{if self.getBusCount(t,d)!=1||i!=0{return kInvalidArgument;}let bit=if t==1{4}else{1u8<<d};self.buses.set(if on!=0{self.buses.get()|bit}else{self.buses.get()&!bit});kResultOk}
    unsafe fn setActive(&self,on:TBool)->tresult{
        if on!=0&&(!self.initialized.get()||self.buses.get()!=if self.instrument{6}else{3}){return kResultFalse;}
        if on==0&&self.processing.get(){return kResultFalse;}
        self.active.set(on!=0);if on!=0{*self.delay.borrow_mut()=([[0.;2];5],0);*self.voices.borrow_mut()=[0.;128];}kResultOk
    }
    unsafe fn setState(&self,s:*mut IBStream)->tresult{if s.is_null(){return kInvalidArgument;}let mut b=[0u8;4];let mut n=0;let r=((*(*s).vtbl).read)(s,b.as_mut_ptr().cast(),4,&mut n);if r!=kResultOk||n!=4{return kResultFalse;}let g=f32::from_le_bytes(b);if !g.is_finite()||!(0.0..=1.).contains(&g){return kResultFalse;}self.gain.set(g);kResultOk}
    unsafe fn getState(&self,s:*mut IBStream)->tresult{if s.is_null(){return kInvalidArgument;}let mut b=self.gain.get().to_le_bytes();let mut n=0;let r=((*(*s).vtbl).write)(s,b.as_mut_ptr().cast(),4,&mut n);if r==kResultOk&&n==4{kResultOk}else{kResultFalse}}
}
impl IAudioProcessorTrait for Effect{
    unsafe fn setBusArrangements(&self,a:*mut SpeakerArrangement,ni:i32,b:*mut SpeakerArrangement,no:i32)->tresult{if ((self.instrument&&ni==0)||(!self.instrument&&ni==1&&!a.is_null()&&*a==3))&&no==1&&!b.is_null()&&*b==if self.instrument{1<<19}else{3}{kResultOk}else{kResultFalse}}
    unsafe fn getBusArrangement(&self,_:BusDirection,i:i32,a:*mut SpeakerArrangement)->tresult{if i!=0||a.is_null(){return kInvalidArgument;}*a=if self.instrument{1<<19}else{3};kResultOk}
    unsafe fn canProcessSampleSize(&self,s:i32)->tresult{if s==0{kResultOk}else{kResultFalse}}
    unsafe fn getLatencySamples(&self)->u32{if self.instrument{0}else{5}}
    unsafe fn setupProcessing(&self,s:*mut ProcessSetup)->tresult{if s.is_null()||(*s).sampleRate!=44100.||(*s).maxSamplesPerBlock!=256||(*s).symbolicSampleSize!=0{kResultFalse}else{kResultOk}}
    unsafe fn setProcessing(&self,on:TBool)->tresult{if on!=0&&!self.active.get(){return kResultFalse;}self.processing.set(on!=0);kResultOk}
    unsafe fn process(&self,p:*mut ProcessData)->tresult{
        if p.is_null()||!self.processing.get(){return kResultFalse;}let p=&mut *p;
        if p.numInputs!=if self.instrument{0}else{1}||p.numOutputs!=1||p.numSamples<1||p.numSamples>256{return kInvalidArgument;}
        let mut param_points=Vec::<(i32,f32)>::new();
        if !p.inputParameterChanges.is_null(){let changes=p.inputParameterChanges;let n=((*(*changes).vtbl).getParameterCount)(changes);for i in 0..n{
            let q=((*(*changes).vtbl).getParameterData)(changes,i);if !q.is_null()&&((*(*q).vtbl).getParameterId)(q)==17{
                for k in 0..((*(*q).vtbl).getPointCount)(q){let mut offset=0;let mut value=0.;if ((*(*q).vtbl).getPoint)(q,k,&mut offset,&mut value)==kResultOk{param_points.push((offset,value as f32));}}
            }
        }}
        let mut param_at=0;
        let apply=|i:i32,at:&mut usize|{while *at<param_points.len()&&param_points[*at].0<=i{self.gain.set(param_points[*at].1);*at+=1;}};
        if self.instrument{
            if p.inputEvents.is_null(){return kInvalidArgument;}let list=p.inputEvents;let n=((*(*list).vtbl).getEventCount)(list);let mut events=Vec::new();
            for i in 0..n{let mut e:Event=std::mem::zeroed();if ((*(*list).vtbl).getEvent)(list,i,&mut e)!=kResultOk{return kResultFalse;}events.push(e);}
            let mut voices=self.voices.borrow_mut();let b=(*p.outputs).__field0.channelBuffers32;let mut at=0;
            for i in 0..p.numSamples{apply(i,&mut param_at);while at<events.len()&&events[at].sampleOffset<=i{let e=events[at];if e.r#type==0{let n=e.__field0.noteOn;if (0..128).contains(&n.pitch){voices[n.pitch as usize]=n.velocity;}}else if e.r#type==1{let n=e.__field0.noteOff;if (0..128).contains(&n.pitch){voices[n.pitch as usize]=0.;}}at+=1;}let x=(voices.iter().sum::<f32>()*self.gain.get()*0.5).min(1.);*(*b).add(i as usize)=x;}
            (*p.outputs).silenceFlags=0;return kResultOk;
        }
        let a=(*p.inputs).__field0.channelBuffers32;let b=(*p.outputs).__field0.channelBuffers32;let mut state=self.delay.borrow_mut();
        for i in 0..p.numSamples as usize{apply(i as i32,&mut param_at);let pos=state.1;for ch in 0..2{*(*b.add(ch)).add(i)=state.0[pos][ch];state.0[pos][ch]=*(*a.add(ch)).add(i)*self.gain.get();}state.1=(pos+1)%5;}
        (*p.outputs).silenceFlags=0;kResultOk
    }
    unsafe fn getTailSamples(&self)->u32{0}
}
#[no_mangle]pub extern "system" fn GetPluginFactory()->*mut IPluginFactory{ComWrapper::new(Factory).to_com_ptr::<IPluginFactory>().unwrap().into_raw()}
#[cfg(target_os="linux")]#[no_mangle]pub extern "C" fn ModuleEntry(_: *mut c_void)->bool{true}
#[cfg(target_os="linux")]#[no_mangle]pub extern "C" fn ModuleExit()->bool{true}
#[cfg(target_os="windows")]#[no_mangle]pub extern "system" fn InitDll()->bool{true}
#[cfg(target_os="windows")]#[no_mangle]pub extern "system" fn ExitDll()->bool{true}

impl IEditControllerTrait for Effect{
    unsafe fn setComponentState(&self,s:*mut IBStream)->tresult{IComponentTrait::setState(self,s)}
    unsafe fn setState(&self,s:*mut IBStream)->tresult{IComponentTrait::setState(self,s)}
    unsafe fn getState(&self,s:*mut IBStream)->tresult{IComponentTrait::getState(self,s)}
    unsafe fn getParameterCount(&self)->i32{1}
    unsafe fn getParameterInfo(&self,i:i32,p:*mut ParameterInfo)->tresult{
        if i!=0||p.is_null(){return kInvalidArgument;}*p=std::mem::zeroed();(*p).id=17;(*p).defaultNormalizedValue=0.5;(*p).flags=1;
        for (i,c)in "Gain".encode_utf16().enumerate(){(*p).title[i]=c;}kResultOk
    }
    unsafe fn getParamStringByValue(&self,_:ParamID,_:ParamValue,_:*mut String128)->tresult{kNotImplemented}
    unsafe fn getParamValueByString(&self,_:ParamID,_:*mut TChar,_:*mut ParamValue)->tresult{kNotImplemented}
    unsafe fn normalizedParamToPlain(&self,_:ParamID,v:ParamValue)->ParamValue{v}
    unsafe fn plainParamToNormalized(&self,_:ParamID,v:ParamValue)->ParamValue{v}
    unsafe fn getParamNormalized(&self,id:ParamID)->ParamValue{if id==17{self.gain.get()as f64}else{0.}}
    unsafe fn setParamNormalized(&self,id:ParamID,value:ParamValue)->tresult{if id!=17||!value.is_finite()||!(0.0..=1.).contains(&value){return kInvalidArgument;}self.gain.set(value as f32);kResultOk}
    unsafe fn setComponentHandler(&self,_:*mut IComponentHandler)->tresult{kResultOk}
    unsafe fn createView(&self,_:FIDString)->*mut IPlugView{ptr::null_mut()}
}
