#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]
use fltk::{app, button::{Button, CheckButton}, dialog, draw, enums::{Align, Color, Event, Font, FrameType}, frame::Frame, menu::Choice, prelude::*, valuator::{HorValueSlider, ValueInput}, window::Window};
mod devices;
mod vst3_gui;
mod live_insert;
mod export_job;
use rodio::{buffer::SamplesBuffer, OutputStream, OutputStreamHandle, Sink, Source};
use rust_gpt_lmms::{Project, ProjectSnapshot, Voice, Mode, TRACKS, PAGE_TRACKS, STEPS, BARS, PAGE_BARS, PATTERNS, PAGE_PATTERNS, PITCHES, PAGE_PITCHES, LOW_NOTE, RATE, LiveSequencer, media::{AudioClip, AUDIO_SLOTS}};
use std::{collections::HashMap, cell::RefCell, rc::Rc, path::PathBuf, sync::{Arc, Mutex, atomic::{AtomicUsize, Ordering}}, time::Duration};

const BG: u32 = 0x171c25;
const PANEL: u32 = 0x232b38;
const LINE: u32 = 0x303c4d;
const TEXT: u32 = 0xe4ebf4;
const GREEN: u32 = 0x72d6a0;
const BLUE: u32 = 0x6eabeb;
fn c(v: u32) -> Color { Color::from_u32(v) }
fn rect(x: i32,y: i32,w: i32,h: i32,col: u32) { draw::draw_rect_fill(x,y,w,h,c(col)); }
fn text(s: &str,x: i32,y: i32,w: i32,h: i32,col: u32) {
    draw::set_draw_color(c(col)); draw::set_font(Font::Helvetica, 12);
    draw::draw_text2(s,x,y,w,h,Align::Left | Align::Inside);
}
#[derive(Clone, Copy)]
enum Msg { Play, Pause, Stop, New, Demo, Open, Save, Export, Bpm(u16), Master(f32), Gain(f32), Pan(f32), Voice(usize), Mute(bool), Solo(bool), Select(usize), Step(usize,usize), Bar(usize,usize), Note(usize,usize), Clear, Undo, Redo, Pattern(usize), Session(usize,usize), Scene(usize), MoveClip(usize,usize,usize), MixerGain(usize,f32), MixerPan(usize,f32), TrackMute(usize), TrackSolo(usize), CopyPattern, Length(u8), Velocity(u8), NoteDrag(usize,usize,usize,usize), ImportAudio, RemoveAudio, AudioBar(usize), AudioTrim(bool,f32), AudioFade(u16), Sampler, Synth(usize,f32), Stems, ImportMidi, ExportMidi, MidiConnect, MidiRecord, Midi(u8,u8,u8), Capture, Generate(usize), Key(usize), Audition(u8,u8), Page(usize), Swing(f32), Metronome(bool), Auto(bool,usize,Option<f32>), ResizeNote(usize,usize,usize), AudioSlot(usize), Warp(usize), Fx(usize,f32), Bus(u8), MixerFx(usize,f32), SfLoad, SfRemove, SfPreset(usize), SfPage(i32), TrackPage(usize), PitchPage(usize), ImportSongMidi, ImportLmms, RenameTrack, Autosave, Quit, Smoke(usize), MonitorToggle, CapturePoll, CaptureFinish, ClapEffect, Vst3Effect, ClapInstrument, LiveClapSelect, LiveClapBypass, LiveClapRemove, LiveClapRelink, LiveClapEditor, NativeAutomation, RecordingOffset, LoopbackReference, MeasureLoopback, ChooseInput, ChooseOutput, ExportClipSource, CancelExport }
struct State {
    p: Project, selected: usize, playhead: Arc<AtomicUsize>,
    undo: Vec<Project>, redo: Vec<Project>,
    live_clap:Vec<live_insert::Config>,
    view: usize, note_length: u8, velocity: u8, midi_record: bool, key:usize, recording:bool, monitor_enabled:bool, record_gate:Arc<AtomicUsize>, record_seconds:f32, recording_offset:i32, page:usize, audio_slot:usize, sf_page:usize, track_page:usize,pitch_page:usize, drag_ghost:Option<(usize,usize,usize)>, meters: Arc<[AtomicUsize; TRACKS]>, active: Arc<[AtomicUsize; TRACKS]>,
}
type SharedProject = Arc<Mutex<(u64, ProjectSnapshot)>>;
struct LiveSource {
    engine: LiveSequencer, shared: SharedProject, revision: u64,
    insert:Option<live_insert::Insert>, channel_insert:Option<live_insert::ChannelRack>, drain:Option<usize>, master_drain:Option<usize>,
    phase: usize, right: f32, frames: usize, position: Arc<AtomicUsize>,
    record_gate:Arc<AtomicUsize>, song:bool, last_step:Option<usize>,
    meters: Arc<[AtomicUsize; TRACKS]>, active: Arc<[AtomicUsize; TRACKS]>,
}
impl Iterator for LiveSource {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.phase == 1 { self.phase = 0; return Some(self.right); }
        if self.frames % 128 == 0 {
            // Audio callback never waits for the UI mutex.
            if let Ok(p) = self.shared.try_lock() {
                if p.0 != self.revision { self.engine.apply_validated_snapshot(p.1.clone()); self.revision = p.0; }
            }
        }
        let frame=if let Some(i)=&mut self.channel_insert{
            let frame=match self.engine.next_mix_frame(){
                Some(x)=>Some(x),
                None=>{let n=self.drain.get_or_insert_with(||i.tail_frames());if *n==0{None}else{*n-=1;Some(rust_gpt_lmms::MixFrame::silence())}}
            };
            frame.map(|x|{let live=self.drain.is_none();let delayed=i.frame(x,|t|if live{self.engine.native_notes_for(t)}else{[0;128]},live);self.engine.finish_mix(delayed)})
        }else{self.engine.next_frame()};
        let [left,right]=match frame{
            Some(x)=>x,
            None=>{
                let remaining=self.master_drain.get_or_insert_with(||self.insert.as_ref().map_or(0,|i|i.tail_frames()));
                if *remaining==0{if self.song{let _=self.record_gate.compare_exchange(devices::WAIT,devices::CANCEL,Ordering::AcqRel,Ordering::Relaxed);}
                    self.position.store(0,Ordering::Relaxed);for v in self.meters.iter().chain(self.active.iter()){v.store(0,Ordering::Relaxed);}return None;}
                *remaining-=1;[0.;2]
            }
        };
        let [left,right]=if let Some(i)=&mut self.insert{i.frame([left,right])}else{[left,right]};
        let step=self.engine.step();if self.song&&step!=self.last_step{if let Some(n)=step{devices::on_song_step(&self.record_gate,n);}self.last_step=step;}
        if self.frames % 128 == 0 {
            self.position.store(self.engine.step().map_or(0, |s| s + 1), Ordering::Relaxed);
        }
        if self.frames % 1024 == 0 {
            for (i, v) in self.engine.take_peaks().iter().enumerate() { self.meters[i].store((v.clamp(0.0,1.0)*1000.0) as usize, Ordering::Relaxed); }
            for (i,v) in self.engine.session().iter().enumerate() { self.active[i].store(*v as usize,Ordering::Relaxed); }
        }
        self.frames = self.frames.wrapping_add(1);
        self.right = right; self.phase = 1; Some(left)
    }
}
impl Source for LiveSource {
    fn current_frame_len(&self) -> Option<usize> { None }
    fn channels(&self) -> u16 { 2 }
    fn sample_rate(&self) -> u32 { RATE }
    fn total_duration(&self) -> Option<Duration> { None }
}
struct Audio { _stream: OutputStream, handle: OutputStreamHandle, sink: Option<Sink>, notes: HashMap<u8,Sink>, bend:f32, modulation:f32, song:bool }
impl Audio {
    fn new() -> Result<Self,String> {Self::selected(None)}
    fn selected(device:Option<&cpal::Device>)->Result<Self,String>{
        let (stream,handle) = match device{Some(d)=>OutputStream::try_from_device(d),None=>OutputStream::try_default()}.map_err(|e| e.to_string())?;
        Ok(Self { _stream: stream, handle, sink: None, notes:HashMap::new(),bend:1.,modulation:0.,song:false })
    }
    fn release_notes(&mut self){for (_,s) in self.notes.drain(){s.stop();}}
    fn stop(&mut self) { self.song=false; if let Some(s) = self.sink.take() { s.stop(); } self.release_notes(); }
    fn audition(&mut self,t:&rust_gpt_lmms::Track,pitch:u8,velocity:u8)->Result<(),String>{
        if let Some(s)=self.notes.remove(&pitch){s.stop();}
        if velocity==0{return Ok(());}if self.notes.len()>=24 {if let Some(k)=self.notes.keys().next().copied(){if let Some(s)=self.notes.remove(&k){s.stop();}}}
        let s=Sink::try_new(&self.handle).map_err(|e|e.to_string())?;
        s.set_speed(self.bend);s.set_volume(1.-self.modulation*0.25);
        let samples=if let Some(sf)=&t.sf{sf.audition(pitch,velocity)?}else{rust_gpt_lmms::audition(t.voice,pitch,velocity,t.synth)};
        s.append(SamplesBuffer::new(2,RATE,samples));self.notes.insert(pitch,s);Ok(())
    }
    fn play(&mut self, shared: SharedProject, mode: Mode, looping: bool, meters: Arc<[AtomicUsize; TRACKS]>, active: Arc<[AtomicUsize; TRACKS]>, record_gate:Arc<AtomicUsize>, configs:&[live_insert::Config]) -> Result<Arc<AtomicUsize>,String> {
        let (revision, project) = shared.lock().map_err(|_| "Project lock poisoned".to_string())?.clone();
        let mut engine = LiveSequencer::from_snapshot(project, mode, looping)?;
        engine.set_native_tracks(&configs.iter().filter(|c|c.instrument).filter_map(|c|c.track).collect::<Vec<_>>())?;
        self.stop();
        let channel_insert=live_insert::ChannelRack::start(configs)?;
        let insert=configs.iter().find(|c|c.track.is_none()).map(live_insert::Insert::start).transpose()?;
        let sink = Sink::try_new(&self.handle).map_err(|e| e.to_string())?;
        let position = Arc::new(AtomicUsize::new(0));
        self.song=matches!(mode,Mode::Song);
        sink.append(LiveSource { engine, shared, revision, insert,channel_insert,drain:None,master_drain:None, phase: 0, right: 0.0, frames: 0, position: position.clone(), meters, active, record_gate,song:self.song,last_step:None });
        self.sink = Some(sink); Ok(position)
    }
}
// None outside the result means Cancel; Some(None) selects system default.
fn choose_audio_device(input:bool)->Result<Option<Option<cpal::Device>>,String>{
    let devices=devices::available_devices(input)?;
    let mut labels=vec!["0: System default".to_string()];
    labels.extend(devices.iter().enumerate().map(|(i,d)|format!("{}: {}",i+1,devices::device_name(d))));
    let Some(answer)=dialog::input_default(&format!("Select audio {} device (number):\n{}",if input{"input"}else{"output"},labels.join("\n")),"0")else{return Ok(None);};
    let n=answer.trim().parse::<usize>().map_err(|_|"Invalid audio device number")?;
    if n==0{return Ok(Some(None));}
    let device=devices.into_iter().nth(n-1).ok_or("Audio device number out of range")?;
    Ok(Some(Some(device)))
}
fn file(save: bool, pattern: &str) -> Option<PathBuf> {
    let mut d = dialog::NativeFileChooser::new(if save { dialog::NativeFileChooserType::BrowseSaveFile } else { dialog::NativeFileChooserType::BrowseFile });
    d.set_filter(pattern);
    if save { d.set_option(dialog::NativeFileChooserOptions::SaveAsConfirm); }
    d.show();
    let p = d.filename(); if p.as_os_str().is_empty() { None } else { Some(p) }
}
fn with_ext(mut path: PathBuf, ext: &str) -> PathBuf {
    if path.extension().is_none() { path.set_extension(ext); } path
}
fn button(x:i32,y:i32,w:i32,label:&str,s:app::Sender<Msg>,m:Msg) -> Button {
    let mut b = Button::new(x,y,w,30,label); b.set_color(c(PANEL)); b.set_label_color(c(TEXT)); b.emit(s,m); b
}
fn frame(x:i32,y:i32,w:i32,h:i32,label:&str) -> Frame {
    let mut f = Frame::new(x,y,w,h,label); f.set_label_color(c(TEXT)); f
}
fn recovery_path()->Option<PathBuf>{dirs::data_local_dir().map(|p|p.join("rust-gpt-lmms").join("recovery.rgm"))}
fn remove_recovery(path:Option<&std::path::Path>){if let Some(p)=path{if let Err(e)=std::fs::remove_file(p){if e.kind()!=std::io::ErrorKind::NotFound{eprintln!("Recovery cleanup: {e}");}}}}
fn save_dialog(p:&Project)->Result<bool,String>{if let Some(path)=file(true,"*.rgm"){p.save(&with_ext(path,"rgm"))?;Ok(true)}else{Ok(false)}}
fn confirm_replace(p:&Project,unsaved:bool,recording:bool)->bool{
    if recording {dialog::alert_default("Stop the microphone recording before closing or replacing this project.");return false;}
    if !unsaved{return true;}
    match dialog::choice2_default("This project has unsaved edits.","Cancel","Discard","Save"){
        Some(1)=>true, Some(2)=>match save_dialog(p){Ok(v)=>v,Err(e)=>{dialog::alert_default(&format!("Save failed: {e}"));false}},_=>false
    }
}
// Exercise the actual Rodio output path without opening a GUI or input device.
fn plugin_worker()->Option<Result<(),String>>{
    use rust_gpt_lmms::clap_effect;
    let args:Vec<_>=std::env::args_os().collect();
    match args.get(1).and_then(|a|a.to_str()){
        Some("--vst3-stream")|Some("--vst3-instrument-stream")=>Some((||{
            if args.len()!=5{return Err("Invalid VST3 stream arguments".into());}
            let index=args[3].to_str().and_then(|x|x.parse::<i32>().ok()).ok_or("Invalid VST3 index")?;
            let settings=clap_effect::read_json::<clap_effect::Settings>(std::path::Path::new(&args[4]))?;
            unsafe{rust_gpt_lmms::vst3_effect::stream(std::path::Path::new(&args[2]),index,&settings,args[1]=="--vst3-instrument-stream",&mut std::io::stdin().lock(),&mut std::io::stdout().lock())}
        })()),
        Some("--vst3-live-fixture-test")=>Some((||{
            if args.len()!=3{return Err("Invalid VST3 fixture arguments".into());}
            let path=PathBuf::from(&args[2]);let d=unsafe{rust_gpt_lmms::vst3_effect::scan(&path)}?.into_iter().next().ok_or("Missing fixture class")?;
            let settings=clap_effect::Settings{automation:Vec::new(),plugin_id:d.id,values:Vec::new(),wet:1.,native_state:None};
            let c=live_insert::Config{path,index:d.index as u32,name:d.name,track:None,instrument:false,vst3:true,held:live_insert::empty_held(),settings:Some(settings),bypass:Arc::new(std::sync::atomic::AtomicBool::new(false)),failed:Arc::new(std::sync::atomic::AtomicBool::new(false))};
            live_insert::Insert::test_fixture(&c)
        })()),
        Some("--vst3-configure-fixture")=>Some((||{
            if args.len()!=6{return Err("Invalid configure arguments".into());}
            let index=args[3].to_str().and_then(|x|x.parse::<i32>().ok()).ok_or("Invalid index")?;
            let settings=clap_effect::read_json::<clap_effect::Settings>(std::path::Path::new(&args[4]))?;
            let result=unsafe{rust_gpt_lmms::vst3_effect::configure(std::path::Path::new(&args[2]),index,&settings,|_,params|{if !params.iter().any(|p|p.id==17){return Err("Missing fixture parameter".into());}Ok(Some(vec![(17,0.25)]))})}?.ok_or("Fixture cancelled")?;
            clap_effect::save_settings(std::path::Path::new(&args[5]),&result)
        })()),
        Some("--vst3-scan")=>Some((||{if args.len()!=4{return Err("Invalid VST3 scan arguments".into());}
            let list=unsafe{rust_gpt_lmms::vst3_effect::scan(std::path::Path::new(&args[2]))}?;
            std::fs::write(&args[3],serde_json::to_vec(&list).map_err(|e|e.to_string())?).map_err(|e|e.to_string())})()),
        Some("--vst3-render")=>Some((||{if args.len()!=8{return Err("Invalid VST3 render arguments".into());}
            let index=args[3].to_str().and_then(|x|x.parse::<i32>().ok()).ok_or("Invalid class index")?;
            let id=args[4].to_str().ok_or("Invalid class identity")?;let wet=args[7].to_str().and_then(|x|x.parse::<f32>().ok()).ok_or("Invalid wet mix")?;
            let pcm=clap_effect::read_pcm(std::path::Path::new(&args[5]))?;
            let output=unsafe{rust_gpt_lmms::vst3_effect::process(std::path::Path::new(&args[2]),index,id,&pcm,wet)}?;
            clap_effect::write_pcm(std::path::Path::new(&args[6]),&output)})()),
        Some("--clap-scan")=>Some((||{if args.len()!=4{return Err("Invalid scan arguments".into());}let path=std::path::Path::new(&args[2]);let out=std::path::Path::new(&args[3]);
            let list=unsafe{clap_effect::scan(path)}?;let data=serde_json::to_vec(&list).map_err(|e|e.to_string())?;std::fs::write(out,data).map_err(|e|e.to_string())})()),
        Some("--clap-params")=>Some((||{if args.len()!=5{return Err("Invalid parameter arguments".into());}
            let path=std::path::Path::new(&args[2]);let index=args[3].to_str().and_then(|s|s.parse::<u32>().ok()).ok_or("Invalid plugin index")?;
            let params=unsafe{clap_effect::parameters(path,index)}?;let data=serde_json::to_vec(&params).map_err(|e|e.to_string())?;std::fs::write(&args[4],data).map_err(|e|e.to_string())})()),
        Some("--clap-live-fixture-test")=>Some((||{if args.len()!=3{return Err("Invalid live fixture test arguments".into());}
            let config=live_insert::Config{path:PathBuf::from(&args[2]),index:0,name:"Test fixture".into(),track:None,instrument:false,vst3:false,held:live_insert::empty_held(),settings:None,bypass:Arc::new(std::sync::atomic::AtomicBool::new(false)),failed:Arc::new(std::sync::atomic::AtomicBool::new(false))};
            live_insert::Insert::test_fixture(&config)})()),
        Some("--clap-instrument-stream")=>Some((||{if !(4..=5).contains(&args.len()){return Err("Invalid instrument stream arguments".into());}
            let path=std::path::Path::new(&args[2]);let index=args[3].to_str().and_then(|s|s.parse::<u32>().ok()).ok_or("Invalid plugin index")?;
            let settings=if let Some(p)=args.get(4){Some(clap_effect::read_json::<clap_effect::Settings>(std::path::Path::new(p))?)}else{None};
            unsafe{clap_effect::stream_instrument_settings(path,index,settings.as_ref(),&mut std::io::stdin().lock(),&mut std::io::stdout().lock())}
        })()),
        Some("--clap-stream")=>Some((||{if !(4..=5).contains(&args.len()){return Err("Invalid stream arguments".into());}let path=std::path::Path::new(&args[2]);let index=args[3].to_str().and_then(|s|s.parse::<u32>().ok()).ok_or("Invalid plugin index")?;
            let settings=if let Some(p)=args.get(4){Some(clap_effect::read_json::<clap_effect::Settings>(std::path::Path::new(p))?)}else{None};
            unsafe{clap_effect::stream_effect_settings(path,index,settings.as_ref(),&mut std::io::stdin().lock(),&mut std::io::stdout().lock())}})()),
        Some("--clap-stems")=>Some((||{
            if args.len()!=6{return Err("Invalid stem arguments".into());}
            let project=Project::load(std::path::Path::new(&args[2]))?;
            let mode=match args[3].to_str(){Some("song")=>Mode::Song,Some("pattern")=>Mode::Pattern,Some("session")=>Mode::Session,_=>return Err("Invalid export mode".into())};
            let rack=clap_effect::read_rack(std::path::Path::new(&args[4]))?;
            unsafe{clap_effect::export_native_stems(std::path::Path::new(&args[5]),&project,mode,&rack).map(|_|())}
        })()),
        Some("--clap-rack-export")=>Some((||{
            if args.len()!=6{return Err("Invalid rack export arguments".into());}
            let project=Project::load(std::path::Path::new(&args[2]))?;
            let mode=match args[3].to_str(){Some("song")=>Mode::Song,Some("pattern")=>Mode::Pattern,Some("session")=>Mode::Session,_=>return Err("Invalid export mode".into())};
            // Four bounded native states may exceed the generic 2 MiB reader.
            let rack:Vec<clap_effect::RackSpec>=clap_effect::read_rack(std::path::Path::new(&args[4]))?;
            unsafe{clap_effect::export_rack(&project,mode,&rack,std::path::Path::new(&args[5]))}
        })()),
        Some("--clap-channel-export")=>Some((||{
            if !(8..=9).contains(&args.len()){return Err("Invalid channel export arguments".into());}
            let path=std::path::Path::new(&args[2]);let index=args[3].to_str().and_then(|s|s.parse::<u32>().ok()).ok_or("Invalid plugin index")?;
            let project=Project::load(std::path::Path::new(&args[4]))?;
            let mode=match args[5].to_str(){Some("song")=>Mode::Song,Some("pattern")=>Mode::Pattern,Some("session")=>Mode::Session,_=>return Err("Invalid export mode".into())};
            let track=args[6].to_str().and_then(|s|s.parse::<usize>().ok()).ok_or("Invalid track")?;
            let settings=if let Some(p)=args.get(8){Some(clap_effect::read_json::<clap_effect::Settings>(std::path::Path::new(p))?)}else{None};
            unsafe{clap_effect::export_channel(path,index,&project,mode,track,std::path::Path::new(&args[7]),settings.as_ref())}
        })()),
        Some("--clap-master-export")=>Some((||{if !(7..=8).contains(&args.len()){return Err("Invalid master export arguments".into());}
            let path=std::path::Path::new(&args[2]);let index=args[3].to_str().and_then(|s|s.parse::<u32>().ok()).ok_or("Invalid plugin index")?;
            let project=Project::load(std::path::Path::new(&args[4]))?;
            let mode=match args[5].to_str(){Some("song")=>Mode::Song,Some("pattern")=>Mode::Pattern,Some("session")=>Mode::Session,_=>return Err("Invalid export mode".into())};
            let settings=if let Some(p)=args.get(7){Some(clap_effect::read_json::<clap_effect::Settings>(std::path::Path::new(p))?)}else{None};
            unsafe{clap_effect::export_master(path,index,&project,mode,std::path::Path::new(&args[6]),settings.as_ref())}})()),
        Some("--clap-instrument")=>Some((||{if args.len()!=6{return Err("Invalid instrument arguments".into());}
            let path=std::path::Path::new(&args[2]);let index=args[3].to_str().and_then(|s|s.parse::<u32>().ok()).ok_or("Invalid plugin index")?;
            let request=clap_effect::read_json::<clap_effect::InstrumentRequest>(std::path::Path::new(&args[4]))?;
            let out=unsafe{clap_effect::render_instrument(path,index,&request)}?;clap_effect::write_pcm(std::path::Path::new(&args[5]),&out)})()),
        Some("--clap-render")=>Some((||{if !(6..=8).contains(&args.len()){return Err("Invalid render arguments".into());}let path=std::path::Path::new(&args[2]);let index=args[3].to_str().and_then(|s|s.parse::<u32>().ok()).ok_or("Invalid plugin index")?;
            let pcm=clap_effect::read_pcm(std::path::Path::new(&args[4]))?;let settings=if let Some(p)=args.get(6){Some(clap_effect::read_json::<clap_effect::Settings>(std::path::Path::new(p))?)}else{None};let (out,state)=unsafe{clap_effect::render_with_state(path,index,&pcm,settings.as_ref(),args.len()==8)}?;clap_effect::write_pcm(std::path::Path::new(&args[5]),&out)?;if let Some(p)=args.get(7){std::fs::write(p,serde_json::to_vec(&state).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;}Ok(())})()),
        _=>None
    }
}
fn run_worker(args:&[&std::ffi::OsStr])->Result<(),String>{run_worker_timeout(args,20)}
fn run_worker_timeout(args:&[&std::ffi::OsStr],seconds:u64)->Result<(),String>{
    let mut child=std::process::Command::new(std::env::current_exe().map_err(|e|e.to_string())?).args(args)
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().map_err(|e|e.to_string())?;
    let deadline=std::time::Instant::now()+Duration::from_secs(seconds);
    loop{match child.try_wait(){Ok(Some(s))=>return if s.success(){Ok(())}else{Err(format!("CLAP worker failed ({s}); original clip unchanged"))},Ok(None)=>{},Err(e)=>{let _=child.kill();let _=child.wait();return Err(e.to_string());}}
        if std::time::Instant::now()>=deadline{let _=child.kill();let _=child.wait();return Err("CLAP worker timed out; original clip unchanged".into());}
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn pick_vst3()->Option<PathBuf>{
    match dialog::choice2_default("Select a trusted VST3 library or bundle","Cancel","Binary file","Bundle folder"){
        Some(1)=>file(false,if cfg!(target_os="linux"){"*.so"}else{"*.vst3"}),
        Some(2)=>{let mut d=dialog::NativeFileChooser::new(dialog::NativeFileChooserType::BrowseDir);d.show();let p=d.filename();if p.as_os_str().is_empty(){None}else{Some(p)}},
        _=>None
    }
}
fn scan_vst3_descriptors(path:&std::path::Path)->Result<Vec<rust_gpt_lmms::clap_effect::Descriptor>,String>{
    let tmp=tempfile::tempdir().map_err(|e|e.to_string())?;let out=tmp.path().join("scan.json");
    run_worker(&[std::ffi::OsStr::new("--vst3-scan"),path.as_os_str(),out.as_os_str()])?;
    let entries:Vec<rust_gpt_lmms::vst3_effect::Descriptor>=rust_gpt_lmms::clap_effect::read_json(&out)?;
    entries.into_iter().map(|d|Ok(rust_gpt_lmms::clap_effect::Descriptor{index:u32::try_from(d.index).map_err(|_|"Invalid VST3 class index")?,id:d.id,name:d.name})).collect()
}
fn select_live_clap(selected:usize)->Result<Option<live_insert::Config>,String>{
    use std::ffi::OsStr;use rust_gpt_lmms::clap_effect::{self,Descriptor};
    let track=match dialog::choice2_default(&format!("Insert target: master or selected track {}?",selected+1),"Cancel","Master","Selected track"){Some(1)=>None,Some(2)=>Some(selected),_=>return Ok(None)};
    let instrument=if track.is_some(){match dialog::choice2_default("Channel native processor type","Cancel","Effect","Instrument"){Some(1)=>false,Some(2)=>true,_=>return Ok(None)}}else{false};
    let vst3=match dialog::choice2_default("Native plugin format","Cancel","CLAP","VST3"){Some(1)=>false,Some(2)=>true,_=>return Ok(None)};
    let Some(path)=(if vst3{pick_vst3()}else{file(false,"*.clap")})else{return Ok(None);};let path=path.canonicalize().map_err(|e|e.to_string())?;
    if dialog::choice2_default("Select a trusted native plugin (stereo effects; mono/stereo instruments). Native code runs with your privileges; worker is not a security sandbox.","Cancel","Trust and scan","")!=Some(1){return Ok(None);}
    let plugins:Vec<Descriptor>=if vst3{scan_vst3_descriptors(&path)?}else{
        let tmp=tempfile::tempdir().map_err(|e|e.to_string())?;let list=tmp.path().join("plugins.json");
        run_worker(&[OsStr::new("--clap-scan"),path.as_os_str(),list.as_os_str()])?;clap_effect::read_json(&list)?
    };if plugins.is_empty(){return Err("No plugin descriptors".into());}
    let index=if plugins.len()==1{plugins[0].index}else{let names=plugins.iter().take(32).map(|p|format!("{}: {}",p.index,p.name.chars().take(50).collect::<String>())).collect::<Vec<_>>().join("\n");
        let Some(v)=dialog::input_default(&format!("Choose effect index:\n{names}"),&plugins[0].index.to_string())else{return Ok(None);};v.trim().parse::<u32>().map_err(|_|"Invalid plugin index")?};
    let d=plugins.iter().find(|p|p.index==index).ok_or("Plugin not listed")?;
    let mut settings=match dialog::choice2_default("Native plugin settings","Cancel","Use defaults","Load preset"){
        Some(1)=>clap_effect::Settings{automation:Vec::new(),plugin_id:d.id.clone(),values:Vec::new(),wet:1.,native_state:None},
        Some(2)=>{let Some(p)=file(false,"*.rgpreset")else{return Ok(None);};clap_effect::read_json(&p)?},
        _=>return Ok(None)
    };
    settings.validate_clap()?;if settings.plugin_id!=d.id{return Err("Preset belongs to another plugin".into());}
    if settings.native_state.is_some()&&dialog::choice2_default("Native plugin state can execute plugin code. Load only trusted state.","Cancel","Load state","")!=Some(1){return Ok(None);}
    if instrument{settings.wet=1.;}else{
        let Some(wet)=dialog::input_default("Effect wet mix (0–100 percent)",&format!("{:.2}",settings.wet*100.))else{return Ok(None);};
        settings.wet=wet.trim().parse::<f64>().map_err(|_|"Invalid wet mix")?/100.;
    }settings.validate()?;if vst3{rust_gpt_lmms::vst3_effect::validate_settings(&settings,instrument)?;}else{settings.validate_clap()?;}
    Ok(Some(live_insert::Config{path,index,name:d.name.clone(),track,instrument,vst3,held:live_insert::empty_held(),settings:Some(settings),bypass:Arc::new(std::sync::atomic::AtomicBool::new(false)),failed:Arc::new(std::sync::atomic::AtomicBool::new(false))}))
}
// Keep project state and generated audio temporary; install only a successful
// worker result atomically into the user-selected destination.
fn export_snapshot(configs:&[live_insert::Config],kind:export_job::Kind)->Vec<rust_gpt_lmms::clap_effect::RackSpec>{
    configs.iter().filter(|c|!c.bypass.load(Ordering::Acquire)&&(!matches!(kind,export_job::Kind::Stems)||c.track.is_some()))
        .map(|c|rust_gpt_lmms::clap_effect::RackSpec{path:c.path.clone(),index:c.index,track:c.track,instrument:c.instrument,vst3:c.vst3,settings:c.settings.clone()}).collect()
}
fn route_native_note(configs:&[live_insert::Config],track:usize,key:u8,velocity:u8,playing:bool)->bool{
    if key>=128{return false;}
    // Release on every native instrument, even if the selected track changed
    // between note-on and note-off. Presses route only to the selected target.
    if velocity==0{for c in configs.iter().filter(|c|c.instrument){c.held[key as usize].store(0,Ordering::Release);}}
    if !playing{return false;}
    if let Some(c)=configs.iter().find(|c|c.instrument&&c.track==Some(track)&&!c.bypass.load(Ordering::Acquire)&&!c.failed.load(Ordering::Acquire)){
        c.held[key as usize].store(velocity.min(127),Ordering::Release);true
    }else{false}
}
fn choose_saved_insert(rack:&[rust_gpt_lmms::clap_effect::SavedInsert],selected:usize)->Option<usize>{
    let target=match dialog::choice2_default(&format!("Choose insert target: master or track {}?",selected+1),"Cancel","Master","Selected track"){Some(1)=>None,Some(2)=>Some(selected),_=>return None};
    rack.iter().position(|c|c.track==target)
}
fn saved_config(c:&live_insert::Config)->Result<rust_gpt_lmms::clap_effect::SavedInsert,String>{
    Ok(rust_gpt_lmms::clap_effect::SavedInsert{track:c.track,instrument:c.instrument,vst3:c.vst3,name:c.name.clone(),settings:c.settings.clone().ok_or("Missing native plugin identity")?,bypass:c.bypass.load(Ordering::Acquire)})
}
fn matches_saved(c:&live_insert::Config,s:&rust_gpt_lmms::clap_effect::SavedInsert)->bool{
    c.track==s.track&&c.instrument==s.instrument&&c.vst3==s.vst3&&c.settings.as_ref()==Some(&s.settings)
}
fn missing_native(p:&Project,configs:&[live_insert::Config],stems:bool)->bool{
    p.native_rack.iter().any(|s|!s.bypass&&(!stems||s.track.is_some())&&!configs.iter().any(|c|matches_saved(c,s)))
}
fn reconcile_native(p:&Project,configs:&mut Vec<live_insert::Config>){
    configs.retain(|c|p.native_rack.iter().any(|s|matches_saved(c,s)));
    for c in configs{if let Some(s)=p.native_rack.iter().find(|s|matches_saved(c,s)){c.bypass.store(s.bypass,Ordering::Release);if s.bypass{c.clear_notes();}}}
}
fn relink_native(item:&rust_gpt_lmms::clap_effect::SavedInsert)->Result<Option<live_insert::Config>,String>{
    use std::ffi::OsStr;use rust_gpt_lmms::clap_effect::{self,Descriptor};
    let Some(path)=(if item.vst3{pick_vst3()}else{file(false,"*.clap")})else{return Ok(None);};let path=path.canonicalize().map_err(|e|e.to_string())?;
    if dialog::choice2_default(&format!("Relink {} ({}). Only choose a trusted library. Native code and saved state run with your privileges; worker is not a sandbox.",item.name,item.settings.plugin_id),"Cancel","Trust and scan","")!=Some(1){return Ok(None);}
    let descriptors:Vec<Descriptor>=if item.vst3{scan_vst3_descriptors(&path)?}else{
        let tmp=tempfile::tempdir().map_err(|e|e.to_string())?;let list=tmp.path().join("plugins.json");
        run_worker(&[OsStr::new("--clap-scan"),path.as_os_str(),list.as_os_str()])?;clap_effect::read_json(&list)?
    };
    let d=clap_effect::resolve_saved_insert(item,&descriptors)?;
    if item.settings.native_state.is_some()&&dialog::choice2_default("Load this project's trusted native plugin state when playing or exporting?","Cancel","Authorize state","")!=Some(1){return Ok(None);}
    Ok(Some(live_insert::Config{path,index:d.index,name:item.name.clone(),track:item.track,instrument:item.instrument,vst3:item.vst3,held:live_insert::empty_held(),settings:Some(item.settings.clone()),bypass:Arc::new(std::sync::atomic::AtomicBool::new(item.bypass)),failed:Arc::new(std::sync::atomic::AtomicBool::new(false))}))
}
fn render_clap_pattern(pattern:rust_gpt_lmms::Pattern,bpm:u16,swing:f32,bar:u8)->Result<Option<AudioClip>,String>{
    use std::ffi::OsStr;
    use rust_gpt_lmms::clap_effect::{self,Descriptor,InstrumentRequest};
    if pattern.is_empty(){return Err("Select a pattern containing notes first".into());}
    let Some(path)=file(false,"*.clap")else{return Ok(None);};let path=std::fs::canonicalize(path).map_err(|e|e.to_string())?;
    if dialog::choice2_default("Render a trusted CLAP instrument at its default settings. Native plugins run with your privileges; this worker is not a sandbox.","Cancel","Trust and scan","")!=Some(1){return Ok(None);}
    let tmp=tempfile::tempdir().map_err(|e|e.to_string())?;let listing=tmp.path().join("plugins.json");let input=tmp.path().join("pattern.json");let output=tmp.path().join("out.raw");
    run_worker(&[OsStr::new("--clap-scan"),path.as_os_str(),listing.as_os_str()])?;
    let plugins:Vec<Descriptor>=clap_effect::read_json(&listing)?;
    if plugins.is_empty(){return Err("No CLAP descriptors".into());}
    let index=if plugins.len()==1{plugins[0].index}else{let names=plugins.iter().take(32).map(|p|format!("{}: {}",p.index,p.name.chars().take(50).collect::<String>())).collect::<Vec<_>>().join("\n");
        let Some(v)=dialog::input_default(&format!("Choose instrument index:\n{names}"),&plugins[0].index.to_string())else{return Ok(None);};v.trim().parse::<u32>().map_err(|_|"Invalid plugin index")?};
    let d=plugins.iter().find(|p|p.index==index).ok_or("Plugin not listed")?;
    std::fs::write(&input,serde_json::to_vec(&InstrumentRequest{pattern,bpm,swing}).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
    run_worker(&[OsStr::new("--clap-instrument"),path.as_os_str(),OsStr::new(&index.to_string()),input.as_os_str(),output.as_os_str()])?;
    let pcm=clap_effect::read_pcm(&output)?;let expected=(240.0/bpm as f64*RATE as f64).round()as usize;if pcm.len()!=expected{return Err("Unexpected instrument duration".into());}
    let mut a=AudioClip::from_pcm(format!("CLAP: {}",d.name),pcm,bar)?;a.fade=0;Ok(Some(a))
}
fn apply_vst3_effect(clip:&AudioClip)->Result<Option<AudioClip>,String>{
    use std::ffi::OsStr;use rust_gpt_lmms::{clap_effect,vst3_effect};
    let path=match dialog::choice2_default("Select a trusted VST3 effect library or bundle","Cancel","Binary file","Bundle folder"){
        Some(1)=>{let Some(p)=file(false,if cfg!(target_os="linux"){"*.so"}else{"*.vst3"})else{return Ok(None);};p},
        Some(2)=>{let mut d=dialog::NativeFileChooser::new(dialog::NativeFileChooserType::BrowseDir);d.show();let p=d.filename();if p.as_os_str().is_empty(){return Ok(None);}p},
        _=>return Ok(None)
    };
    let path=path.canonicalize().map_err(|e|e.to_string())?;
    if dialog::choice2_default("Native VST3 libraries run with your privileges. Only scan trusted files. Offline stereo effects only; default settings.","Cancel","Trust and scan","")!=Some(1){return Ok(None);}
    let tmp=tempfile::tempdir().map_err(|e|e.to_string())?;let scan=tmp.path().join("classes.json");let input=tmp.path().join("input.raw");let output=tmp.path().join("output.raw");
    run_worker(&[OsStr::new("--vst3-scan"),path.as_os_str(),scan.as_os_str()])?;
    let list:Vec<vst3_effect::Descriptor>=clap_effect::read_json(&scan)?;
    if list.is_empty(){return Err("No VST3 audio classes found".into());}
    let index=if list.len()==1{list[0].index}else{
        let names=list.iter().take(32).map(|d|format!("{}: {}",d.index,d.name)).collect::<Vec<_>>().join("\n");
        let Some(answer)=dialog::input_default(&format!("Choose VST3 effect class:\n{names}"),&list[0].index.to_string())else{return Ok(None);};
        answer.trim().parse::<i32>().map_err(|_|"Invalid class index")?
    };
    let d=list.iter().find(|d|d.index==index).ok_or("Class not listed")?;
    let Some(wet)=dialog::input_default("Effect wet mix (0–100 percent)","100")else{return Ok(None);};
    let wet=wet.trim().parse::<f32>().map_err(|_|"Invalid wet mix")?/100.;if !wet.is_finite()||!(0.0..=1.).contains(&wet){return Err("Invalid wet mix".into());}
    let pcm:Vec<[i16;2]>=(0..clip.frames()).map(|i|clip.sample(i).unwrap_or([0.;2]).map(|x|(x.clamp(-1.,32767./32768.)*32768.).round()as i16)).collect();
    clap_effect::write_pcm(&input,&pcm)?;
    run_worker(&[OsStr::new("--vst3-render"),path.as_os_str(),OsStr::new(&index.to_string()),OsStr::new(&d.id),input.as_os_str(),output.as_os_str(),OsStr::new(&wet.to_string())])?;
    let pcm=clap_effect::read_pcm(&output)?;if pcm.len()!=clip.frames(){return Err("VST3 effect changed duration".into());}
    let mut result=AudioClip::from_pcm(format!("{} + {}",clip.name,d.name),pcm,clip.start_bar)?;result.fade=0;result.sampler=clip.sampler;Ok(Some(result))
}
fn apply_clap_effect(clip:&AudioClip)->Result<Option<AudioClip>,String>{
    use std::ffi::OsStr;
    use rust_gpt_lmms::clap_effect::{self,Descriptor,Parameter,Settings};
    let Some(path)=file(false,"*.clap")else{return Ok(None);};
    let path=std::fs::canonicalize(path).map_err(|e|e.to_string())?;
    if dialog::choice2_default("Native plugins run with your privileges, even in a worker. Only proceed if you trust the selected file. Process offline with optional parameter settings?","Cancel","Trust and scan","")!=Some(1){return Ok(None);}
    let tmp=tempfile::tempdir().map_err(|e|e.to_string())?;
    let scan=tmp.path().join("plugins.json");let input=tmp.path().join("input.raw");let output=tmp.path().join("output.raw");
    run_worker(&[OsStr::new("--clap-scan"),path.as_os_str(),scan.as_os_str()])?;
    if std::fs::metadata(&scan).map_err(|e|e.to_string())?.len()>2*1024*1024{return Err("Plugin list too large".into());}
    let plugins:Vec<Descriptor>=serde_json::from_slice(&std::fs::read(scan).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
    if plugins.is_empty(){return Err("No compatible CLAP descriptors".into());}
    let index=if plugins.len()==1{plugins[0].index}else{
        let names=plugins.iter().take(32).map(|d|format!("{}: {}",d.index,d.name.chars().take(50).collect::<String>())).collect::<Vec<_>>().join("\n");
        let Some(answer)=dialog::input_default(&format!("Choose plugin index:\n{names}"),&plugins[0].index.to_string())else{return Ok(None);};
        answer.trim().parse::<u32>().map_err(|_|"Invalid plugin index")?
    };
    let d=plugins.iter().find(|d|d.index==index).ok_or("Plugin not listed")?;
    let params_path=tmp.path().join("params.json");let config=tmp.path().join("config.json");
    run_worker(&[OsStr::new("--clap-params"),path.as_os_str(),OsStr::new(&index.to_string()),params_path.as_os_str()])?;
    let params:Vec<Parameter>=clap_effect::read_json(&params_path)?;
    let mut settings=Settings{automation:Vec::new(),plugin_id:d.id.clone(),values:Vec::new(),wet:1.,native_state:None};
    match dialog::choice2_default("CLAP effect settings","Cancel","Edit values","Load preset"){
        Some(1)=>{
            let mut rows=params.iter().take(24).map(|p|format!("{}: {} [{:.4}..{:.4}] current {:.4}",p.id,p.name.chars().take(35).collect::<String>(),p.min,p.max,p.value)).collect::<Vec<_>>();
            if params.len()>24{rows.push(format!("Showing first 24 of {} editable parameters",params.len()));}
            let Some(answer)=dialog::input_default(&format!("Enter ID=value pairs, separated by commas. Blank keeps defaults.\n{}",rows.join("\n")),"")else{return Ok(None);};
            for pair in answer.split(',').map(str::trim).filter(|s|!s.is_empty()){
                let (k,v)=pair.split_once('=').ok_or("Use ID=value pairs")?;
                let id=k.trim().parse::<u32>().map_err(|_|"Invalid parameter ID")?;let v=v.trim().parse::<f64>().map_err(|_|"Invalid parameter value")?;
                let p=params.iter().find(|p|p.id==id).ok_or("Unknown parameter ID")?;
                if !v.is_finite()||v<p.min||v>p.max||(p.stepped&&v.fract()!=0.){return Err(format!("Invalid value for {}",p.name));}
                settings.values.push((id,v));
            }
            let Some(wet)=dialog::input_default("Wet mix (0–100 percent)","100")else{return Ok(None);};
            settings.wet=wet.trim().parse::<f64>().map_err(|_|"Invalid wet mix")?/100.;
        }
        Some(2)=>{let Some(p)=file(false,"*.rgpreset")else{return Ok(None);};settings=clap_effect::read_json(&p)?;},
        _=>return Ok(None)
    }
    settings.validate()?;if settings.plugin_id!=d.id{return Err("Preset belongs to another plugin".into());}
    if settings.native_state.is_some()&&dialog::choice2_default("This preset contains native plugin state. Only load state from a trusted source.","Cancel","Load state","")!=Some(1){return Ok(None);}
    for &(id,v) in &settings.values{let p=params.iter().find(|p|p.id==id).ok_or("Preset references an unavailable parameter")?;if v<p.min||v>p.max||(p.stepped&&v.fract()!=0.){return Err(format!("Preset value invalid for {}",p.name));}}
    let save_path=match dialog::choice2_default("Save effect preset (including native state if supported)?","Cancel","Render only","Save preset"){
        Some(1)=>None,
        Some(2)=>{let Some(p)=file(true,"*.rgpreset")else{return Ok(None);};Some(with_ext(p,"rgpreset"))},
        _=>return Ok(None),
    };
    clap_effect::save_settings(&config,&settings)?;
    let pcm:Vec<[i16;2]>=(0..clip.frames()).map(|i|clip.sample(i).unwrap_or([0.;2]).map(|x|(x.clamp(-1.,32767./32768.)*32768.).round()as i16)).collect();
    clap_effect::write_pcm(&input,&pcm)?;
    let index_text=index.to_string();let state_path=tmp.path().join("state.json");
    let mut args=vec![OsStr::new("--clap-render"),path.as_os_str(),OsStr::new(&index_text),input.as_os_str(),output.as_os_str(),config.as_os_str()];
    if save_path.is_some(){args.push(state_path.as_os_str());}
    run_worker(&args)?;
    let pcm=clap_effect::read_pcm(&output)?;
    if pcm.len()!=clip.frames(){return Err("Plugin changed clip duration unexpectedly".into());}
    if let Some(p)=save_path{settings.native_state=clap_effect::read_json(&state_path)?;if settings.native_state.is_some(){settings.values.clear();}clap_effect::save_settings(&p,&settings)?;}
    let mut result=AudioClip::from_pcm(format!("{} + {}",clip.name,d.name),pcm,clip.start_bar)?;
    result.fade=0;result.sampler=clip.sampler;Ok(Some(result))
}
fn audio_smoke()->Result<(),String>{
    let mut audio=Audio::new()?;
    let mut project=Project::demo();project.preview=0;
    let shared=Arc::new(Mutex::new((0,ProjectSnapshot::new(project)?)));
    let meters=Arc::new(std::array::from_fn(|_|AtomicUsize::new(0)));
    let active=Arc::new(std::array::from_fn(|_|AtomicUsize::new(0)));
    let gate=Arc::new(AtomicUsize::new(devices::WAIT));
    let pos=audio.play(shared,Mode::Song,true,meters.clone(),active,gate.clone(),&[])?;
    let deadline=std::time::Instant::now()+Duration::from_secs(8);
    let mut seen_signal=false;
    while std::time::Instant::now()<deadline{
        seen_signal|=meters.iter().any(|v|v.load(Ordering::Relaxed)>0);
        if seen_signal&&pos.load(Ordering::Relaxed)>0&&gate.load(Ordering::Acquire)==1{break;}
        std::thread::sleep(Duration::from_millis(5));
    }
    if !seen_signal||pos.load(Ordering::Relaxed)==0||gate.load(Ordering::Acquire)!=1{return Err("Virtual playback did not produce meter, clock and capture-gate activity".into());}
    let sink=audio.sink.as_ref().ok_or("No playback sink")?;
    sink.pause();if !sink.is_paused(){return Err("Pause failed".into());}
    sink.play();if sink.is_paused(){return Err("Resume failed".into());}
    audio.stop();if audio.sink.is_some(){return Err("Stop failed".into());}
    println!("Virtual output: signal, transport, capture gate, pause/resume/stop passed");Ok(())
}
fn render_stress()->Result<(),String>{
    let mut p=Project::default();p.bpm=240;p.swing=0.3;
    for (i,t) in p.tracks.iter_mut().enumerate(){
        t.voice=if i%2==0{Voice::Triple}else{Voice::Fm};t.gain=0.18;t.fx.compression=0.3;t.fx.reverb_send=0.15;t.fx.bus=1+(i%2)as u8;
        t.synth.delay=0.15;t.synth.release=0.12;
        let mut pat=rust_gpt_lmms::Pattern::default();for step in [0,4,8,12]{for row in [24,28,31,36]{pat.notes[row][step]=true;pat.lengths[row][step]=4;pat.velocities[row][step]=80;}}
        t.set_pattern(0,pat);t.bars[0]=true;t.bars[1]=true;
    }
    let start=std::time::Instant::now();let mut engine=LiveSequencer::new(p,Mode::Song,false)?;let mut n=0usize;let mut peak=0.0f32;
    while let Some(v)=engine.next_frame(){for x in v{if !x.is_finite()||x.abs()>1.{return Err("Stress render emitted invalid sample".into());}peak=peak.max(x.abs());}n+=1;}
    if n!=RATE as usize*2||peak<0.01{return Err(format!("Stress render invalid duration or peak: {n}, {peak}"));}
    let elapsed=start.elapsed().as_secs_f64();println!("16-track dense render: {n} frames, {:.3}s elapsed, {:.2}x real time, peak {:.3}",elapsed,2.0/elapsed.max(0.000001),peak);Ok(())
}
// Native GUI workers must initialize and pump windows on their process main
// thread, not the enlarged-stack audio/render worker thread.
#[inline(never)]
fn plugin_editor_worker(fixture:bool,smoke:Option<bool>)->Result<(),String>{
    use rust_gpt_lmms::clap_effect::{self,editor::Action};
    let args:Vec<_>=std::env::args_os().collect();
    if args.len()!=6{return Err("Invalid editor arguments".into());}
    let path=std::path::Path::new(&args[2]);let index=args[3].to_str().and_then(|s|s.parse::<u32>().ok()).ok_or("Invalid editor index")?;
    let settings=clap_effect::read_json::<clap_effect::Settings>(std::path::Path::new(&args[4]))?;
    let output=std::path::Path::new(&args[5]);
    let result=if fixture{
        let deadline=std::time::Instant::now()+Duration::from_secs(3);
        unsafe{clap_effect::editor::edit(path,index,&settings,||{std::thread::sleep(Duration::from_millis(5));if std::time::Instant::now()>=deadline{Action::Cancel}else{Action::Continue}})}?
    }else{
        let _app=app::App::default().with_scheme(app::Scheme::Gtk);
        let (tx,rx)=app::channel::<Action>();let mut win=Window::new(100,100,440,105,"Native plugin editor");
        let _label=Frame::new(12,8,416,40,"Edit the plugin window, then apply or cancel.");
        let mut apply=Button::new(12,60,204,32,"Apply and close");apply.set_callback(move |_|tx.send(Action::Apply));
        let mut cancel=Button::new(224,60,204,32,"Cancel");cancel.set_callback(move |_|tx.send(Action::Cancel));
        win.end();win.set_callback(move |_|tx.send(Action::Cancel));win.show();
        let mut embedded=None;
        let mut create_parent=|w:u32,h:u32|->Result<usize,String>{
            let mut parent=Window::new(80,220,w as i32,h as i32,"CLAP native editor");parent.end();parent.set_callback(move |_|tx.send(Action::Cancel));parent.show();app::check();
            let handle=parent.raw_handle()as usize;embedded=Some(parent);Ok(handle)
        };
        let began=std::time::Instant::now();
        let result=unsafe{clap_effect::editor::edit_with_parent(path,index,&settings,Some(&mut create_parent),||{
            app::check();std::thread::sleep(Duration::from_millis(8));
            if let Some(apply)=smoke{if began.elapsed()>Duration::from_millis(750){return if apply{Action::Apply}else{Action::Cancel};}}
            rx.recv().unwrap_or(Action::Continue)
        })};
        if let Some(mut parent)=embedded{parent.hide();}win.hide();result?
    };
    if let Some(s)=result{clap_effect::save_settings(output,&s)?;}Ok(())
}
#[inline(never)]
fn vst3_editor_worker(smoke:Option<bool>)->Result<(),String>{
    use vst3::{ComPtr,Steinberg::{IPlugView,IPlugViewTrait,ViewRect,kResultOk}};
    use rust_gpt_lmms::{clap_effect,vst3_effect};
    let args:Vec<_>=std::env::args_os().collect();if args.len()!=6{return Err("Invalid VST3 editor arguments".into());}
    let path=std::path::Path::new(&args[2]);let index=args[3].to_str().and_then(|v|v.parse::<i32>().ok()).ok_or("Invalid VST3 index")?;
    let settings=clap_effect::read_json::<clap_effect::Settings>(std::path::Path::new(&args[4]))?;
    let _application=app::App::default().with_scheme(app::Scheme::Gtk);
    let result=unsafe{vst3_effect::configure(path,index,&settings,|controller,params|{
        let choice=if smoke.is_some(){Some(2)}else{dialog::choice2_default("VST3 stopped-transport editor","Cancel","Parameter values","Native window")};
        if choice==Some(1){
            let labels=params.iter().take(24).map(|p|format!("{}: {} = {:.4} ({} steps)",p.id,p.name,p.value,p.steps)).collect::<Vec<_>>().join("\n");
            let Some(text)=dialog::input_default(&format!("Enter normalized ID=value pairs (0–1).\n{labels}"),"")else{return Ok(None);};
            let mut values=Vec::new();for x in text.split(',').map(str::trim).filter(|x|!x.is_empty()){
                let (id,v)=x.split_once('=').ok_or("Use ID=value pairs")?;values.push((id.trim().parse::<u32>().map_err(|_|"Invalid parameter ID")?,v.trim().parse::<f64>().map_err(|_|"Invalid value")?));}
            return Ok(Some(values));
        }
        if choice!=Some(2){return Ok(None);}
        use vst3::Steinberg::Vst::IEditControllerTrait;
        let view=ComPtr::<IPlugView>::from_raw(controller.createView(b"editor\0".as_ptr().cast())).ok_or("Plugin has no native editor")?;
        #[cfg(target_os="windows")]let api=b"HWND\0";
        #[cfg(not(target_os="windows"))]let api=b"X11EmbedWindowID\0";
        if view.isPlatformTypeSupported(api.as_ptr().cast())!=kResultOk{return Err("Plugin does not support this native window platform".into());}
        let mut rect:ViewRect=std::mem::zeroed();if view.getSize(&mut rect)!=kResultOk{return Err("Cannot obtain plugin editor size".into());}
        let w=rect.right.saturating_sub(rect.left);let h=rect.bottom.saturating_sub(rect.top);
        if !(64..=1600).contains(&w)||!(64..=1000).contains(&h){return Err("Unsupported native editor dimensions".into());}
        let (tx,rx)=app::channel::<bool>();let mut controls=Window::new(60,60,400,82,"VST3 editor controls");
        let mut apply=Button::new(10,12,185,48,"Apply");apply.set_callback(move |_|tx.send(true));
        let mut cancel=Button::new(205,12,185,48,"Cancel");cancel.set_callback(move |_|tx.send(false));controls.end();controls.set_callback(move |_|tx.send(false));
        let mut window=Window::new(80,175,w,h,"VST3 native editor");window.end();window.set_callback(move |_|tx.send(false));window.show();controls.show();app::check();
        let host=vst3_gui::FrameHost::new(window.clone());let frame=host.to_com_ptr::<vst3::Steinberg::IPlugFrame>().ok_or("Cannot allocate VST3 frame")?;
        if view.setFrame(frame.as_ptr())!=kResultOk{return Err("Native editor frame rejected".into());}
        let parent=window.raw_handle()as *mut std::ffi::c_void;
        if view.attached(parent,api.as_ptr().cast())!=kResultOk{let _=view.setFrame(std::ptr::null_mut());host.clear();window.hide();controls.hide();return Err("Native editor attachment failed".into());}
        let began=std::time::Instant::now();
        let accepted=loop{app::check();host.pump();if let Some(value)=rx.recv(){break value;}if let Some(accept)=smoke{if began.elapsed()>Duration::from_millis(750){break accept;}}std::thread::sleep(Duration::from_millis(8));};
        let removed=view.removed();let _=view.setFrame(std::ptr::null_mut());host.clear();window.hide();controls.hide();if removed!=kResultOk{return Err("Native editor removal failed".into());}
        Ok(if accepted{Some(Vec::new())}else{None})
    })}?;
    if let Some(mut result)=result{
        if smoke.is_some(){clap_effect::save_settings(std::path::Path::new(&args[5]),&result)?;return Ok(());}
        let existing=result.automation.iter().map(|p|format!("{}:{}={}",p.frame as f64/rust_gpt_lmms::RATE as f64,p.id,p.value)).collect::<Vec<_>>().join(", ");
        let choice=dialog::choice2_default("VST3 automation: seconds from playback/export start; normalized values. Points repeat on a new transport start.","Keep points","Edit points","Clear points");
        if choice==Some(2){result.automation.clear();}
        else if choice==Some(1){if let Some(text)=dialog::input_default("Automation: seconds:ID=value, separated by commas (example 0:17=0.25, 2:17=0.75)",&existing){
            let mut points=Vec::new();for item in text.split(',').map(str::trim).filter(|s|!s.is_empty()){
                let (time,rest)=item.split_once(':').ok_or("Use seconds:ID=value")?;let (id,value)=rest.split_once('=').ok_or("Use seconds:ID=value")?;
                let time=time.trim().parse::<f64>().map_err(|_|"Invalid automation time")?;
                if !time.is_finite()||!(0.0..=3600.).contains(&time){return Err("Invalid automation time".into());}
                points.push(clap_effect::AutomationPoint{frame:(time*rust_gpt_lmms::RATE as f64).round()as u64,id:id.trim().parse().map_err(|_|"Invalid automation parameter")?,value:value.trim().parse().map_err(|_|"Invalid automation value")?});
            }points.sort_by_key(|p|(p.frame,p.id));result.automation=points;
        }}
        vst3_effect::validate_settings(&result,false)?;clap_effect::save_settings(std::path::Path::new(&args[5]),&result)?;
    }Ok(())
}
// Modal graphical lane: user chooses a parameter and a time/value viewport.
// No plugin code is opened by this dialog; the worker validates real parameter
// ranges and IDs before playback/export. Only explicit Apply changes settings.
fn native_automation_dialog(saved:&rust_gpt_lmms::clap_effect::SavedInsert)->Result<Option<rust_gpt_lmms::clap_effect::Settings>,String>{
    let suggested=saved.settings.values.first().map(|x|x.0).or_else(||saved.settings.automation.first().map(|p|p.id)).unwrap_or(0);
    let Some(answer)=dialog::input_default("Parameter ID, time window seconds, minimum, maximum (VST3 always 0 to 1). See the plugin editor or documentation for valid CLAP IDs/ranges.",&format!("{suggested}, 30, 0, 1"))else{return Ok(None);};
    let parts:Vec<_>=answer.split(',').map(str::trim).collect();if parts.len()!=4{return Err("Enter ID, seconds, minimum, maximum".into());}
    let id=parts[0].parse::<u32>().map_err(|_|"Invalid parameter ID")?;let seconds=parts[1].parse::<f64>().map_err(|_|"Invalid time range")?;
    let low=parts[2].parse::<f64>().map_err(|_|"Invalid minimum")?;let high=parts[3].parse::<f64>().map_err(|_|"Invalid maximum")?;
    if !seconds.is_finite()||!(0.1..=3600.).contains(&seconds)||!low.is_finite()||!high.is_finite()||low>=high||!(high-low).is_finite()||saved.vst3&&(low!=0.||high!=1.){return Err("Invalid automation viewport".into());}
    automation_window(saved,id,seconds,low,high,None)
}
fn edit_automation_point(pts:&mut Vec<rust_gpt_lmms::clap_effect::AutomationPoint>,id:u32,frames:u64,frame:u64,value:f64,remove:bool){
    use rust_gpt_lmms::clap_effect::AutomationPoint;
    if remove{
        if let Some((i,p))=pts.iter().enumerate().filter(|(_,p)|p.id==id&&p.frame<=frames).min_by_key(|(_,p)|p.frame.abs_diff(frame)){
            if p.frame.abs_diff(frame)<=frames/20+1{pts.remove(i);}
        }
    }else if let Some(p)=pts.iter_mut().find(|p|p.id==id&&p.frame==frame){p.value=value;}
    else if pts.len()<4096{pts.push(AutomationPoint{frame,id,value});}
    pts.sort_by_key(|p|(p.frame,p.id));
}
fn automation_window(saved:&rust_gpt_lmms::clap_effect::SavedInsert,id:u32,seconds:f64,low:f64,high:f64,smoke:Option<bool>)->Result<Option<rust_gpt_lmms::clap_effect::Settings>,String>{
    let frames=(seconds*rust_gpt_lmms::RATE as f64).round()as u64;
    let data=Rc::new(RefCell::new(saved.settings.automation.clone()));
    let (tx,rx)=app::channel::<bool>();let mut window=Window::new(120,120,800,430,"Native parameter automation");
    let label=format!("Parameter {id} • 0–{seconds:.2}s • left-click add, right-click nearest point to remove");
    let _label=Frame::new(12,8,776,36,label.as_str());
    let mut plot=Frame::new(55,55,720,310,"");let draw_data=data.clone();
    plot.draw(move|w|{
        let (x,y,ww,hh)=(w.x(),w.y(),w.w(),w.h());
        rect(x,y,ww,hh,0x202831);for i in 0..=10{let px=x+i*(ww-1)/10;rect(px,y,1,hh,0x394554);}
        for i in 0..=4{let py=y+i*(hh-1)/4;rect(x,py,ww,1,0x394554);}
        let pts=draw_data.borrow();let mut prev=None;
        for p in pts.iter().filter(|p|p.id==id&&p.frame<=frames){
            let px=x+(p.frame as f64/frames as f64*(ww-1)as f64).round()as i32;let py=y+((1.-((p.value-low)/(high-low)).clamp(0.,1.))*(hh-1)as f64).round()as i32;
            if let Some((a,b))=prev{draw::set_draw_color(c(BLUE));draw::draw_line(a,b,px,py);}rect(px-3,py-3,7,7,GREEN);prev=Some((px,py));
        }
    });
    let click_data=data.clone();plot.handle(move|w,e|{
        if e!=Event::Push{return false;}
        let nx=((app::event_x()-w.x())as f64/(w.w()-1)as f64).clamp(0.,1.);
        let ny=((app::event_y()-w.y())as f64/(w.h()-1)as f64).clamp(0.,1.);
        let frame=(nx*frames as f64).round()as u64;let value=low+(1.-ny)*(high-low);
        let mut pts=click_data.borrow_mut();
        edit_automation_point(&mut pts,id,frames,frame,value,app::event_mouse_button()==app::MouseButton::Right);
        drop(pts);w.redraw();true
    });
    let mut apply=Button::new(455,382,150,32,"Apply");apply.set_callback(move |_|tx.send(true));
    let mut cancel=Button::new(625,382,150,32,"Cancel");cancel.set_callback(move |_|tx.send(false));
    window.end();window.make_modal(true);window.set_callback(move |_|tx.send(false));window.show();
    // The isolated GUI smoke command exercises the real modal window, point
    // edit logic, repaint and Apply/Cancel callbacks without a native library.
    if let Some(accept)=smoke{
        let data=data.clone();let mut redraw=plot.clone();
        app::add_timeout3(0.1,move |_|{
            {let mut points=data.borrow_mut();
                edit_automation_point(&mut points,id,frames,frames/2,0.75,false);
                edit_automation_point(&mut points,id,frames,frames/2,0.25,false);
                edit_automation_point(&mut points,id,frames,frames/4,0.5,false);
                edit_automation_point(&mut points,id,frames,frames/4,0.,true);
            }
            redraw.redraw();
            if accept{apply.do_callback();}else{cancel.do_callback();}
        });
    }
    let accepted=loop{app::check();if let Some(v)=rx.recv(){break v;}if !window.shown(){break false;}std::thread::sleep(Duration::from_millis(8));};window.hide();
    if !accepted{return Ok(None);}let mut s=saved.settings.clone();s.automation=data.borrow().clone();
    if saved.vst3{rust_gpt_lmms::vst3_effect::validate_settings(&s,saved.instrument)?;}else{s.validate_clap()?;}Ok(Some(s))
}
#[inline(never)]
fn automation_gui_smoke()->Result<(),String>{
    use rust_gpt_lmms::clap_effect::{SavedInsert,Settings,AutomationPoint};
    let _app=app::App::default().with_scheme(app::Scheme::Gtk);
    let saved=SavedInsert{track:Some(0),instrument:false,vst3:true,name:"Automation smoke fixture".into(),
        settings:Settings{plugin_id:"00112233445566778899aabbccddeeff".into(),values:vec![(17,0.5)],wet:1.,native_state:None,
        automation:vec![AutomationPoint{frame:0,id:99,value:0.5}]},bypass:false};
    let result=automation_window(&saved,17,2.,0.,1.,Some(true))?.ok_or("Smoke Apply cancelled")?;
    let expected=vec![AutomationPoint{frame:0,id:99,value:0.5},AutomationPoint{frame:rust_gpt_lmms::RATE as u64,id:17,value:0.25}];
    if result.automation!=expected{return Err("Automation Apply point mismatch".into());}
    if automation_window(&saved,17,2.,0.,1.,Some(false))?.is_some(){return Err("Automation Cancel applied changes".into());}
    if saved.settings.automation.len()!=1{return Err("Original settings mutated".into());}Ok(())
}
fn edit_native_config(c:&live_insert::Config)->Result<Option<rust_gpt_lmms::clap_effect::Settings>,String>{
    use std::ffi::OsStr;use rust_gpt_lmms::clap_effect;
    let input=c.settings.as_ref().ok_or("Missing linked plugin settings")?;
    let tmp=tempfile::tempdir().map_err(|e|e.to_string())?;let old=tmp.path().join("old.json");let new=tmp.path().join("new.json");
    clap_effect::save_settings(&old,input)?;let index=c.index.to_string();
    run_worker_timeout(&[OsStr::new(if c.vst3{"--vst3-editor"}else{"--clap-editor"}),c.path.as_os_str(),OsStr::new(&index),old.as_os_str(),new.as_os_str()],600)?;
    if !new.is_file(){return Ok(None);}
    let result:clap_effect::Settings=clap_effect::read_json(&new)?;if c.vst3{rust_gpt_lmms::vst3_effect::validate_settings(&result,c.instrument)?;}else{result.validate_clap()?;}
    if result.plugin_id!=input.plugin_id||result.wet!=input.wet{return Err("Editor returned incompatible settings".into());}Ok(Some(result))
}
fn main() {
    let command=std::env::args_os().nth(1);
    if command.as_deref().is_some_and(|v|v=="--loopback-reference"||v=="--measure-loopback"){
        let args:Vec<_>=std::env::args_os().collect();
        let result=if command.as_deref().is_some_and(|v|v=="--loopback-reference")&&args.len()==3{
            rust_gpt_lmms::calibration::reference_wav(std::path::Path::new(&args[2]))
        }else if command.as_deref().is_some_and(|v|v=="--measure-loopback")&&args.len()==4{
            rust_gpt_lmms::calibration::measure_wav(std::path::Path::new(&args[2]),std::path::Path::new(&args[3]))
                .and_then(|m|serde_json::to_string_pretty(&m).map_err(|e|e.to_string())).map(|s|println!("{s}"))
        }else{Err("Use --loopback-reference output.wav or --measure-loopback reference.wav recorded.wav".into())};
        if let Err(e)=result{eprintln!("{e}");std::process::exit(1);}return;
    }
    if command.as_deref().is_some_and(|v|v=="--automation-gui-smoke"){if let Err(e)=automation_gui_smoke(){eprintln!("{e}");std::process::exit(1);}return;}
    if command.as_deref().is_some_and(|v|v=="--clap-editor-smoke-apply"||v=="--clap-editor-smoke-cancel"||v=="--vst3-editor-smoke-apply"||v=="--vst3-editor-smoke-cancel"){
        let cmd=command.as_ref().unwrap().to_string_lossy();let apply=cmd.ends_with("-apply");
        let result=if cmd.starts_with("--clap"){plugin_editor_worker(false,Some(apply))}else{vst3_editor_worker(Some(apply))};
        if let Err(e)=result{eprintln!("Native GUI qualification: {e}");std::process::exit(1);}return;
    }
    if command.as_deref().is_some_and(|v|v=="--vst3-editor"){if let Err(e)=vst3_editor_worker(None){eprintln!("VST3 editor: {e}");std::process::exit(1);}return;}
    if command.as_deref().is_some_and(|v|v=="--clap-editor"||v=="--clap-editor-fixture"){
        if let Err(e)=plugin_editor_worker(command.as_deref().is_some_and(|v|v=="--clap-editor-fixture"),None){eprintln!("Editor: {e}");std::process::exit(1);}return;
    }
    if std::env::args_os().any(|a|a=="--render-stress-test"){if let Err(e)=render_stress(){eprintln!("{e}");std::process::exit(1);}return;}
    // Large project deserialization and render construction need more than
    // the default Windows executable stack in debug builds.
    if std::env::args_os().nth(1).is_some_and(|a|a.to_string_lossy().starts_with("--clap-")||a.to_string_lossy().starts_with("--vst3-")){
        let result=std::thread::Builder::new().name("clap-worker".into()).stack_size(16*1024*1024)
            .spawn(||plugin_worker().unwrap_or_else(||Err("Unknown CLAP command".into())))
            .map_err(|e|e.to_string()).and_then(|h|h.join().map_err(|_|"CLAP worker panicked".to_string())).and_then(|r|r);
        if let Err(e)=result{eprintln!("CLAP: {e}");std::process::exit(1);}return;
    }
    if std::env::args().any(|a|a=="--audio-smoke-test"){
        if let Err(e)=audio_smoke(){eprintln!("{e}");std::process::exit(1);}return;
    }
    desktop_main();
}
// Keep the large GUI stack frame out of the headless worker entry point.
#[inline(never)]
fn desktop_main(){
    let application = app::App::default().with_scheme(app::Scheme::Gtk);
    app::background(23,28,37); app::foreground(228,235,244); app::background2(35,43,56);
    let (s,r) = app::channel::<Msg>();
    let smoke=std::env::args().any(|a|a=="--smoke-test");
    let recovery=if smoke{None}else{recovery_path()};
    let mut unsaved=false;
    let mut initial=Project::demo();
    if let Some(p)=recovery.as_deref().filter(|p|p.is_file()){
        match dialog::choice2_default("An automatic recovery snapshot was found.","Exit","Discard","Recover"){
            Some(1)=>remove_recovery(Some(p)),Some(2)=>match Project::load(p){Ok(v)=>{initial=v;unsaved=true;},Err(e)=>{dialog::alert_default(&format!("Recovery could not load: {e}. Snapshot retained."));return;}},_=>return
        }
    }
    let initial_snapshot=ProjectSnapshot::new(initial.clone()).expect("valid initial project");
    let state = Rc::new(RefCell::new(State { p: initial, selected: 0, playhead: Arc::new(AtomicUsize::new(0)), undo: Vec::new(), redo: Vec::new(), live_clap:Vec::new(),view: 0, note_length: 1, velocity: 100, midi_record:false,key:0,recording:false,monitor_enabled:false,record_gate:Arc::new(AtomicUsize::new(0)),record_seconds:0.,recording_offset:0,page:0,audio_slot:0,sf_page:0,track_page:0,pitch_page:1,drag_ghost:None, meters: Arc::new(std::array::from_fn(|_|AtomicUsize::new(0))), active: Arc::new(std::array::from_fn(|_|AtomicUsize::new(0))) }));
    let shared = Arc::new(Mutex::new((0_u64, initial_snapshot)));
    let mut audio = if smoke{None}else{Audio::new().ok()};
    let mut input_device:Option<cpal::Device>=None;let mut output_device:Option<cpal::Device>=None;
    let mut capture:Option<(usize,usize,bool,devices::Capture,Option<Sink>)>=None;
    let mut export:Option<export_job::Job>=None;
    let mut midi_input:Option<midir::MidiInputConnection<()>>=None;
    let mut win = Window::new(80,50,1120,768,"Rust GPT LMMS — 1.0 RC29");
    win.set_color(c(BG));
    let mut viewport=fltk::group::Scroll::new(0,0,1120,768,"");
    viewport.set_type(fltk::group::ScrollType::Both);
    let _new = button(12,12,62,"New",s,Msg::New);
    let _demo = button(80,12,68,"Demo",s,Msg::Demo);
    let _open = button(154,12,64,"Open",s,Msg::Open);
    let _save = button(224,12,62,"Save",s,Msg::Save);
    let _export = button(292,12,100,"Export WAV",s,Msg::Export);
    let _play = button(414,12,70,"Play",s,Msg::Play);
    let _pause = button(490,12,90,"Pause/Resume",s,Msg::Pause);
    let _stop = button(586,12,64,"Stop",s,Msg::Stop);
    let mut looping = CheckButton::new(660,12,64,30,"Loop"); looping.set_value(true); looping.set_label_color(c(TEXT));
    let mut mode = Choice::new(734,12,98,30,""); mode.add_choice("Pattern|Song|Session"); mode.set_value(0);
    let _bpm_label = frame(840,12,42,30,"BPM");
    let mut bpm = ValueInput::new(885,12,62,30,"");
    bpm.set_range(40.0,240.0); bpm.set_step(1.0,1); bpm.set_value(120.0);
    bpm.set_callback(move |w| s.send(Msg::Bpm(w.value().round().clamp(40.0,240.0) as u16)));
    let _master_label = frame(950,12,55,30,"Master");
    let mut master = HorValueSlider::new(1007,12,100,30,""); master.set_range(0.,1.); master.set_step(0.01,1); master.set_value(0.75);
    master.set_callback(move |w| s.send(Msg::Master(w.value() as f32)));

    let mut view = Choice::new(12,48,150,27,""); view.add_choice("Arrange - Piano|Session clips|Mixer|Audio editor|Instrument FX|MIDI - Record - Compose|Automation|SoundFont|Mixer FX"); view.set_value(0);
    let vs=state.clone(); view.set_callback(move |w| { vs.borrow_mut().view=w.value().max(0) as usize; });
    let _pattern_label=frame(173,48,67,27,"Pattern");
    let mut pattern=Choice::new(242,48,82,27,""); pattern.add_choice("A|B|C|D|E|F|G|H|I|J|K|L|M|N|O|P"); pattern.set_value(0);
    pattern.set_callback(move |w| s.send(Msg::Pattern(w.value().max(0) as usize)));
    let _copy=button(334,46,116,"Copy to next",s,Msg::CopyPattern);
    let _lenlabel=frame(466,48,76,27,"Note steps");
    let mut length=ValueInput::new(545,48,55,27,""); length.set_range(1.,16.); length.set_step(1.,1); length.set_value(1.);
    length.set_callback(move |w| s.send(Msg::Length(w.value().round().clamp(1.,16.) as u8)));
    let _vellabel=frame(613,48,65,27,"Velocity");
    let mut vel=ValueInput::new(680,48,58,27,""); vel.set_range(1.,127.); vel.set_step(1.,1); vel.set_value(100.);
    vel.set_callback(move |w| s.send(Msg::Velocity(w.value().round().clamp(1.,127.) as u8)));
    let _audio=button(748,46,105,"Import WAV",s,Msg::ImportAudio);
    let _remove=button(858,46,105,"Remove WAV",s,Msg::RemoveAudio);
    let _stems=button(968,46,136,"Export stems",s,Msg::Stems);
    let mut page=Choice::new(12,77,128,22,"");page.add_choice("Bars 1–8|Bars 9–16|Bars 17–24|Bars 25–32");page.set_value(0);page.set_callback(move|w|s.send(Msg::Page(w.value().max(0)as usize)));
    let _sw=frame(157,77,65,22,"Swing");
    let mut swing=HorValueSlider::new(225,77,150,22,"");swing.set_range(0.,0.45);swing.set_step(0.01,1);swing.set_callback(move|w|s.send(Msg::Swing(w.value()as f32)));
    let mut metro=CheckButton::new(390,77,130,22,"Metronome");metro.set_label_color(c(TEXT));metro.set_callback(move|w|s.send(Msg::Metronome(w.value())));
    let mut track_page=Choice::new(530,77,120,22,"");track_page.add_choice("Tracks 1–8|Tracks 9–16");track_page.set_value(0);track_page.set_callback(move|w|s.send(Msg::TrackPage(w.value().max(0)as usize)));
    let mut pitch_page=Choice::new(658,77,110,22,"");pitch_page.add_choice("C1–B2|C3–B4|C5–B6");pitch_page.set_value(1);pitch_page.set_callback(move|w|s.send(Msg::PitchPage(w.value().max(0)as usize)));
    let _rename=button(780,74,115,"Rename track",s,Msg::RenameTrack);
    let _lmms=button(900,74,204,"Import LMMS project",s,Msg::ImportLmms);
    // Editors share the same bounded project model.
    let mut editor = Frame::new(12,100,1096,570,"");
    editor.set_frame(FrameType::NoBox);
    let ds = state.clone();
    editor.draw(move |f| {
        let x=f.x(); let y=f.y();
        // Native file dialogs can pump redraw events while the model is borrowed.
        let Ok(model)=ds.try_borrow() else { return; };
        let p=&model.p;
        let position=model.playhead.load(Ordering::Relaxed).checked_sub(1);
        let offset=model.page*PAGE_BARS;let toff=model.track_page*PAGE_TRACKS;let poff=model.pitch_page*PAGE_PITCHES;let boff=(p.preview as usize/PAGE_PATTERNS)*PAGE_PATTERNS;
        rect(x,y,f.w(),f.h(),BG);
        if model.view==7 {
            rect(x,y,1096,34,PANEL);text("SOUNDFONT INSTRUMENT  •  Select a track, load SF2, choose bank and program",x+10,y,1076,34,TEXT);
            for (i,label) in ["Load SF2","Remove SF2","Previous","Next"].into_iter().enumerate(){let xx=x+10+i as i32*148;rect(xx,y+45,140,35,LINE);text(label,xx+10,y+45,130,35,TEXT);}
            let t=&p.tracks[model.selected];
            if let Some(sf)=&t.sf{let presets=sf.presets();let page=model.sf_page.min(presets.len().saturating_sub(1)/32);
                text(&format!("{} | Track {} | Bank {} / Program {} : {} | Page {}/{}",sf.file_name,model.selected+1,sf.bank,sf.program,sf.preset_name,page+1,(presets.len()+31)/32),x+10,y+88,1070,30,TEXT);
                for (i,(bank,program,name)) in presets.iter().skip(page*32).take(32).enumerate(){let col=i/16;let row=i%16;let xx=x+10+col as i32*540;let yy=y+125+row as i32*26;rect(xx,yy,530,24,if *bank==sf.bank&&*program==sf.program{0x35634f}else{PANEL});text(&format!("{:03} : {:03}   {}",bank,program,name),xx+6,yy,520,24,TEXT);}
            }else{text("No SoundFont on this channel. Load an SF2 file; the file is embedded in the project.",x+10,y+100,1070,30,TEXT);}return;
        }
        if model.view==8 {
            rect(x,y,1096,34,PANEL);text("MIXER FX  •  Channel EQ and compression  •  Two group buses  •  Shared reverb return",x+10,y,1076,34,TEXT);
            let t=&p.tracks[model.selected];text(&format!("Channel {} — {}",model.selected+1,t.label()),x+10,y+42,500,28,TEXT);
            for (i,(label,v)) in [("Bass +/-12 dB",(t.fx.bass+1.)/2.),("Treble +/-12 dB",(t.fx.treble+1.)/2.),("Compression",t.fx.compression),("Reverb send",t.fx.reverb_send)].into_iter().enumerate(){let yy=y+85+i as i32*55;text(label,x+10,yy,140,28,TEXT);rect(x+160,yy+9,340,12,LINE);rect(x+160,yy+9,(340.*v)as i32,12,BLUE);}
            for (i,label) in ["Direct","Bus A","Bus B"].into_iter().enumerate(){let xx=x+10+i as i32*165;rect(xx,y+315,155,35,if t.fx.bus as usize==i{0x35634f}else{LINE});text(label,xx+12,y+315,145,35,TEXT);}
            text("BUS AND MASTER PROCESSING",x+555,y+42,500,28,TEXT);
            for (i,(label,v)) in [("Bus A gain",p.mixer.bus_gain[0]),("Bus B gain",p.mixer.bus_gain[1]),("Bus A comp",p.mixer.bus_compression[0]),("Bus B comp",p.mixer.bus_compression[1]),("Master comp",p.mixer.master_compression),("Reverb return",p.mixer.reverb_return)].into_iter().enumerate(){let yy=y+85+i as i32*55;text(label,x+555,yy,135,28,TEXT);rect(x+695,yy+9,370,12,LINE);rect(x+695,yy+9,(370.*v)as i32,12,GREEN);}
            text("NATIVE CLAP / VST3 RACK  •  Saved plugin IDs and settings  •  Relink trusted libraries after opening",x+10,y+430,1070,26,TEXT);
            for (i,label) in ["Add / replace","Bypass / enable","Remove","Relink saved plugin","Native editor"].into_iter().enumerate(){let xx=x+10+i as i32*190;rect(xx,y+463,180,35,LINE);text(label,xx+10,y+463,170,35,TEXT);}
            text(&format!("{}/4 inserts • {} linked",p.native_rack.len(),model.live_clap.len()),x+970,y+463,115,35,TEXT);
            for (n,s) in p.native_rack.iter().enumerate(){let linked=model.live_clap.iter().find(|c|matches_saved(c,s));
                let state=if s.bypass{"Bypassed"}else if let Some(c)=linked{if c.failed.load(Ordering::Acquire){"Dry fallback"}else{"Linked"}}else{"Needs relink"};
                let label=format!("{} • {}{} • {:.0}% wet • {}",s.track.map_or_else(||"Master".into(),|t|format!("Track {}",t+1)),if s.instrument{if s.vst3{"VST3 instrument: "}else{"CLAP instrument: "}}else if s.vst3{"VST3: "}else{"CLAP: "},s.name,s.settings.wet*100.,state);
                text(&label,x+10+(n%2)as i32*540,y+505+(n/2)as i32*24,530,24,if linked.is_none()&&!s.bypass{BLUE}else{TEXT});}
            return;
        }
        if model.view==6 {
            rect(x,y,1096,34,PANEL);text("AUTOMATION  •  Song mode  •  Left-click sets point, right-click removes  •  Select channel in arrangement or mixer",x+10,y,1076,34,TEXT);
            let t=&p.tracks[model.selected];text(&format!("Track {} — {}",model.selected+1,t.label()),x+10,y+39,1070,30,TEXT);
            for (lane,label,points,base) in [(0,"GAIN",&t.gain_auto,t.gain),(1,"PAN",&t.pan_auto,t.pan)]{
                let yy=y+84+lane*225;text(label,x+10,yy,120,25,TEXT);
                for b in 0..BARS{let xx=x+100+b as i32*30;rect(xx,yy+30,29,170,if b%4==0{0x344354}else{PANEL});
                    let v=rust_gpt_lmms::automation(points,b as f32,base);let norm=if lane==0{v}else{(v+1.)/2.};let py=yy+30+((1.-norm)*165.)as i32;
                    rect(xx,py,29,3,BLUE);if points[b].is_some(){rect(xx+10,py-3,9,9,GREEN);}
                    text(&(b+1).to_string(),xx,yy+201,29,19,TEXT);
                }
            }
            rect(x+10,y+548,330,32,0x365273);text("Native plugin automation editor",x+18,y+548,322,32,TEXT);return;
        }
        if model.view==5 {
            rect(x,y,1096,34,PANEL);text("MIDI  •  RECORDING  •  COMPOSITION",x+10,y,1076,34,TEXT);
            let labels=["Import MIDI pattern","Export MIDI","Connect MIDI input",if model.midi_record{"MIDI capture ON"}else{"MIDI capture OFF"},if model.recording{"Stop recording"}else{"Record microphone"}];
            for (i,n) in labels.into_iter().enumerate(){let xx=x+10+i as i32*215;rect(xx,y+50,205,48,if (i==3&&model.midi_record)||(i==4&&model.recording){0x8b5345}else{PANEL});text(n,xx+10,y+50,190,48,TEXT);}
            rect(x+10,y+110,200,32,0x365273);text("Import entire MIDI song",x+18,y+110,190,32,TEXT);rect(x+225,y+110,205,32,if model.monitor_enabled{0x8b5345}else{PANEL});text(if model.monitor_enabled{"Headphone monitor ON"}else{"Headphone monitor OFF"},x+233,y+110,195,32,TEXT);
            let g=model.record_gate.load(Ordering::Acquire);
            let record_text=if model.recording{if g==devices::WAIT{"Armed — next song bar".into()}else{format!("Recording {:.1}/30 s",model.record_seconds)}}else{"Record at next song bar, or selected page when stopped".into()};
            text(&record_text,x+440,y+110,640,32,TEXT);
            rect(x+10,y+525,420,32,0x365273);text(&format!("Overdub correction: {:+} ms (click to change)",model.recording_offset),x+18,y+525,410,32,TEXT);
            rect(x+440,y+525,250,32,0x365273);text("Create loopback click WAV",x+448,y+525,242,32,TEXT);
            rect(x+700,y+525,300,32,0x365273);text("Measure recorded loopback",x+708,y+525,292,32,TEXT);
            rect(x+10,y+563,250,30,0x365273);text("Select audio input",x+18,y+563,242,30,TEXT);
            rect(x+270,y+563,250,30,0x365273);text("Select audio output",x+278,y+563,242,30,TEXT);
            text("Generate new eight-bar song (replaces current project; Undo restores it). Choose key, then style.",x+10,y+160,1070,30,TEXT);
            let names=["C","C#","D","Eb","E","F","F#","G","Ab","A","Bb","B"];
            for (i,n) in names.iter().enumerate(){let xx=x+10+i as i32*80;rect(xx,y+200,74,34,if model.key==i{0x35634f}else{LINE});text(n,xx+20,y+200,50,34,TEXT);}
            for(i,n)in ["Pop I-V-vi-IV","Chill minor","Dance minor"].into_iter().enumerate(){let xx=x+10+i as i32*240;rect(xx,y+250,230,48,0x365273);text(n,xx+10,y+250,220,48,TEXT);}
            let pat=p.tracks[model.selected].pattern(p.preview as usize);
            text(&format!("Selected track {}  |  Chord at first beat: {}",model.selected+1,rust_gpt_lmms::compose::chord(&pat,0)),x+10,y+320,1070,30,TEXT);
            text("VIRTUAL KEYBOARD  •  Click to audition selected instrument",x+10,y+365,1070,30,TEXT);
            for row in 0..PAGE_PITCHES{let pitch=LOW_NOTE+(poff+row)as u8;let xx=x+10+row as i32*44;let black=matches!(pitch%12,1|3|6|8|10);rect(xx,y+400,42,120,if black{0x303a47}else{0xd9e1e9});text(&format!("{}{}",names[(pitch%12)as usize],pitch/12-1),xx+4,y+480,39,30,if black{TEXT}else{BG});}
            return;
        }
        if model.view==3 {
            rect(x,y,1096,34,PANEL);text("AUDIO EDITOR  •  Select track below; import WAV; click timeline to place  •  Song mode plays audio clips",x+10,y,1076,34,TEXT);
            for v in 0..PAGE_TRACKS {let i=toff+v;let yy=y+45+v as i32*44;let t=&p.tracks[i];
                rect(x+4,yy,172,40,if i==model.selected{0x35634f}else{PANEL});text(&format!("{:02} {}",i+1,t.label()),x+10,yy,165,40,TEXT);
                for b in 0..PAGE_BARS {rect(x+180+b as i32*113,yy,110,40,LINE);text(&(offset+b+1).to_string(),x+184+b as i32*113,yy,30,15,TEXT);}
                for (slot,a) in t.clips(){let left=(a.start_bar as i32-offset as i32)*113;let total=(((a.frames()as f64/RATE as f64)/(240.0/p.bpm as f64)*113.)as i32).max(2);let start=left.max(0);let end=(left+total).min(904);
                    if end>start{let cy=yy+2+slot as i32*9;let colors=[0x356b73,0x596e97,0x816394,0x827443];rect(x+180+start,cy,end-start,8,colors[slot]);for px in start..end{let idx=((px-left)as usize*a.frames()/total as usize).min(a.frames()-1);let h=a.sample(idx).unwrap_or([0.,0.])[0].abs()*3.5;rect(x+180+px,cy+4-h as i32,1,(h*2.)as i32+1,GREEN);}}
                }
            }
            for i in 0..AUDIO_SLOTS{let xx=x+665+i as i32*100;rect(xx,y+402,94,30,if i==model.audio_slot{0x35634f}else{PANEL});text(&format!("Clip {}",i+1),xx+10,y+402,84,30,TEXT);}
            if let Some(a)=p.tracks[model.selected].clip(model.audio_slot){
                text(&format!("{}  •  {:.2}s  •  bar {}  •  {}{}",a.name,a.frames() as f64/RATE as f64,a.start_bar+1,if a.sampler{"Sampler"}else{"Arrangement"},if a.warped.is_some(){" / warped"}else{""}),x+8,y+407,650,25,TEXT);
                let n=a.pcm.len() as f32;
                for (j,label,v) in [(0,"Trim start",a.trim_start as f32/n),(1,"Trim end",a.trim_end as f32/n),(2,"Fade (0–2s)",a.fade as f32/2000.)] {let yy=y+440+j*32;text(label,x+10,yy,120,25,TEXT);rect(x+140,yy+8,700,10,LINE);rect(x+140,yy+8,(700.*v)as i32,10,BLUE);}
                rect(x+865,y+445,212,45,if a.sampler{0x35634f}else{PANEL});text("Toggle sample instrument",x+875,y+445,200,45,TEXT);
                rect(x+10,y+535,240,28,0x365273);text("Process clip with CLAP effect",x+18,y+535,230,28,TEXT);
                rect(x+550,y+535,280,28,0x365273);text("Process clip with VST3 effect",x+558,y+535,272,28,TEXT);
                rect(x+10,y+570,300,28,0x365273);text("Export raw clip source WAV",x+18,y+570,292,28,TEXT);
                for (i,n) in ["1 bar","2 bars","4 bars","Reset"].into_iter().enumerate(){let xx=x+865+(i%2)as i32*106;let yy=y+494+(i/2)as i32*31;rect(xx,yy,101,28,LINE);text(n,xx+10,yy,90,28,TEXT);}
            }else{text("No audio on selected track. Choose Import WAV.",x+8,y+430,1000,30,TEXT);}
            rect(x+270,y+535,260,28,0x365273);text("Render pattern with CLAP instrument",x+276,y+535,252,28,TEXT);
            return;
        }
        if model.view==4 {
            rect(x,y,1096,34,PANEL);text("INSTRUMENT AND FX  •  Select channel in arrangement or mixer  •  Click sliders",x+10,y,1076,34,TEXT);
            let t=&p.tracks[model.selected];let a=t.synth;text(&format!("Track {} — {}",model.selected+1,t.label()),x+15,y+48,1000,32,TEXT);
            for (j,(label,value,max)) in [("Attack",a.attack,2.),("Decay",a.decay,2.),("Sustain",a.sustain,1.),("Release",a.release,2.),("Low-pass cutoff",a.cutoff,1.),("Delay mix",a.delay,1.)].into_iter().enumerate(){let yy=y+110+j as i32*65;text(label,x+15,yy,145,30,TEXT);rect(x+175,yy+10,780,12,LINE);rect(x+175,yy+10,(780.*value/max)as i32,12,GREEN);text(&format!("{:.3}",value),x+970,yy,90,30,TEXT);}
            return;
        }
        if model.view == 1 {
            rect(x,y,1096,34,PANEL); text("SESSION VIEW  •  Set transport to Session and Play  •  Launches quantize to next bar",x+10,y,1070,34,TEXT);
            for v in 0..PAGE_TRACKS {
                let i=toff+v;let xx=x+8+v as i32*135;
                text(p.tracks[i].label(),xx,y+48,132,30,TEXT);
                for v in 0..PAGE_PATTERNS {
                    let slot=boff+v;let yy=y+85+v as i32*78;
                    let pat=p.tracks[i].pattern(slot);
                    let content=pat.steps.iter().any(|&v|v)||pat.notes.iter().flatten().any(|&v|v);
                    let requested=p.session[i] as usize==slot+1;
                    let running=model.playhead.load(Ordering::Relaxed)>0 && model.active[i].load(Ordering::Relaxed)==slot+1;
                    rect(xx,yy,128,68,if running {0x327757} else if requested {0x816938} else if content {0x365273} else {PANEL});
                    text(&format!("{}  {}",(b'A'+slot as u8) as char,if running {"PLAY"} else if requested {"QUEUED"} else if content {"Clip"} else {"Empty"}),xx+8,yy+4,115,28,TEXT);
                    for k in 0..STEPS { if pat.steps[k] || pat.notes.iter().any(|r|r[k]) {rect(xx+5+k as i32*7,yy+40,5,15,GREEN);} }
                }
                rect(xx,y+402,128,34,LINE); text("STOP CLIP",xx+12,y+402,120,34,TEXT);
            }
            for v in 0..PAGE_PATTERNS {let slot=boff+v;let xx=x+8+v as i32*135;rect(xx,y+465,128,42,0x395b74);text(&format!("LAUNCH SCENE {}",(b'A'+slot as u8) as char),xx+5,y+465,125,42,TEXT);}
            rect(x+548,y+465,128,42,LINE);text("STOP ALL",x+560,y+465,115,42,TEXT);
            return;
        }
        if model.view == 2 {
            rect(x,y,1096,34,PANEL); text("MIXER  •  Click / drag gain and pan  •  Live peak meters (pre-master)",x+10,y,1070,34,TEXT);
            for v in 0..PAGE_TRACKS {
                let i=toff+v;let xx=x+8+v as i32*135; let t=&p.tracks[i];
                rect(xx,y+44,128,495,PANEL); text(t.label(),xx+5,y+48,120,30,TEXT);
                rect(xx+20,y+90,20,260,0x11151c);
                let peak=if model.playhead.load(Ordering::Relaxed)>0 {model.meters[i].load(Ordering::Relaxed).min(1000) as i32} else {0};
                for seg in 0..26 {if peak*26/1000>seg {rect(xx+23,y+340-seg*10,14,8,if seg>22 {0xe6a45c}else{GREEN});}}
                rect(xx+70,y+90,8,260,LINE); let pos=((1.0-t.gain)*250.0) as i32;
                rect(xx+55,y+90+pos,38,10,BLUE);
                text(&format!("{:.0}%",t.gain*100.),xx+54,y+354,70,25,TEXT);
                rect(xx+12,y+391,104,6,LINE); rect(xx+12+((t.pan+1.)*48.) as i32,y+385,8,18,BLUE);
                text(&format!("Pan {:+.0}",t.pan*100.),xx+12,y+408,105,25,TEXT);
                rect(xx+8,y+451,54,32,if t.mute {0xa64d4d}else{LINE}); text("MUTE",xx+13,y+451,50,32,TEXT);
                rect(xx+66,y+451,54,32,if t.solo {0x806938}else{LINE}); text("SOLO",xx+71,y+451,50,32,TEXT);
            }
            return;
        }
        rect(x,y,1096,34,PANEL);
        text(&format!("CHANNEL RACK  •  Pattern {}  •  Click steps; click track name to select",(b'A'+p.preview) as char),x+10,y,720,34,TEXT);
        text("SONG EDITOR  •  Pattern placement",x+775,y,315,34,TEXT);
        for k in 0..STEPS { text(&(k+1).to_string(),x+180+k as i32*36,y+34,35,20,TEXT); }
        for k in 0..PAGE_BARS { text(&(offset+k+1).to_string(),x+780+k as i32*38,y+34,35,20,TEXT); }
        for (v,t) in p.tracks.iter().skip(toff).take(PAGE_TRACKS).enumerate() {
            let i=toff+v;let yy=y+56+v as i32*25;
            rect(x+4,yy,164,23,if i==model.selected { 0x35634f } else { PANEL });
            let label=format!("{:02}  {}{}{}",i+1,t.label(),if t.mute {" [M]"} else {""},if t.solo {" [S]"} else {""});
            text(&label,x+12,yy,152,23,TEXT);
            let pat=t.pattern(p.preview as usize);
            for k in 0..STEPS {
                rect(x+180+k as i32*36,yy,32,22,if pat.steps[k] { GREEN } else if k/4%2==0 { LINE } else { PANEL });
            }
            for k in 0..PAGE_BARS {
                let b=offset+k;
                let palette=[BLUE,0x83bc82,0xc19adf,0xe5b36a];
                rect(x+780+k as i32*38,yy,34,22,if t.bars[b] {palette[t.clip_patterns[b] as usize%palette.len()]} else { LINE });
                if t.bars[b] {text(&((b'A'+t.clip_patterns[b]) as char).to_string(),x+789+k as i32*38,yy,20,22,0x17212b);}
            }
        }
        if let Some(n) = position {
            rect(x+180+(n%STEPS) as i32*36,y+52,32,3,0xf0c86b);
            if (offset..offset+PAGE_BARS).contains(&(n/STEPS)) { rect(x+780+(n/STEPS-offset) as i32*38,y+52,34,3,0xf0c86b); }
        }
        let selected=&p.tracks[model.selected];
        let pat=selected.pattern(p.preview as usize);
        rect(x,y+266,1096,30,PANEL);
        text(&format!("PIANO ROLL  •  Track {} / {}  •  1/16 grid",model.selected+1,selected.label()),x+10,y+266,850,30,TEXT);
        text(&format!("Chord: {}",rust_gpt_lmms::compose::chord(&pat,position.unwrap_or(0)%STEPS)),x+800,y+266,280,30,TEXT);
        let names=["C","C#","D","D#","E","F","F#","G","G#","A","A#","B"];
        for row in 0..PAGE_PITCHES {
            let pitch=LOW_NOTE+(poff+PAGE_PITCHES-1-row)as u8;
            let yy=y+300+row as i32*11;
            let black=matches!(pitch%12,1|3|6|8|10);
            rect(x+4,yy,75,10,if black { 0x11151c } else { 0x586574 });
            draw::set_draw_color(c(TEXT)); draw::set_font(Font::Helvetica,9);
            draw::draw_text2(&format!("{}{}",names[(pitch%12) as usize],pitch/12-1),x+9,yy,65,10,Align::Left|Align::Inside);
            for k in 0..STEPS {
                rect(x+84+k as i32*63,yy,61,10,if black { 0x252e3b } else if k/4%2==0 { LINE } else { PANEL });
            }
            let pitchrow=(pitch-LOW_NOTE) as usize;
            for k in 0..STEPS {
                if pat.notes[pitchrow][k] {
                    let len=pat.lengths[pitchrow][k].max(1).min((STEPS-k) as u8);
                    rect(x+84+k as i32*63,yy,len as i32*63-2,10,GREEN);
                }
            }
        }
        if let Some((row,step,len))=model.drag_ghost.filter(|(row,_,_)|(poff..poff+PAGE_PITCHES).contains(row)){let yy=y+300+(poff+PAGE_PITCHES-1-row)as i32*11;rect(x+84+step as i32*63,yy,len.min(STEPS-step)as i32*63-2,10,0xf0c86b);}
    });
    let hs=state.clone();
    let mut drag: Option<(usize,usize,usize)> = None;
    let mut key_down:Option<u8>=None;
    editor.handle(move |f,e| {
        let x=app::event_x()-f.x(); let y=app::event_y()-f.y();
        let (view,offset,toff,poff,boff)={let z=hs.borrow();(z.view,z.page*PAGE_BARS,z.track_page*PAGE_TRACKS,z.pitch_page*PAGE_PITCHES,(z.p.preview as usize/PAGE_PATTERNS)*PAGE_PATTERNS)};
        if view==7{
            if e!=Event::Push{return false;}if (10..602).contains(&x)&&(45..80).contains(&y){match (x-10)/148{0=>s.send(Msg::SfLoad),1=>s.send(Msg::SfRemove),2=>s.send(Msg::SfPage(-1)),3=>s.send(Msg::SfPage(1)),_=>{}}}
            else if (10..1090).contains(&x)&&(125..541).contains(&y){let st=hs.borrow();let t=&st.p.tracks[st.selected];if let Some(sf)=&t.sf{let page=st.sf_page.min(sf.presets().len().saturating_sub(1)/32);let i=((x-10)/540)as usize*16+((y-125)/26)as usize;s.send(Msg::SfPreset(page*32+i));}}
            return true;
        }
        if view==8{
            if !matches!(e,Event::Push|Event::Drag){return false;}
            if e==Event::Push&&(10..960).contains(&x)&&(463..498).contains(&y){match (x-10)/190{0=>s.send(Msg::LiveClapSelect),1=>s.send(Msg::LiveClapBypass),2=>s.send(Msg::LiveClapRemove),3=>s.send(Msg::LiveClapRelink),4=>s.send(Msg::LiveClapEditor),_=>{}}}
            else if (160..500).contains(&x)&&(85..305).contains(&y){s.send(Msg::Fx(((y-85)/55)as usize,(x-160)as f32/340.));}
            else if (695..1065).contains(&x)&&(85..415).contains(&y){s.send(Msg::MixerFx(((y-85)/55)as usize,(x-695)as f32/370.));}
            else if e==Event::Push&&(10..505).contains(&x)&&(315..350).contains(&y){s.send(Msg::Bus(((x-10)/165)as u8));}return true;
        }
        if view==6{
            if e!=Event::Push{return false;}if (10..340).contains(&x)&&(548..580).contains(&y){s.send(Msg::NativeAutomation);return true;}if (100..1060).contains(&x){let b=((x-100)/30)as usize;for lane in 0..2{let yy=114+lane*225;if (yy..yy+170).contains(&y){let v=(1.-(y-yy)as f32/165.).clamp(0.,1.);let value=if app::event_mouse_button()==app::MouseButton::Right{None}else{Some(if lane==0{v}else{v*2.-1.})};s.send(Msg::Auto(lane==0,b,value));}}}return true;
        }
        if view==5 {
            if e==Event::Released{if let Some(k)=key_down.take(){s.send(Msg::Audition(k,0));}return true;}
            if e!=Event::Push{return false;}
            if (10..1085).contains(&x)&&(50..98).contains(&y){match (x-10)/215{0=>s.send(Msg::ImportMidi),1=>s.send(Msg::ExportMidi),2=>s.send(Msg::MidiConnect),3=>s.send(Msg::MidiRecord),4=>s.send(Msg::Capture),_=>{}}}
            else if (10..210).contains(&x)&&(110..142).contains(&y){s.send(Msg::ImportSongMidi);}
            else if (225..430).contains(&x)&&(110..142).contains(&y){s.send(Msg::MonitorToggle);}
            else if (10..430).contains(&x)&&(525..557).contains(&y){s.send(Msg::RecordingOffset);}
            else if (440..690).contains(&x)&&(525..557).contains(&y){s.send(Msg::LoopbackReference);}
            else if (700..1000).contains(&x)&&(525..557).contains(&y){s.send(Msg::MeasureLoopback);}
            else if (10..260).contains(&x)&&(563..593).contains(&y){s.send(Msg::ChooseInput);}
            else if (270..520).contains(&x)&&(563..593).contains(&y){s.send(Msg::ChooseOutput);}
            else if (10..970).contains(&x)&&(200..234).contains(&y){s.send(Msg::Key(((x-10)/80)as usize));}
            else if (10..730).contains(&x)&&(250..298).contains(&y){s.send(Msg::Generate(((x-10)/240)as usize));}
            else if (10..1066).contains(&x)&&(400..520).contains(&y){let k=LOW_NOTE+(poff+((x-10)/44)as usize)as u8;key_down=Some(k);s.send(Msg::Audition(k,100));}
            return true;
        }
        if view==3 {
            if e!=Event::Push{return false;}
            if (45..397).contains(&y) {let t=toff+((y-45)/44)as usize;s.send(Msg::Select(t));if (180..1084).contains(&x){s.send(Msg::AudioBar(offset+((x-180)/113)as usize));}}
            else if (10..250).contains(&x)&&(535..563).contains(&y){s.send(Msg::ClapEffect);}
            else if (270..530).contains(&x)&&(535..563).contains(&y){s.send(Msg::ClapInstrument);}
            else if (550..830).contains(&x)&&(535..563).contains(&y){s.send(Msg::Vst3Effect);}
            else if (10..310).contains(&x)&&(570..598).contains(&y){s.send(Msg::ExportClipSource);}
            else if (665..1065).contains(&x)&&(402..432).contains(&y){s.send(Msg::AudioSlot(((x-665)/100)as usize));}
            else if (865..1077).contains(&x)&&(494..556).contains(&y){let i=((y-494)/31)*2+(x-865)/106;s.send(Msg::Warp([1,2,4,0][i as usize]));}
            else if (140..840).contains(&x)&&(440..536).contains(&y){let j=(y-440)/32;let v=(x-140)as f32/700.;s.send(if j==2{Msg::AudioFade((v*2000.)as u16)}else{Msg::AudioTrim(j==0,v)});}
            else if (865..1077).contains(&x)&&(445..490).contains(&y){s.send(Msg::Sampler);}
            return true;
        }
        if view==4 {
            if !matches!(e,Event::Push|Event::Drag){return false;}
            if (175..955).contains(&x)&&(110..500).contains(&y){let j=((y-110)/65)as usize;let v=(x-175)as f32/780.;s.send(Msg::Synth(j,v));}
            return true;
        }
        if view==1 {
            if e!=Event::Push {return false;}
            if (8..1088).contains(&x) && (85..397).contains(&y) {
                let i=toff+((x-8)/135)as usize;let slot=boff+((y-85)/78)as usize;
                s.send(Msg::Session(i,slot+1));
            } else if (8..1088).contains(&x) && (402..436).contains(&y) {s.send(Msg::Session(toff+((x-8)/135) as usize,0));}
            else if (8..683).contains(&x) && (465..507).contains(&y) {let slot=((x-8)/135) as usize;s.send(Msg::Scene(if slot==4 {0}else{boff+slot+1}));}
            return true;
        }
        if view==2 {
            if !matches!(e,Event::Push|Event::Drag) {return false;}
            if (8..1088).contains(&x) {
                let i=toff+((x-8)/135)as usize;let xx=(x-8)%135;
                if (90..350).contains(&y) && xx>=48 {s.send(Msg::MixerGain(i,(1.0-(y-90) as f32/250.).clamp(0.,1.)));}
                else if (380..407).contains(&y) {s.send(Msg::MixerPan(i,((xx-12) as f32/48.-1.).clamp(-1.,1.)));}
                else if e==Event::Push && (451..483).contains(&y) {s.send(if xx<64 {Msg::TrackMute(i)}else{Msg::TrackSolo(i)});}
            }
            return true;
        }
        if e==Event::Drag {
            if let Some((kind,a,b))=drag{
                if (kind==1||kind==2)&&(300..564).contains(&y)&&(84..1092).contains(&x){let row=poff+PAGE_PITCHES-1-((y-300)/11)as usize;let step=((x-84)/63)as usize;let mut st=hs.borrow_mut();let pat=st.p.tracks[st.selected].pattern(st.p.preview as usize);let len=pat.lengths[a][b].max(1)as usize;st.drag_ghost=Some(if kind==2{(a,b,step.saturating_sub(b)+1)}else{(row,step,len)});}
                return true;
            }return false;
        }
        if e==Event::Released {
            hs.borrow_mut().drag_ghost=None;
            if let Some((kind,a,b))=drag.take() {
                if kind==0 && (56..256).contains(&y) && (780..1084).contains(&x) && toff+((y-56)/25) as usize==a {
                    let to=offset+((x-780)/38) as usize;
                    if to==b {s.send(Msg::Bar(a,b));}else{s.send(Msg::MoveClip(a,b,to));}
                } else if (kind==1||kind==2) && (300..564).contains(&y) && (84..1092).contains(&x) {
                    let row=poff+PAGE_PITCHES-1-((y-300)/11) as usize; let step=((x-84)/63) as usize;
                    if kind==2{s.send(Msg::ResizeNote(a,b,step.saturating_sub(b)+1));}else if row==a && step==b {s.send(Msg::Note(a,b));}else{s.send(Msg::NoteDrag(a,b,row,step));}
                }
                return true;
            }
            return false;
        }
        if e!=Event::Push {return false;}
        let right=app::event_mouse_button()==app::MouseButton::Right;
        if (56..256).contains(&y) {
            let t=toff+((y-56)/25) as usize;
            if (4..168).contains(&x) {s.send(Msg::Select(t));}
            else if (180..756).contains(&x) {s.send(Msg::Step(t,((x-180)/36) as usize));}
            else if (780..1084).contains(&x) {
                let b=offset+((x-780)/38) as usize;
                if right { if hs.borrow().p.tracks[t].bars[b] {s.send(Msg::Bar(t,b));} }
                else {drag=Some((0,t,b));}
            }
        } else if (300..564).contains(&y) && (84..1092).contains(&x) {
            let row=poff+PAGE_PITCHES-1-((y-300)/11) as usize; let step=((x-84)/63) as usize;
            let model=hs.borrow(); let pat=model.p.tracks[model.selected].pattern(model.p.preview as usize);
            let hit=(0..=step).rev().find(|&k|pat.notes[row][k]&&k+pat.lengths[row][k].max(1)as usize>step);
            if right{if let Some(k)=hit{s.send(Msg::Note(row,k));}}
            else if let Some(k)=hit{let edge=84+(k+pat.lengths[row][k].max(1)as usize).min(STEPS)as i32*63;if edge-x<=12{drag=Some((2,row,k));}else{drag=Some((1,row,k));}}
            else{drag=Some((1,row,step));}
        }
        true
    });
    let mut selected = frame(12,678,118,30,"Track 01");
    let mut voice = Choice::new(132,678,128,30,"");
    for v in Voice::ALL { voice.add_choice(v.name()); }
    voice.set_value(0); voice.set_callback(move |w| { if w.value()>=0 { s.send(Msg::Voice(w.value() as usize)); } });
    let _gain_label=frame(270,678,45,30,"Gain");
    let mut gain=HorValueSlider::new(315,678,145,30,""); gain.set_range(0.,1.); gain.set_step(0.01,1);
    gain.set_callback(move |w| s.send(Msg::Gain(w.value() as f32)));
    let _pan_label=frame(470,678,40,30,"Pan");
    let mut pan=HorValueSlider::new(510,678,145,30,""); pan.set_range(-1.,1.); pan.set_step(0.01,1);
    pan.set_callback(move |w| s.send(Msg::Pan(w.value() as f32)));
    let mut mute=CheckButton::new(666,678,70,30,"Mute"); mute.set_label_color(c(TEXT)); mute.set_callback(move |w| s.send(Msg::Mute(w.value())));
    let mut solo=CheckButton::new(740,678,70,30,"Solo"); solo.set_label_color(c(TEXT)); solo.set_callback(move |w| s.send(Msg::Solo(w.value())));
    let _clear=button(822,678,130,"Clear pattern",s,Msg::Clear);
    let _undo=button(958,678,70,"Undo",s,Msg::Undo);
    let _redo=button(1034,678,70,"Redo",s,Msg::Redo);
    let mut status=frame(12,723,866,27,""); status.set_align(Align::Left|Align::Inside);
    let mut cancel_export=button(886,721,218,"Cancel export",s,Msg::CancelExport);cancel_export.deactivate();
    status.set_label(if audio.is_some() {"Ready • Demo loaded. Edit while playing; mixer changes apply live."} else {"No audio device detected. Editing and WAV export still work."});
    viewport.end();win.resizable(&viewport);win.end();win.set_callback(move |_|s.send(Msg::Quit));win.show();
    let mut saved_revision=None;
    if !smoke{app::add_timeout3(0.25,move|h|{s.send(Msg::CapturePoll);app::repeat_timeout3(0.25,h);});}
    if !smoke{app::add_timeout3(60.0,move|h|{s.send(Msg::Autosave);app::repeat_timeout3(60.0,h);});}
    if smoke{let mut n=0;app::add_timeout3(0.15,move|h|{s.send(Msg::Smoke(n));n+=1;if n<=9{app::repeat_timeout3(0.15,h);}});}
    let mut timed_editor=editor.clone();
    app::add_timeout3(0.05, move |handle| { timed_editor.redraw(); app::repeat_timeout3(0.05, handle); });

    let refresh = |model: &State, selected: &mut Frame, voice: &mut Choice, gain: &mut HorValueSlider, pan: &mut HorValueSlider, mute: &mut CheckButton, solo: &mut CheckButton, bpm: &mut ValueInput, master: &mut HorValueSlider| {
        let t=&model.p.tracks[model.selected]; selected.set_label(&format!("Track {:02}",model.selected+1));
        voice.set_value(Voice::ALL.iter().position(|v| *v==t.voice).unwrap_or(0) as i32);
        gain.set_value(t.gain as f64); pan.set_value(t.pan as f64); mute.set_value(t.mute); solo.set_value(t.solo);
        bpm.set_value(model.p.bpm as f64); master.set_value(model.p.master as f64);
    };
    refresh(&state.borrow(),&mut selected,&mut voice,&mut gain,&mut pan,&mut mute,&mut solo,&mut bpm,&mut master);
    while application.wait() {
        while let Some(m)=r.recv() {
            let current_mode=match mode.value(){1=>Mode::Song,2=>Mode::Session,_=>Mode::Pattern};
            if matches!(m,Msg::CancelExport){if let Some(job)=&export{job.cancel();status.set_label("Cancelling export…");}continue;}
            if matches!(m,Msg::CapturePoll){
                if let Some(job)=&export{
                    if let Some(result)=job.poll(){status.set_label(&match result{Ok(s)=>s,Err(e)=>format!("Export: {e}")});export=None;cancel_export.set_label("Cancel export");cancel_export.deactivate();}
                    else{cancel_export.set_label(&format!("{} • {}s",if job.cancelling(){"Cancelling"}else{"Cancel export"},job.seconds()));}
                }
            }
            if matches!(m,Msg::Quit)&&export.is_some(){status.set_label("Export running. Cancel export or wait for completion before closing.");continue;}
            let mut st=state.borrow_mut();
            if matches!(m,Msg::CapturePoll){if let Some((_,_,synced,c,_))=&capture{st.record_seconds=c.seconds();let end=*synced&&audio.as_ref().and_then(|a|a.sink.as_ref()).is_none_or(|s|s.empty());if c.full()||c.failed()||end||st.record_gate.load(Ordering::Acquire)==devices::CANCEL{s.send(Msg::CaptureFinish);}editor.redraw();}continue;}
            if st.recording&&matches!(m,Msg::Play|Msg::Pause|Msg::Undo|Msg::Redo|Msg::Generate(_)|Msg::ImportSongMidi|Msg::ImportLmms|Msg::SfLoad|Msg::SfRemove|Msg::SfPreset(_)|Msg::Bpm(_)){status.set_label("Finish recording before restarting or replacing the song/instrument");continue;}
            if matches!(m,Msg::Quit|Msg::New|Msg::Demo|Msg::Open)&&!confirm_replace(&st.p,unsaved,st.recording){continue;}
            if matches!(m,Msg::Quit){remove_recovery(recovery.as_deref());app::quit();return;}
            if matches!(m,Msg::Autosave){if unsaved{if let (Some(path),Some(p))=(recovery.as_deref(),shared.lock().ok().map(|v|v.clone())){if saved_revision!=Some(p.0){let result=std::fs::create_dir_all(path.parent().unwrap()).map_err(|e|e.to_string()).and_then(|_|p.1.project().save(path));match result{Ok(())=>saved_revision=Some(p.0),Err(e)=>status.set_label(&format!("Recovery save failed: {e}"))}}}}continue;}
            if let Msg::Smoke(n)=m{if n>=9{drop(st);app::quit();return;}st.view=n;st.track_page=n%2;st.pitch_page=n%3;drop(st);editor.redraw();continue;}
            let t=st.selected;
            let slot=st.p.preview as usize; let nl=st.note_length; let nv=st.velocity;let aslot=st.audio_slot;
            let mut dirty=false;
            let before=st.p.clone();
            match m {
                Msg::New | Msg::Demo => {
                    if let Some(a)=audio.as_mut() {a.stop();}
                    capture.take();st.recording=false;
                    st.live_clap.clear();
                    st.p=if matches!(m,Msg::Demo) {Project::demo()} else {Project::default()};
                    st.selected=0;st.track_page=0;st.page=0; st.playhead.store(0,Ordering::Relaxed); st.undo.clear(); st.redo.clear(); unsaved=false;remove_recovery(recovery.as_deref());saved_revision=None;status.set_label("Project ready");
                }
                Msg::Open => if let Some(path)=file(false,"*.rgm") {
                    match Project::load(&path) {
                        Ok(p)=>{ if let Some(a)=audio.as_mut(){a.stop();} capture.take();st.recording=false;st.live_clap.clear(); st.p=p; st.selected=0;st.track_page=0;st.page=0; st.playhead.store(0,Ordering::Relaxed); st.undo.clear(); st.redo.clear(); unsaved=false;remove_recovery(recovery.as_deref());saved_revision=None;status.set_label(if st.p.native_rack.is_empty(){"Project loaded"}else{"Project loaded — native rack saved; relink or bypass missing plugins in Mixer FX"}); }
                        Err(e)=>status.set_label(&format!("Open failed: {e}")),
                    }
                },
                Msg::Save => match save_dialog(&st.p){Ok(true)=>{unsaved=false;remove_recovery(recovery.as_deref());saved_revision=None;status.set_label("Project saved");},Ok(false)=>{},Err(e)=>status.set_label(&format!("Save failed: {e}"))},
                Msg::Quit|Msg::Autosave|Msg::Smoke(_)|Msg::CapturePoll|Msg::CancelExport=>unreachable!(),
                Msg::Export => {
                    if export.is_some(){status.set_label("An export is already running");}
                    else if missing_native(&st.p,&st.live_clap,false){status.set_label("Relink or bypass all missing native plugins in Mixer FX before export");}
                    else if let Some(path)=file(true,"*.wav"){
                        let kind=export_job::Kind::Wav;
                        match export_job::Job::start(with_ext(path,"wav"),st.p.clone(),current_mode,export_snapshot(&st.live_clap,kind),kind){
                            Ok(job)=>{export=Some(job);cancel_export.activate();status.set_label("Rendering WAV from project snapshot…");},
                            Err(e)=>status.set_label(&e)
                        }
                    }
                },
                Msg::ImportMidi=>if let Some(path)=file(false,"*.mid"){match rust_gpt_lmms::midi::import_pattern(&path){Ok((p,r))=>{if r.notes>0{st.p.tracks[t].set_pattern(slot,p);if st.p.tracks[t].voice.drum(){st.p.tracks[t].voice=Voice::Sine;}dirty=true;status.set_label(&format!("Imported {} notes; {} outside grid",r.notes,r.ignored));}else{status.set_label("No melodic notes in first bar and pitch range");}},Err(e)=>status.set_label(&format!("MIDI import failed: {e}"))}},
                Msg::ExportMidi=>if let Some(path)=file(true,"*.mid"){status.set_label(&match rust_gpt_lmms::midi::export(&with_ext(path,"mid"),&st.p,current_mode){Ok(())=>"MIDI file exported".into(),Err(e)=>format!("MIDI export failed: {e}")});},
                Msg::MidiConnect=>{
                    if midi_input.take().is_some(){
                        for c in &st.live_clap{c.clear_notes();}
                        if let Some(a)=audio.as_mut(){a.release_notes();a.bend=1.;a.modulation=0.;}
                        status.set_label("MIDI disconnected; held notes released");
                    }
                    else{let result=(||->Result<_,String>{
                        let mut input=midir::MidiInput::new("Rust GPT LMMS").map_err(|e|e.to_string())?;input.ignore(midir::Ignore::None);
                        let ports=input.ports();if ports.is_empty(){return Err("No MIDI input ports".into());}
                        let index=if ports.len()==1{0}else{
                            let names=ports.iter().enumerate().take(64).map(|(i,p)|format!("{}: {}",i+1,input.port_name(p).unwrap_or_else(|_|"Unknown port".into()))).collect::<Vec<_>>().join("\n");
                            let Some(answer)=dialog::input_default(&format!("Choose MIDI input port (number):\n{names}"),"1")else{return Ok(None);};
                            answer.trim().parse::<usize>().ok().and_then(|n|n.checked_sub(1)).filter(|&i|i<ports.len().min(64)).ok_or("Invalid MIDI port number")?
                        };
                        let port=&ports[index];let name=input.port_name(port).map_err(|e|e.to_string())?;
                        let connection=input.connect(port,"Rust GPT LMMS input",move|_,bytes,_|{if bytes.len()>=3&&bytes[1]<128&&bytes[2]<128{s.send(Msg::Midi(bytes[0],bytes[1],bytes[2]));}},()).map_err(|e|e.to_string())?;
                        Ok(Some((connection,name)))
                    })();
                    match result{Ok(Some((c,name)))=>{midi_input=Some(c);status.set_label(&format!("MIDI connected: {name}"));},Ok(None)=>{},Err(e)=>status.set_label(&format!("MIDI: {e}"))}}
                }
                Msg::MidiRecord=>{st.midi_record=!st.midi_record;status.set_label(if st.midi_record{"MIDI note capture armed"}else{"MIDI note capture off"});}
                Msg::Midi(status_byte,d1,d2)=>{
                    let kind=status_byte&0xf0;
                    if kind==0x90||kind==0x80 {
                        let v=if kind==0x80{0}else{d2};
                        if v==0{if let Some(a)=audio.as_mut(){if let Some(note)=a.notes.remove(&d1){note.stop();}}}
                        let playing=audio.as_ref().and_then(|a|a.sink.as_ref()).is_some_and(|s|!s.empty()&&!s.is_paused());
                        if !route_native_note(&st.live_clap,t,d1,v,playing){if audio.is_none(){audio=Audio::selected(output_device.as_ref()).ok();}if let Some(a)=audio.as_mut(){let _=a.audition(&st.p.tracks[t],d1,v);}}
                        if st.midi_record&&v>0&&d1>=LOW_NOTE&&d1<LOW_NOTE+PITCHES as u8&&!st.p.tracks[t].voice.drum(){let row=(d1-LOW_NOTE)as usize;let step=st.playhead.load(Ordering::Relaxed).saturating_sub(1)%STEPS;let mut p=st.p.tracks[t].pattern(slot);p.notes[row][step]=true;p.velocities[row][step]=v;p.lengths[row][step]=nl.min((STEPS-step)as u8);st.p.tracks[t].set_pattern(slot,p);dirty=true;}
                    }else if kind==0xb0&&matches!(d1,120|123){for c in &st.live_clap{c.clear_notes();}if let Some(a)=audio.as_mut(){a.release_notes();}}
                    else if kind==0xb0&&d1==121{if let Some(a)=audio.as_mut(){a.bend=1.;a.modulation=0.;for sink in a.notes.values(){sink.set_speed(1.);sink.set_volume(1.);}}}
                    else if kind==0xe0{if let Some(a)=audio.as_mut(){let value=((d2 as u16)<<7)|d1 as u16;a.bend=2.0_f32.powf((value as f32-8192.)/8192.*2./12.);for sink in a.notes.values(){sink.set_speed(a.bend);}}}
                    else if kind==0xb0&&d1==1{if let Some(a)=audio.as_mut(){a.modulation=d2 as f32/127.;for sink in a.notes.values(){sink.set_volume(1.-a.modulation*0.25);}}}
                }
                Msg::Audition(k,v)=>{if v==0{if let Some(a)=audio.as_mut(){if let Some(note)=a.notes.remove(&k){note.stop();}}}let playing=audio.as_ref().and_then(|a|a.sink.as_ref()).is_some_and(|s|!s.empty()&&!s.is_paused());if !route_native_note(&st.live_clap,t,k,v,playing){if audio.is_none(){audio=Audio::selected(output_device.as_ref()).ok();}if let Some(a)=audio.as_mut(){if let Err(e)=a.audition(&st.p.tracks[t],k,v){status.set_label(&e);}}}}
                Msg::ChooseInput=>{
                    if st.recording{status.set_label("Finish recording before changing devices");}
                    else{match choose_audio_device(true){
                        Ok(Some(d))=>{let name=d.as_ref().map(devices::device_name).unwrap_or_else(||"System default".into());
                            input_device=d;st.recording_offset=0;st.monitor_enabled=false;
                            status.set_label(&format!("Input: {name} • correction reset; monitoring off"));
                        },Ok(None)=>{},Err(e)=>status.set_label(&e)
                    }}
                }
                Msg::ChooseOutput=>{
                    if st.recording{status.set_label("Finish recording before changing devices");}
                    else{match choose_audio_device(false){
                        Ok(Some(d))=>{
                            let name=d.as_ref().map(devices::device_name).unwrap_or_else(||"System default".into());
                            // Stop and reopen even if the device requires exclusive access.
                            for c in &st.live_clap{c.clear_notes();}
                            if let Some(mut old)=audio.take(){old.stop();}
                            st.playhead.store(0,Ordering::Relaxed);st.recording_offset=0;st.monitor_enabled=false;
                            output_device=d;
                            match Audio::selected(output_device.as_ref()){
                                Ok(a)=>{audio=Some(a);status.set_label(&format!("Output: {name} • press Play; correction reset"));},
                                Err(e)=>status.set_label(&format!("Cannot open {name}: {e}; select another output"))
                            }
                        },Ok(None)=>{},Err(e)=>status.set_label(&e)
                    }}
                }
                Msg::LoopbackReference=>{
                    if st.recording{status.set_label("Finish recording before creating a reference");}
                    else if let Some(path)=file(true,"*.wav"){match rust_gpt_lmms::calibration::reference_wav(&path){
                        Ok(())=>status.set_label("22-second loopback reference saved; use safe line levels, monitoring off"),
                        Err(e)=>status.set_label(&e)
                    }}
                }
                Msg::MeasureLoopback=>{
                    if st.recording{status.set_label("Finish recording before measuring");}
                    else if let Some(reference)=file(false,"*.wav"){
                        if let Some(recorded)=file(false,"*.wav"){match rust_gpt_lmms::calibration::measure_wav(&reference,&recorded){
                            Ok(v)=>{let report=format!("{} pulses • median {:+.2} ms • range {:+.2} to {:+.2} ms • first-to-last change {:+.2} ms. Apply rounded correction {:+} ms to future synced overdubs?",v.pulses,v.median_ms,v.min_ms,v.max_ms,v.first_to_last_ms,v.suggested_correction_ms);
                                if dialog::choice2_default(&report,"Keep current","Apply offset","") == Some(1){st.recording_offset=v.suggested_correction_ms;status.set_label("Measured offset applied; repeat loopback to verify residual");}
                            },Err(e)=>status.set_label(&format!("Loopback: {e}"))
                        }}
                    }
                }
                Msg::RecordingOffset=>{if st.recording{status.set_label("Finish recording before changing correction");}else if let Some(v)=dialog::input_default("Measured overdub offset in ms (−500 to +500). Positive trims late input; negative pads early input. Free recording unaffected.",&st.recording_offset.to_string()){match v.trim().parse::<i32>(){Ok(v) if (-500..=500).contains(&v)=>{st.recording_offset=v;status.set_label("Manual overdub correction updated; measure loopback to calibrate");},_=>status.set_label("Invalid offset")}}}
                Msg::MonitorToggle=>{
                    if st.recording{status.set_label("Stop recording before changing monitoring");}
                    else if st.monitor_enabled{st.monitor_enabled=false;}
                    else if dialog::choice2_default("Use headphones, not speakers. Live microphone monitoring can cause feedback.","Cancel","Enable headphones","")==Some(1){st.monitor_enabled=true;}
                }
                Msg::Capture|Msg::CaptureFinish=>{
                    if !st.p.native_rack.is_empty()&&capture.is_none(){status.set_label("Remove live preview insert before recording; latency is not calibrated");continue;}
                    if let Some((track,clip_slot,synced,c,monitor))=capture.take(){
                        drop(monitor);st.recording=false;let result=c.finish(if synced{st.recording_offset}else{0});st.record_gate.store(0,Ordering::Release);
                        match result{Ok(clip)=>{let bar=clip.start_bar as usize;st.p.tracks[track].set_clip(clip_slot,Some(clip));st.selected=track;st.track_page=track/PAGE_TRACKS;st.page=bar/PAGE_BARS;st.audio_slot=clip_slot;dirty=true;status.set_label(&format!("Recorded take at bar {}",bar+1));},Err(e)=>status.set_label(&format!("Recording: {e}"))}
                    }else if matches!(m,Msg::Capture){
                        let playing=audio.as_ref().and_then(|a|a.sink.as_ref()).is_some_and(|s|!s.empty());
                        let synced=playing&&audio.as_ref().is_some_and(|a|a.song&&a.sink.as_ref().is_some_and(|s|!s.is_paused()));
                        if playing&&!synced{status.set_label("Use running Song mode for overdub, or Stop for free recording");}
                        else if st.p.tracks[t].clip(aslot).is_some()&&dialog::choice2_default("Replace the selected audio clip with this take?","Cancel","Record","")!=Some(1){}
                        else{
                            st.record_gate.store(0,Ordering::Release);
                            let result=(||->Result<_,String>{
                                let c=devices::Capture::start(st.record_gate.clone(),st.monitor_enabled,input_device.as_ref())?;
                                let monitor=if let Some(source)=c.monitor(){if audio.is_none(){audio=Audio::selected(output_device.as_ref()).ok();}let a=audio.as_ref().ok_or("No output device for monitoring")?;let sink=Sink::try_new(&a.handle).map_err(|e|e.to_string())?;sink.set_volume(0.2);sink.append(source);Some(sink)}else{None};
                                Ok((c,monitor))
                            })();
                            match result{Ok((c,monitor))=>{capture=Some((t,aslot,synced,c,monitor));st.recording=true;st.record_seconds=0.;st.record_gate.store(if synced{devices::WAIT}else{st.page*PAGE_BARS+1},Ordering::Release);status.set_label(if synced{"Armed — begins at next song bar"}else{"Recording selected input (30 seconds max)"});},Err(e)=>status.set_label(&format!("Recording failed: {e}"))}
                        }
                    }
                }
                Msg::Fx(i,v)=>{let f=&mut st.p.tracks[t].fx;match i{0=>f.bass=v*2.-1.,1=>f.treble=v*2.-1.,2=>f.compression=v,3=>f.reverb_send=v,_=>{}}dirty=true;}
                Msg::Bus(v)=>{st.p.tracks[t].fx.bus=v;dirty=true;}
                Msg::MixerFx(i,v)=>{let f=&mut st.p.mixer;match i{0|1=>f.bus_gain[i]=v,2|3=>f.bus_compression[i-2]=v,4=>f.master_compression=v,5=>f.reverb_return=v,_=>{}}dirty=true;}
                Msg::SfLoad=>if let Some(path)=file(false,"*.sf2"){match rust_gpt_lmms::soundfont::Instrument::import(&path){Ok(sf)=>{if let Some(a)=audio.as_mut(){a.stop();}st.playhead.store(0,Ordering::Relaxed);st.p.tracks[t].sf=Some(sf);st.p.tracks[t].voice=Voice::Sine;st.sf_page=0;dirty=true;},Err(e)=>status.set_label(&format!("SF2: {e}"))}},
                Msg::SfRemove=>{if st.p.tracks[t].sf.take().is_some(){if let Some(a)=audio.as_mut(){a.stop();}st.playhead.store(0,Ordering::Relaxed);dirty=true;}}
                Msg::SfPreset(i)=>if let Some(sf)=st.p.tracks[t].sf.as_mut(){match sf.select(i){Ok(())=>{if let Some(a)=audio.as_mut(){a.stop();}st.playhead.store(0,Ordering::Relaxed);dirty=true;},Err(e)=>status.set_label(&e)}},
                Msg::SfPage(v)=>{let count=st.p.tracks[t].sf.as_ref().map_or(0,|sf|sf.presets().len());st.sf_page=(st.sf_page as i32+v).max(0)as usize;st.sf_page=st.sf_page.min(count.saturating_sub(1)/32);}
                Msg::TrackPage(p)=>{st.track_page=p.min(TRACKS/PAGE_TRACKS-1);st.selected=st.track_page*PAGE_TRACKS;st.sf_page=0;}
                Msg::PitchPage(p)=>st.pitch_page=p.min(PITCHES/PAGE_PITCHES-1),
                Msg::RenameTrack=>if let Some(name)=dialog::input_default("Track name",st.p.tracks[t].label()){st.p.tracks[t].name=name.chars().take(80).collect();dirty=true;},
                Msg::ImportSongMidi=>if let Some(path)=file(false,"*.mid"){match rust_gpt_lmms::midi::import_song(&path){Ok((p,r))=>{if let Some(a)=audio.as_mut(){a.stop();}st.playhead.store(0,Ordering::Relaxed);st.p=p;st.selected=0;st.track_page=0;st.page=0;dirty=true;status.set_label(&format!("MIDI: {} notes, {} tracks; {} ignored, {} dropped bars",r.notes,r.tracks,r.ignored,r.dropped_bars));},Err(e)=>status.set_label(&e)}},
                Msg::ImportLmms=>if let Some(path)=file(false,"*.mmp\t*.mmpz"){match rust_gpt_lmms::compatibility::import_lmms(&path){Ok((p,r))=>{if let Some(a)=audio.as_mut(){a.stop();}st.playhead.store(0,Ordering::Relaxed);st.p=p;st.selected=0;st.track_page=0;st.page=0;dirty=true;status.set_label(&format!("LMMS: {} notes, {} tracks; {} skipped, {} dropped bars",r.notes,r.tracks,r.skipped,r.dropped_bars));},Err(e)=>status.set_label(&e)}},
                Msg::Page(p)=>st.page=p.min(BARS/PAGE_BARS-1),
                Msg::Swing(v)=>{st.p.swing=v;dirty=true;}
                Msg::Metronome(v)=>{st.p.metronome=v;dirty=true;}
                Msg::Auto(gain,b,v)=>{if gain{st.p.tracks[t].gain_auto[b]=v;}else{st.p.tracks[t].pan_auto[b]=v;}dirty=true;}
                Msg::ResizeNote(row,step,len)=>{let mut p=st.p.tracks[t].pattern(slot);if p.notes[row][step]{p.lengths[row][step]=len.clamp(1,STEPS-step)as u8;st.p.tracks[t].set_pattern(slot,p);dirty=true;}}
                Msg::Key(k)=>st.key=k,
                Msg::Generate(style)=>{if let Some(a)=audio.as_mut(){a.stop();}st.playhead.store(0,Ordering::Relaxed);st.p=rust_gpt_lmms::compose::generate(style,st.key);dirty=true;}
                Msg::ExportClipSource=>{
                    if let Some(clip)=st.p.tracks[t].clip(aslot){
                        if let Some(path)=file(true,"*.wav"){
                            match rust_gpt_lmms::media::export_clip_source(&with_ext(path,"wav"),clip){
                                Ok(())=>status.set_label("Raw clip source exported (no trim, fades, warp or mixer)"),
                                Err(e)=>status.set_label(&format!("Clip export: {e}"))
                            }
                        }
                    }else{status.set_label("Select an audio clip first");}
                }
                Msg::ImportAudio=>if let Some(path)=file(false,"*.wav"){match AudioClip::import(&path,(st.page*PAGE_BARS)as u8){Ok(a)=>{st.p.tracks[t].set_clip(aslot,Some(a));dirty=true;},Err(e)=>status.set_label(&format!("Import failed: {e}"))}},
                Msg::RemoveAudio=>{dirty=st.p.tracks[t].clip(aslot).is_some();st.p.tracks[t].set_clip(aslot,None);}
                Msg::AudioSlot(i)=>st.audio_slot=i.min(AUDIO_SLOTS-1),
                Msg::LiveClapSelect=>{
                    if st.recording{status.set_label("Finish recording first");}
                    else{match select_live_clap(st.selected){
                        Ok(Some(c))=>match saved_config(&c){
                            Ok(saved)=>{
                                let pos=st.p.native_rack.iter().position(|x|x.track==saved.track);
                                if pos.is_none()&&st.p.native_rack.len()>=rust_gpt_lmms::clap_effect::MAX_INSERTS{status.set_label("Four inserts maximum; remove one first");}
                                else{if let Some(a)=audio.as_mut(){a.stop();}st.playhead.store(0,Ordering::Relaxed);
                                    let rack=Arc::make_mut(&mut st.p.native_rack);
                                    if let Some(i)=pos{rack[i]=saved;}else{rack.push(saved);}
                                    st.live_clap.retain(|x|x.track!=c.track);st.live_clap.push(c);dirty=true;
                                    status.set_label("Native insert saved in project; press Play");
                                }
                            },Err(e)=>status.set_label(&e)
                        },Ok(None)=>{},Err(e)=>status.set_label(&e)
                    }}
                }
                Msg::LiveClapRelink=>{
                    if st.recording{status.set_label("Finish recording first");}
                    else if let Some(i)=choose_saved_insert(&st.p.native_rack,st.selected){
                        let saved=st.p.native_rack[i].clone();
                        match relink_native(&saved){Ok(Some(c))=>{
                            if let Some(a)=audio.as_mut(){a.stop();}st.playhead.store(0,Ordering::Relaxed);
                            st.live_clap.retain(|x|x.track!=c.track);st.live_clap.push(c);status.set_label("Trusted plugin linked for this session; press Play");
                        },Ok(None)=>{},Err(e)=>status.set_label(&e)}
                    }
                }
                Msg::NativeAutomation=>{
                    if st.recording{status.set_label("Finish recording before editing automation");}
                    else if let Some(i)=choose_saved_insert(&st.p.native_rack,st.selected){
                        let saved=st.p.native_rack[i].clone();if let Some(a)=audio.as_mut(){a.stop();}st.playhead.store(0,Ordering::Relaxed);
                        match native_automation_dialog(&saved){Ok(Some(settings))=>{
                            if let Some(c)=st.live_clap.iter_mut().find(|c|matches_saved(c,&saved)){c.settings=Some(settings.clone());}
                            Arc::make_mut(&mut st.p.native_rack)[i].settings=settings;dirty=true;status.set_label("Native automation saved; press Play");
                        },Ok(None)=>{},Err(e)=>status.set_label(&e)}
                    }
                }
                Msg::LiveClapEditor=>{
                    if st.recording{status.set_label("Finish recording before opening the native editor");}
                    else if let Some(i)=choose_saved_insert(&st.p.native_rack,st.selected){
                        let saved=st.p.native_rack[i].clone();
                        if let Some(pos)=st.live_clap.iter().position(|c|matches_saved(c,&saved)){
                            if let Some(a)=audio.as_mut(){a.stop();}st.playhead.store(0,Ordering::Relaxed);
                            status.set_label("Native editor open • apply or cancel in the separate window");app::flush();
                            match edit_native_config(&st.live_clap[pos]){
                                Ok(Some(settings))=>{Arc::make_mut(&mut st.p.native_rack)[i].settings=settings.clone();
                                    st.live_clap[pos].settings=Some(settings);dirty=true;status.set_label("Native editor settings applied; press Play");},
                                Ok(None)=>status.set_label("Native editor cancelled; settings unchanged"),
                                Err(e)=>status.set_label(&format!("Native editor unavailable: {e}"))
                            }
                        }else{status.set_label("Relink the saved plugin before opening its editor");}
                    }
                }
                Msg::LiveClapBypass=>if let Some(i)=choose_saved_insert(&st.p.native_rack,st.selected){
                    let saved=&mut Arc::make_mut(&mut st.p.native_rack)[i];saved.bypass=!saved.bypass;let v=saved.bypass;let target=saved.track;
                    if let Some(c)=st.live_clap.iter().find(|c|c.track==target){c.bypass.store(v,Ordering::Release);if v{c.clear_notes();}}
                    dirty=true;status.set_label(if v{"CLAP insert bypassed"}else{"CLAP insert enabled; relink if needed"});
                },
                Msg::LiveClapRemove=>{
                    if st.recording{status.set_label("Finish recording first");}
                    else if let Some(i)=choose_saved_insert(&st.p.native_rack,st.selected){
                        let removed=Arc::make_mut(&mut st.p.native_rack).remove(i);st.live_clap.retain(|c|c.track!=removed.track);
                        if let Some(a)=audio.as_mut(){a.stop();}st.playhead.store(0,Ordering::Relaxed);dirty=true;status.set_label("CLAP insert removed");
                    }
                }
                Msg::ClapInstrument=>{
                    if st.recording{status.set_label("Finish recording first");}
                    else if st.p.tracks[t].clip(aslot).is_some()&&dialog::choice2_default("Replace selected audio clip with rendered instrument?","Cancel","Render","")!=Some(1){}
                    else{
                        if let Some(a)=audio.as_mut(){a.stop();}st.playhead.store(0,Ordering::Relaxed);
                        let pattern=st.p.tracks[t].pattern(slot);
                        match render_clap_pattern(pattern,st.p.bpm,st.p.swing,(st.page*PAGE_BARS)as u8){
                            Ok(Some(clip))=>{st.p.tracks[t].set_clip(aslot,Some(clip));dirty=true;status.set_label("Instrument rendered to clip; original pattern retained. Remove overlapping MIDI bar if needed.");},
                            Ok(None)=>{},Err(e)=>status.set_label(&e)
                        }
                    }
                }
                Msg::Vst3Effect=>{if st.recording{status.set_label("Finish recording before processing clips");}else if let Some(clip)=st.p.tracks[t].clip(aslot).cloned(){if let Some(a)=audio.as_mut(){a.stop();}st.playhead.store(0,Ordering::Relaxed);match apply_vst3_effect(&clip){Ok(Some(result))=>{st.p.tracks[t].set_clip(aslot,Some(result));dirty=true;status.set_label("VST3 effect rendered; Undo restores previous clip");},Ok(None)=>{},Err(e)=>status.set_label(&e)}}else{status.set_label("Select an audio clip first");}}
                Msg::ClapEffect=>{if st.recording{status.set_label("Finish recording before processing clips");}else if let Some(clip)=st.p.tracks[t].clip(aslot).cloned(){if let Some(a)=audio.as_mut(){a.stop();}st.playhead.store(0,Ordering::Relaxed);match apply_clap_effect(&clip){Ok(Some(result))=>{st.p.tracks[t].set_clip(aslot,Some(result));dirty=true;status.set_label("CLAP effect rendered; Undo restores previous clip");},Ok(None)=>{},Err(e)=>status.set_label(&e)}}else{status.set_label("Select an audio clip first");}}
                Msg::Warp(bars)=>{let target=(bars as f64*240./st.p.bpm as f64*RATE as f64).round()as usize;if let Some(a)=st.p.tracks[t].clip_mut(aslot){if bars==0{a.warped=None;dirty=true;}else{match a.warp_to(target){Ok(())=>dirty=true,Err(e)=>status.set_label(&e)}}}}
                Msg::AudioBar(b)=>if let Some(a)=st.p.tracks[t].clip_mut(aslot){a.start_bar=b as u8;dirty=true;},
                Msg::AudioTrim(begin,v)=>if let Some(a)=st.p.tracks[t].clip_mut(aslot){let n=(a.pcm.len()as f32*v)as usize;if begin{a.trim_start=n.min(a.trim_end-1);}else{a.trim_end=n.clamp(a.trim_start+1,a.pcm.len());}a.warped=None;dirty=true;},
                Msg::AudioFade(v)=>if let Some(a)=st.p.tracks[t].clip_mut(aslot){a.fade=v;dirty=true;},
                Msg::Sampler=>if let Some(a)=st.p.tracks[t].clip_mut(aslot){a.sampler=!a.sampler;dirty=true;},
                Msg::Synth(i,v)=>{let a=&mut st.p.tracks[t].synth;match i{0=>a.attack=(v*2.).max(0.001),1=>a.decay=(v*2.).max(0.001),2=>a.sustain=v,3=>a.release=(v*2.).max(0.001),4=>a.cutoff=v,5=>a.delay=v,_=>{}}dirty=true;}
                Msg::Stems=>{
                    if export.is_some(){status.set_label("An export is already running");}
                    else if missing_native(&st.p,&st.live_clap,true){status.set_label("Relink or bypass missing track plugins before stem export");}
                    else{let mut d=dialog::NativeFileChooser::new(dialog::NativeFileChooserType::BrowseDir);d.show();let path=d.filename();if !path.as_os_str().is_empty(){
                        let kind=export_job::Kind::Stems;
                        match export_job::Job::start(path,st.p.clone(),current_mode,export_snapshot(&st.live_clap,kind),kind){
                            Ok(job)=>{export=Some(job);cancel_export.activate();status.set_label("Rendering track stems from project snapshot…");},
                            Err(e)=>status.set_label(&e)
                        }
                    }}
                }
                Msg::Play => {
                    if missing_native(&st.p,&st.live_clap,false){status.set_label("Relink or bypass missing plugins in Mixer FX before Play");continue;}
                    if audio.is_none(){ audio=Audio::selected(output_device.as_ref()).ok(); }
                    if let Some(a)=audio.as_mut() {
                        // A previous worker may still be reaping after Stop.
                        // Use a new failure flag per playback so old workers cannot
                        // change the current insert's status.
                        for c in &mut st.live_clap{c.clear_notes();c.failed=Arc::new(std::sync::atomic::AtomicBool::new(false));}
                        match a.play(shared.clone(),current_mode,looping.value(),st.meters.clone(),st.active.clone(),st.record_gate.clone(),&st.live_clap) {
                            Ok(position)=>{st.playhead=position;status.set_label(&format!("Playing {current_mode:?} • Live editing enabled"));}
                            Err(e)=>status.set_label(&format!("Playback failed: {e}")),
                        }
                    } else {status.set_label("No output device; WAV export is available.");}
                }
                Msg::Pause => if let Some(sink)=audio.as_ref().and_then(|a|a.sink.as_ref()) {
                    if sink.is_paused(){sink.play();status.set_label("Playing");}else{for c in &st.live_clap{c.clear_notes();}sink.pause();status.set_label("Paused");}
                },
                Msg::Stop => { for c in &st.live_clap{c.clear_notes();} if capture.is_some(){s.send(Msg::CaptureFinish);} if let Some(a)=audio.as_mut(){a.stop();} st.playhead.store(0,Ordering::Relaxed); status.set_label("Stopped"); }
                Msg::Select(i)=>{st.selected=i;st.sf_page=0;},
                Msg::Bpm(v)=>{st.p.bpm=v;dirty=true;}
                Msg::Master(v)=>{st.p.master=v;dirty=true;}
                Msg::Gain(v)=>{st.p.tracks[t].gain=v;dirty=true;}
                Msg::Pan(v)=>{st.p.tracks[t].pan=v;dirty=true;}
                Msg::Voice(v)=>if let Some(v)=Voice::ALL.get(v){st.p.tracks[t].voice=*v;dirty=true;},
                Msg::Mute(v)=>{st.p.tracks[t].mute=v;dirty=true;}
                Msg::Solo(v)=>{st.p.tracks[t].solo=v;dirty=true;}
                Msg::Pattern(i)=>{st.p.preview=i as u8;dirty=true;}
                Msg::Length(v)=>st.note_length=v,
                Msg::Velocity(v)=>st.velocity=v,
                Msg::CopyPattern=>{let p=st.p.tracks[t].pattern(slot);let dest=(slot+1)%PATTERNS;st.p.tracks[t].set_pattern(dest,p);st.p.preview=dest as u8;dirty=true;}
                Msg::Session(i,v)=>{st.p.session[i]=v as u8;dirty=true;}
                Msg::Scene(v)=>{st.p.session=[v as u8;TRACKS];dirty=true;}
                Msg::MixerGain(i,v)=>{st.p.tracks[i].gain=v;st.selected=i;dirty=true;}
                Msg::MixerPan(i,v)=>{st.p.tracks[i].pan=v;st.selected=i;dirty=true;}
                Msg::TrackMute(i)=>{st.p.tracks[i].mute=!st.p.tracks[i].mute;st.selected=i;dirty=true;}
                Msg::TrackSolo(i)=>{st.p.tracks[i].solo=!st.p.tracks[i].solo;st.selected=i;dirty=true;}
                Msg::Step(i,k)=>{let mut p=st.p.tracks[i].pattern(slot);p.steps[k]=!p.steps[k];st.p.tracks[i].set_pattern(slot,p);st.selected=i;dirty=true;}
                Msg::Bar(i,k)=>{let track=&mut st.p.tracks[i];track.bars[k]=!track.bars[k];if track.bars[k]{track.clip_patterns[k]=slot as u8;}st.selected=i;dirty=true;}
                Msg::MoveClip(i,a,b)=>{dirty=st.p.tracks[i].move_clip(a,b);st.selected=i;}
                Msg::Note(n,k)=>{if !st.p.tracks[t].voice.drum(){let mut p=st.p.tracks[t].pattern(slot);p.notes[n][k]=!p.notes[n][k];p.lengths[n][k]=nl.min((STEPS-k) as u8);p.velocities[n][k]=nv;st.p.tracks[t].set_pattern(slot,p);dirty=true;}}
                Msg::NoteDrag(n,k,to,step)=>{if !st.p.tracks[t].voice.drum(){let mut p=st.p.tracks[t].pattern(slot);if p.notes[n][k] && !p.notes[to][step] {p.notes[n][k]=false;p.notes[to][step]=true;p.lengths[to][step]=p.lengths[n][k].min((STEPS-step) as u8);p.velocities[to][step]=p.velocities[n][k];st.p.tracks[t].set_pattern(slot,p);dirty=true;}}}
                Msg::Undo=>{if let Some(p)=st.undo.pop(){if let Some(a)=audio.as_mut(){a.stop();}st.playhead.store(0,Ordering::Relaxed);st.redo.push(before.clone());st.p=p;unsaved=true;status.set_label("Undo");}}
                Msg::Redo=>{if let Some(p)=st.redo.pop(){if let Some(a)=audio.as_mut(){a.stop();}st.playhead.store(0,Ordering::Relaxed);st.undo.push(before.clone());st.p=p;unsaved=true;status.set_label("Redo");}}
                Msg::Clear=>{st.p.tracks[t].set_pattern(slot,Default::default());dirty=true;}
            }
            if dirty {
                if let Err(e)=st.p.validate(){st.p=before.clone();dirty=false;status.set_label(&format!("Edit rejected: {e}"));}
            }
            if dirty {
                if st.undo.len() >= 64 { st.undo.remove(0); }
                st.undo.push(before); st.redo.clear();unsaved=true;
                if !matches!(m,Msg::ImportSongMidi|Msg::ImportLmms|Msg::ImportMidi|Msg::Capture|Msg::CaptureFinish|Msg::ClapEffect|Msg::Vst3Effect|Msg::ClapInstrument|Msg::LiveClapSelect|Msg::LiveClapBypass|Msg::LiveClapRemove|Msg::LiveClapEditor|Msg::NativeAutomation){status.set_label("Edited • Playback updates live; save to keep changes.");}
            }
            if dirty || matches!(m,Msg::Undo|Msg::Redo|Msg::New|Msg::Demo|Msg::Open) {
                let saved_project=st.p.clone();reconcile_native(&saved_project,&mut st.live_clap);
                if let Ok(snapshot)=ProjectSnapshot::new(st.p.clone()){if let Ok(mut p)=shared.lock(){p.0=p.0.wrapping_add(1);p.1=snapshot;}}
            }
            refresh(&st,&mut selected,&mut voice,&mut gain,&mut pan,&mut mute,&mut solo,&mut bpm,&mut master);
            pattern.set_value(st.p.preview as i32);page.set_value(st.page as i32);track_page.set_value(st.track_page as i32);pitch_page.set_value(st.pitch_page as i32);swing.set_value(st.p.swing as f64);metro.set_value(st.p.metronome);
            win.set_label(if unsaved{"Rust GPT LMMS — 1.0 RC29 *"}else{"Rust GPT LMMS — 1.0 RC29"});
            drop(st); editor.redraw();
        }
    }
}
