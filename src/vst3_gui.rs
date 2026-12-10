//! Host frame and bounded Linux run-loop for stopped-transport native editor.
use vst3::{Class,ComRef,ComWrapper,ComPtr,Steinberg::{IPlugFrame,IPlugFrameTrait,IPlugView,IPlugViewTrait,ViewRect,tresult,kResultOk,kInvalidArgument,kResultFalse}};
use fltk::{prelude::*,window::Window};
use std::{cell::{Cell,RefCell},time::{Instant,Duration}};
#[cfg(target_os="linux")]
use vst3::Steinberg::Linux::{IRunLoop,IRunLoopTrait,IEventHandler,IEventHandlerTrait,ITimerHandler,ITimerHandlerTrait,FileDescriptor,TimerInterval};
#[cfg(target_os="linux")]
struct Timer{handler:ComPtr<ITimerHandler>,period:Duration,next:Instant}
pub struct FrameHost{
    window:RefCell<Window>,resizing:Cell<bool>,
    #[cfg(target_os="linux")]fds:RefCell<Vec<(ComPtr<IEventHandler>,FileDescriptor)>>,
    #[cfg(target_os="linux")]timers:RefCell<Vec<Timer>>,
}
impl Class for FrameHost{
    #[cfg(target_os="linux")]type Interfaces=(IPlugFrame,IRunLoop);
    #[cfg(not(target_os="linux"))]type Interfaces=(IPlugFrame,);
}
impl IPlugFrameTrait for FrameHost{
    unsafe fn resizeView(&self,view:*mut IPlugView,size:*mut ViewRect)->tresult{
        let Some(view)=ComRef::from_raw(view)else{return kInvalidArgument;};
        if size.is_null()||self.resizing.get(){return kResultFalse;}
        let w=(*size).right.saturating_sub((*size).left);let h=(*size).bottom.saturating_sub((*size).top);
        if !(64..=1600).contains(&w)||!(64..=1000).contains(&h){return kInvalidArgument;}
        self.resizing.set(true);{let mut win=self.window.borrow_mut();let (x,y)=(win.x(),win.y());win.resize(x,y,w,h);}
        let result=view.onSize(size);self.resizing.set(false);result
    }
}
#[cfg(target_os="linux")]
impl IRunLoopTrait for FrameHost{
    unsafe fn registerEventHandler(&self,handler:*mut IEventHandler,fd:FileDescriptor)->tresult{
        let Some(h)=ComRef::from_raw(handler)else{return kInvalidArgument;};let mut fds=self.fds.borrow_mut();
        if fd<0||fds.len()>=64||fds.iter().any(|(x,f)|x.as_ptr()==handler&&*f==fd){return kInvalidArgument;}
        fds.push((h.to_com_ptr(),fd));kResultOk
    }
    unsafe fn unregisterEventHandler(&self,handler:*mut IEventHandler)->tresult{
        let mut fds=self.fds.borrow_mut();let n=fds.len();fds.retain(|(h,_)|h.as_ptr()!=handler);if n==fds.len(){kResultFalse}else{kResultOk}
    }
    unsafe fn registerTimer(&self,handler:*mut ITimerHandler,milliseconds:TimerInterval)->tresult{
        let Some(h)=ComRef::from_raw(handler)else{return kInvalidArgument;};let mut timers=self.timers.borrow_mut();
        if !(1..=60000).contains(&milliseconds)||timers.len()>=64||timers.iter().any(|t|t.handler.as_ptr()==handler){return kInvalidArgument;}
        let period=Duration::from_millis(milliseconds as u64);timers.push(Timer{handler:h.to_com_ptr(),period,next:Instant::now()+period});kResultOk
    }
    unsafe fn unregisterTimer(&self,handler:*mut ITimerHandler)->tresult{
        let mut timers=self.timers.borrow_mut();let n=timers.len();timers.retain(|t|t.handler.as_ptr()!=handler);if n==timers.len(){kResultFalse}else{kResultOk}
    }
}
impl FrameHost{
    pub fn new(window:Window)->ComWrapper<Self>{ComWrapper::new(Self{window:RefCell::new(window),resizing:Cell::new(false),
        #[cfg(target_os="linux")]fds:RefCell::new(Vec::new()),#[cfg(target_os="linux")]timers:RefCell::new(Vec::new())})}
    pub unsafe fn pump(&self){
        #[cfg(target_os="linux")]{
            // Hold independent COM references while invoking callbacks: a
            // callback may unregister itself or register another handler.
            let fds=self.fds.borrow().iter().map(|(h,fd)|(h.as_com_ref().to_com_ptr(),*fd)).collect::<Vec<_>>();
            let mut poll=fds.iter().map(|(_,fd)|libc::pollfd{fd:*fd,events:libc::POLLIN,revents:0}).collect::<Vec<_>>();
            if !poll.is_empty()&&libc::poll(poll.as_mut_ptr(),poll.len()as _,0)>0{
                for ((handler,fd),p) in fds.iter().zip(&poll){if p.revents!=0&&self.fds.borrow().iter().any(|(h,f)|h.as_ptr()==handler.as_ptr()&&f==fd){handler.onFDIsSet(*fd);}}
            }
            let now=Instant::now();let due=self.timers.borrow_mut().iter_mut().filter_map(|t|if now>=t.next{t.next=now+t.period;Some(t.handler.as_com_ref().to_com_ptr())}else{None}).collect::<Vec<_>>();
            for h in due{if self.timers.borrow().iter().any(|t|t.handler.as_ptr()==h.as_ptr()){h.onTimer();}}
        }
    }
    pub fn clear(&self){#[cfg(target_os="linux")]{self.fds.borrow_mut().clear();self.timers.borrow_mut().clear();}}
}
