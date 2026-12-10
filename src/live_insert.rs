//! Bounded, fail-open master preview insert. Native DSP lives in a child.
//! The audio thread only performs fixed-size copies and nonblocking queue
//! operations. No pipes, locks, waiting or plugin calls on the audio callback.
use std::{io::Read,process::{Command,Stdio},sync::{Arc,atomic::{AtomicBool,Ordering},mpsc::{self,SyncSender,Receiver,TryRecvError}},time::{Duration,Instant}};
use rust_gpt_lmms::clap_effect::{self,StreamBlock,STREAM_BLOCK as N};
const BLOCKS:usize=8;
type Packet=(u64,StreamBlock);
use clap_effect::{NoteEvent,MAX_NOTE_EVENTS};
type Request=(u64,StreamBlock,[NoteEvent;MAX_NOTE_EVENTS],usize);
const SILENCE:StreamBlock=[[0.;2];N];
#[derive(Clone)]
pub struct Config{pub path:std::path::PathBuf,pub index:u32,pub name:String,pub track:Option<usize>,pub instrument:bool,pub vst3:bool,pub held:Arc<[std::sync::atomic::AtomicU8;128]>,pub settings:Option<clap_effect::Settings>,pub bypass:Arc<AtomicBool>,pub failed:Arc<AtomicBool>}
pub struct Insert{
    tx:SyncSender<Request>,rx:Receiver<Packet>,stop:Arc<AtomicBool>,failed:Arc<AtomicBool>,bypass:Arc<AtomicBool>,
    dry:Box<[StreamBlock;BLOCKS]>,delay:Vec<[f32;2]>,delay_pos:usize,latency:usize,
    input:StreamBlock,wet:StreamBlock,output:StreamBlock,wet_mix:f32,instrument:bool,note_state:[u8;128],note_events:Vec<NoteEvent>,pending:Option<Packet>,seq:u64,at:usize
}
impl Insert{
    pub fn start(config:&Config)->Result<Self,String>{
        config.failed.store(false,Ordering::Release);
        let mut command=Command::new(std::env::current_exe().map_err(|e|e.to_string())?);
        command.arg(match(config.vst3,config.instrument){(true,true)=>"--vst3-instrument-stream",(true,false)=>"--vst3-stream",(false,true)=>"--clap-instrument-stream",_=>"--clap-stream"}).arg(&config.path).arg(config.index.to_string());
        let instrument=config.instrument;
        let settings_dir=if let Some(s)=config.settings.as_ref(){let d=tempfile::tempdir().map_err(|e|e.to_string())?;let p=d.path().join("settings.json");clap_effect::save_settings(&p,s)?;command.arg(p);Some(d)}else{None};
        let mut child=command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e|e.to_string())?;
        let mut input=child.stdin.take().ok_or("No worker stdin")?;
        let mut output=child.stdout.take().ok_or("No worker stdout")?;
        let(tx,requests)=mpsc::sync_channel::<Request>(BLOCKS*2);
        let(responses,rx)=mpsc::sync_channel::<Packet>(BLOCKS*2);
        let(ready,wait)=mpsc::sync_channel::<Result<usize,String>>(1);
        let stop=Arc::new(AtomicBool::new(false));let busy=Arc::new(AtomicBool::new(true));
        let io_stop=stop.clone();let io_busy=busy.clone();let io_failed=config.failed.clone();
        let io=std::thread::spawn(move||{
            let result=(||->Result<(),String>{
                let mut header=[0u8;8];output.read_exact(&mut header).map_err(|e|e.to_string())?;
                if &header[..4]!=b"RGM1"{return Err("Invalid worker handshake".into());}
                let latency=u32::from_le_bytes(header[4..].try_into().unwrap())as usize;
                if latency>88200{return Err("Unsupported worker latency".into());}
                io_busy.store(false,Ordering::Release);let _=ready.try_send(Ok(latency));
                while !io_stop.load(Ordering::Acquire){
                    match requests.recv_timeout(Duration::from_millis(50)){
                        Ok((id,block,notes,count))=>{io_busy.store(true,Ordering::Release);
                            if instrument{clap_effect::write_note_block(&mut input,&notes[..count])}else{clap_effect::write_block(&mut input,&block)}.map_err(|e|e.to_string())?;
                            let wet=clap_effect::read_block(&mut output).map_err(|e|e.to_string())?.ok_or("Worker closed")?;
                            io_busy.store(false,Ordering::Release);
                            responses.try_send((id,wet)).map_err(|_|"Worker response queue full")?;
                        },
                        Err(mpsc::RecvTimeoutError::Timeout)=>{},Err(_)=>break
                    }
                }Ok(())
            })();
            if let Err(e)=result{let _=ready.try_send(Err(e));if !io_stop.load(Ordering::Acquire){io_failed.store(true,Ordering::Release);}}
        });
        // The supervisor owns and reaps the process; dropping the audio
        // source only raises an atomic flag. A hung pipe is interrupted by kill.
        let supervisor_stop=stop.clone();let supervisor_failed=config.failed.clone();
        std::thread::spawn(move||{
            let _settings_dir=settings_dir; // retain settings file until child exits
            let mut busy_since=Some(Instant::now());
            loop{
                if supervisor_stop.load(Ordering::Acquire)||supervisor_failed.load(Ordering::Acquire){break;}
                match child.try_wait(){Ok(Some(_))|Err(_)=>{supervisor_failed.store(true,Ordering::Release);break;},Ok(None)=>{}}
                if busy.load(Ordering::Acquire){let t=busy_since.get_or_insert_with(Instant::now);if t.elapsed()>Duration::from_secs(5){supervisor_failed.store(true,Ordering::Release);break;}}
                else{busy_since=None;}
                std::thread::sleep(Duration::from_millis(20));
            }
            supervisor_stop.store(true,Ordering::Release);let _=child.kill();let _=child.wait();let _=io.join();
        });
        let latency=match wait.recv_timeout(Duration::from_secs(6)){Ok(Ok(n))=>n,Ok(Err(e))=>{stop.store(true,Ordering::Release);return Err(e);},Err(_)=>{stop.store(true,Ordering::Release);return Err("CLAP worker initialization timed out".into());}};
        let mut insert=Self::new(tx,rx,stop,config.failed.clone(),config.bypass.clone(),latency);insert.wet_mix=config.settings.as_ref().map_or(1.,|s|s.wet)as f32;insert.instrument=config.instrument;Ok(insert)
    }
    fn new(tx:SyncSender<Request>,rx:Receiver<Packet>,stop:Arc<AtomicBool>,failed:Arc<AtomicBool>,bypass:Arc<AtomicBool>,latency:usize)->Self{
        Self{tx,rx,stop,failed,bypass,dry:Box::new([SILENCE;BLOCKS]),delay:vec![[0.;2];latency],delay_pos:0,latency,input:SILENCE,wet:SILENCE,output:SILENCE,wet_mix:1.,instrument:false,note_state:[0;128],note_events:Vec::with_capacity(MAX_NOTE_EVENTS),pending:None,seq:0,at:0}
    }
    pub fn tail_frames(&self)->usize{BLOCKS*N+self.latency}
    pub fn test_fixture(config:&Config)->Result<(),String>{
        let mut insert=Self::start(config)?;
        // Pace the test so the protocol actually has time to complete on
        // loaded CI runners. This is a functional test, not a latency benchmark.
        if insert.latency!=if config.vst3{5}else{7}{return Err("Expected delayed gain fixture".into());}
        let latency=insert.tail_frames();
        for n in 0..latency+N*2{
            if n%N==0&&n>0{std::thread::sleep(Duration::from_millis(15));}
            let y=insert.frame([0.5,-0.25]);
            let expected=if n<latency{[0.;2]}else{[0.25,-0.125]};
            if y!=expected{return Err(format!("Live worker frame {n}: expected {expected:?}, got {y:?}"));}
        }
        config.bypass.store(true,Ordering::Release);
        for n in 0..N{if insert.at==0{std::thread::sleep(Duration::from_millis(15));}
            if insert.frame([0.5,-0.25])!=[0.5,-0.25]{return Err(format!("Bypass mismatch at {n}"));}}
        if config.failed.load(Ordering::Acquire){return Err("Unexpected dry fallback".into());}
        Ok(())
    }
    fn pick_block(&mut self){
        let ring=(self.seq%BLOCKS as u64)as usize;
        self.output=self.dry[ring];self.wet=self.output;
        if self.seq<BLOCKS as u64||self.failed.load(Ordering::Acquire){return;}
        let want=self.seq-BLOCKS as u64;
        loop{
            let packet=match self.pending.take(){Some(p)=>p,None=>match self.rx.try_recv(){Ok(p)=>p,Err(TryRecvError::Empty)|Err(TryRecvError::Disconnected)=>{self.failed.store(true,Ordering::Release);return;}}};
            if packet.0<want{continue;}
            if packet.0>want{self.pending=Some(packet);self.failed.store(true,Ordering::Release);return;}
            self.wet=packet.1;return;
        }
    }
    pub fn frame(&mut self,x:[f32;2])->[f32;2]{self.frame_notes(x,None,[1.;2])}
    pub fn frame_notes(&mut self,x:[f32;2],notes:Option<&[u8;128]>,gain:[f32;2])->[f32;2]{
        if self.instrument&&!self.failed.load(Ordering::Acquire){if let Some(notes)=notes{for (key,&v)in notes.iter().enumerate(){let old=self.note_state[key];if v!=old{
            if self.note_events.len()+2>MAX_NOTE_EVENTS{self.failed.store(true,Ordering::Release);break;}
            if old!=0{self.note_events.push(NoteEvent{time:self.at as u16,key:key as u8,velocity:0});}
            if v!=0{self.note_events.push(NoteEvent{time:self.at as u16,key:key as u8,velocity:v});}self.note_state[key]=v;
        }}}}
        if self.at==0{self.pick_block();}
        let y=if self.bypass.load(Ordering::Relaxed)||self.failed.load(Ordering::Acquire){self.output[self.at]}else{std::array::from_fn(|ch|self.wet[self.at][ch]*gain[ch]*self.wet_mix+self.output[self.at][ch]*(1.-self.wet_mix))};
        let delayed=if self.delay.is_empty(){x}else{let v=self.delay[self.delay_pos];self.delay[self.delay_pos]=x;self.delay_pos=(self.delay_pos+1)%self.delay.len();v};
        self.dry[(self.seq%BLOCKS as u64)as usize][self.at]=delayed;self.input[self.at]=x;
        self.at+=1;
        if self.at==N{
            let mut notes=[NoteEvent::default();MAX_NOTE_EVENTS];let count=self.note_events.len();notes[..count].copy_from_slice(&self.note_events);self.note_events.clear();
            if !self.failed.load(Ordering::Acquire)&&self.tx.try_send((self.seq,self.input,notes,count)).is_err(){self.failed.store(true,Ordering::Release);}
            self.seq=self.seq.wrapping_add(1);self.at=0;
        }y
    }
}
impl Drop for Insert{fn drop(&mut self){self.stop.store(true,Ordering::Release);}}
#[cfg(test)]mod tests{use super::*;
#[test]fn bypass_and_deadline_keep_dry_aligned(){
    let(tx,req)=mpsc::sync_channel(BLOCKS*2);let(res,rx)=mpsc::sync_channel(BLOCKS*2);let failed=Arc::new(AtomicBool::new(false));let bypass=Arc::new(AtomicBool::new(false));
    let mut x=Insert::new(tx,rx,Arc::new(AtomicBool::new(false)),failed.clone(),bypass.clone(),0);
    for b in 0..BLOCKS{for _ in 0..N{assert_eq!(x.frame([0.5,0.25]),[0.;2]);}let(id,data,_,_)=req.try_recv().unwrap();assert_eq!(id,b as u64);res.try_send((id,data.map(|s|[s[0]*0.5,s[1]*0.5]))).unwrap();}
    for _ in 0..N{assert_eq!(x.frame([0.5,0.25]),[0.25,0.125]);}
    bypass.store(true,Ordering::Relaxed);for _ in 0..N{assert_eq!(x.frame([0.5,0.25]),[0.5,0.25]);}
    bypass.store(false,Ordering::Relaxed);
    for _ in 2..BLOCKS{for _ in 0..N{x.frame([0.5,0.25]);}}
    assert_eq!(x.frame([0.5,0.25]),[0.5,0.25]);assert!(failed.load(Ordering::Acquire));
}
#[test]fn plugin_latency_matches_dry_delay(){
    let(tx,_)=mpsc::sync_channel(BLOCKS*2);let(_,rx)=mpsc::sync_channel(BLOCKS*2);
    let failed=Arc::new(AtomicBool::new(true));let mut x=Insert::new(tx,rx,Arc::new(AtomicBool::new(false)),failed,Arc::new(AtomicBool::new(false)),7);
    for n in 0..BLOCKS*N+8{let y=x.frame(if n==0{[0.7,0.4]}else{[0.;2]});assert_eq!(y,if n==BLOCKS*N+7{[0.7,0.4]}else{[0.;2]});}
}}

/// The entire post-fader mix frame is delayed, including routing and automation
/// metadata. Replace just the selected channel with the worker's aligned output.
pub struct ChannelInsert{track:usize,insert:Insert,extra:Vec<[f32;2]>,pos:usize,gains:Vec<[f32;2]>,gain_pos:usize,held:Arc<[std::sync::atomic::AtomicU8;128]>}
pub struct ChannelRack{inserts:Vec<ChannelInsert>,frames:Vec<rust_gpt_lmms::MixFrame>,pos:usize}
impl ChannelRack{
    pub fn start(configs:&[Config])->Result<Option<Self>,String>{
        let mut inserts=Vec::new();
        for c in configs.iter().filter(|c|c.track.is_some()){
            let track=c.track.unwrap();if track>=rust_gpt_lmms::TRACKS||inserts.iter().any(|x:&ChannelInsert|x.track==track){return Err("Invalid channel insert target".into());}
            let insert=Insert::start(c)?;let gains=if c.instrument{vec![[0.;2];insert.tail_frames()]}else{Vec::new()};inserts.push(ChannelInsert{track,insert,extra:Vec::new(),pos:0,gains,gain_pos:0,held:c.held.clone()});
        }
        if inserts.is_empty(){return Ok(None);}
        let max=inserts.iter().map(|i|i.insert.tail_frames()).max().unwrap();
        for i in &mut inserts{i.extra=vec![[0.;2];max-i.insert.tail_frames()];}
        Ok(Some(Self{inserts,frames:vec![rust_gpt_lmms::MixFrame::silence();max],pos:0}))
    }
    pub fn tail_frames(&self)->usize{self.frames.len()}
    pub fn frame(&mut self,frame:rust_gpt_lmms::MixFrame,mut notes_for:impl FnMut(usize)->[u8;128],accept_live:bool)->rust_gpt_lmms::MixFrame{
        let mut delayed=std::mem::replace(&mut self.frames[self.pos],frame);
        self.pos=(self.pos+1)%self.frames.len();
        for i in &mut self.inserts{let gain=if i.gains.is_empty(){[1.;2]}else{let x=std::mem::replace(&mut i.gains[i.gain_pos],frame.channel_gain[i.track]);i.gain_pos=(i.gain_pos+1)%i.gains.len();x};let notes=if i.insert.instrument{notes_for(i.track)}else{[0;128]};let combined=if i.insert.instrument&&accept_live{std::array::from_fn(|k|notes[k].max(i.held[k].load(Ordering::Relaxed)))}else{notes};let mut wet=i.insert.frame_notes(frame.channels[i.track],Some(&combined),gain);
            if !i.extra.is_empty(){wet=std::mem::replace(&mut i.extra[i.pos],wet);i.pos=(i.pos+1)%i.extra.len();}
            delayed.channels[i.track]=wet;
        }delayed
    }
}

impl Config{
    pub fn clear_notes(&self){for key in self.held.iter(){key.store(0,Ordering::Release);}}
}
pub fn empty_held()->Arc<[std::sync::atomic::AtomicU8;128]>{Arc::new(std::array::from_fn(|_|std::sync::atomic::AtomicU8::new(0)))}
