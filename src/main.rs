#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]
use fltk::{app, button::{Button, CheckButton}, dialog, draw, enums::{Align, Color, Event, Font, FrameType}, frame::Frame, menu::Choice, prelude::*, valuator::{HorValueSlider, ValueInput}, window::Window};
use rodio::{OutputStream, OutputStreamHandle, Sink, Source};
use rust_gpt_lmms::{Project, Voice, Mode, TRACKS, STEPS, BARS, PITCHES, LOW_NOTE, RATE, LiveSequencer, export_wav};
use std::{cell::RefCell, rc::Rc, path::PathBuf, sync::{Arc, Mutex, atomic::{AtomicUsize, Ordering}}, time::Duration};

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
enum Msg { Play, Pause, Stop, New, Demo, Open, Save, Export, Bpm(u16), Master(f32), Gain(f32), Pan(f32), Voice(usize), Mute(bool), Solo(bool), Select(usize), Step(usize,usize), Bar(usize,usize), Note(usize,usize), Clear, Undo, Redo }
struct State {
    p: Project, selected: usize, playhead: Arc<AtomicUsize>,
    undo: Vec<Project>, redo: Vec<Project>,
}
type SharedProject = Arc<Mutex<(u64, Project)>>;
struct LiveSource {
    engine: LiveSequencer, shared: SharedProject, revision: u64,
    phase: usize, right: f32, frames: usize, position: Arc<AtomicUsize>,
}
impl Iterator for LiveSource {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.phase == 1 { self.phase = 0; return Some(self.right); }
        if self.frames % 128 == 0 {
            // Audio callback never waits for the UI mutex.
            if let Ok(p) = self.shared.try_lock() {
                if p.0 != self.revision && self.engine.update(p.1.clone()).is_ok() { self.revision = p.0; }
            }
        }
        let Some([left, right]) = self.engine.next_frame() else {
            self.position.store(0, Ordering::Relaxed); return None;
        };
        if self.frames % 128 == 0 {
            self.position.store(self.engine.step().map_or(0, |s| s + 1), Ordering::Relaxed);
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
struct Audio { _stream: OutputStream, handle: OutputStreamHandle, sink: Option<Sink> }
impl Audio {
    fn new() -> Result<Self,String> {
        let (stream,handle) = OutputStream::try_default().map_err(|e| e.to_string())?;
        Ok(Self { _stream: stream, handle, sink: None })
    }
    fn stop(&mut self) { if let Some(s) = self.sink.take() { s.stop(); } }
    fn play(&mut self, shared: SharedProject, mode: Mode, looping: bool) -> Result<Arc<AtomicUsize>,String> {
        let (revision, project) = shared.lock().map_err(|_| "Project lock poisoned".to_string())?.clone();
        let engine = LiveSequencer::new(project, mode, looping)?;
        self.stop();
        let sink = Sink::try_new(&self.handle).map_err(|e| e.to_string())?;
        let position = Arc::new(AtomicUsize::new(0));
        sink.append(LiveSource { engine, shared, revision, phase: 0, right: 0.0, frames: 0, position: position.clone() });
        self.sink = Some(sink); Ok(position)
    }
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
fn main() {
    let application = app::App::default().with_scheme(app::Scheme::Gtk);
    app::background(23,28,37); app::foreground(228,235,244); app::background2(35,43,56);
    let (s,r) = app::channel::<Msg>();
    let state = Rc::new(RefCell::new(State { p: Project::demo(), selected: 0, playhead: Arc::new(AtomicUsize::new(0)), undo: Vec::new(), redo: Vec::new() }));
    let shared = Arc::new(Mutex::new((0_u64, Project::demo())));
    let mut audio = Audio::new().ok();
    let mut win = Window::new(80,50,1120,720,"Rust GPT LMMS — Music Workstation 0.2");
    win.set_color(c(BG));
    let _new = button(12,12,62,"New",s,Msg::New);
    let _demo = button(80,12,68,"Demo",s,Msg::Demo);
    let _open = button(154,12,64,"Open",s,Msg::Open);
    let _save = button(224,12,62,"Save",s,Msg::Save);
    let _export = button(292,12,100,"Export WAV",s,Msg::Export);
    let _play = button(414,12,70,"Play",s,Msg::Play);
    let _pause = button(490,12,90,"Pause/Resume",s,Msg::Pause);
    let _stop = button(586,12,64,"Stop",s,Msg::Stop);
    let mut looping = CheckButton::new(660,12,64,30,"Loop"); looping.set_value(true); looping.set_label_color(c(TEXT));
    let mut mode = Choice::new(734,12,98,30,""); mode.add_choice("Pattern|Song"); mode.set_value(0);
    let _bpm_label = frame(840,12,42,30,"BPM");
    let mut bpm = ValueInput::new(885,12,62,30,"");
    bpm.set_range(40.0,240.0); bpm.set_step(1.0,1); bpm.set_value(120.0);
    bpm.set_callback(move |w| s.send(Msg::Bpm(w.value().round().clamp(40.0,240.0) as u16)));
    let _master_label = frame(950,12,55,30,"Master");
    let mut master = HorValueSlider::new(1007,12,100,30,""); master.set_range(0.,1.); master.set_step(0.01,1); master.set_value(0.75);
    master.set_callback(move |w| s.send(Msg::Master(w.value() as f32)));

    // Three custom-drawn editors share the same bounded project model.
    let mut editor = Frame::new(12,58,1096,570,"");
    editor.set_frame(FrameType::NoBox);
    let ds = state.clone();
    editor.draw(move |f| {
        let x=f.x(); let y=f.y();
        // Native file dialogs can pump redraw events while the model is borrowed.
        let Ok(model)=ds.try_borrow() else { return; };
        let p=&model.p;
        let position=model.playhead.load(Ordering::Relaxed).checked_sub(1);
        rect(x,y,f.w(),f.h(),BG);
        rect(x,y,1096,34,PANEL);
        text("BEAT / BASSLINE EDITOR   •   Click steps; click track name to select",x+10,y,720,34,TEXT);
        text("SONG EDITOR  •  Pattern placement",x+775,y,315,34,TEXT);
        for k in 0..STEPS { text(&(k+1).to_string(),x+180+k as i32*36,y+34,35,20,TEXT); }
        for k in 0..BARS { text(&(k+1).to_string(),x+780+k as i32*38,y+34,35,20,TEXT); }
        for (i,t) in p.tracks.iter().enumerate() {
            let yy=y+56+i as i32*25;
            rect(x+4,yy,164,23,if i==model.selected { 0x35634f } else { PANEL });
            let label=format!("{:02}  {}{}{}",i+1,t.voice.name(),if t.mute {" [M]"} else {""},if t.solo {" [S]"} else {""});
            text(&label,x+12,yy,152,23,TEXT);
            for k in 0..STEPS {
                rect(x+180+k as i32*36,yy,32,22,if t.steps[k] { GREEN } else if k/4%2==0 { LINE } else { PANEL });
            }
            for k in 0..BARS { rect(x+780+k as i32*38,yy,34,22,if t.bars[k] { BLUE } else { LINE }); }
        }
        if let Some(n) = position {
            rect(x+180+(n%STEPS) as i32*36,y+52,32,3,0xf0c86b);
            if n/STEPS < BARS { rect(x+780+(n/STEPS) as i32*38,y+52,34,3,0xf0c86b); }
        }
        let selected=&p.tracks[model.selected];
        rect(x,y+266,1096,30,PANEL);
        text(&format!("PIANO ROLL  •  Track {} / {}  •  C3–B4  •  1/16 grid",model.selected+1,selected.voice.name()),x+10,y+266,850,30,TEXT);
        text(if selected.voice.drum() {"Select a melodic instrument to play notes"} else {"Click a cell to add or remove a note"},x+685,y+266,410,30,TEXT);
        let names=["C","C#","D","D#","E","F","F#","G","G#","A","A#","B"];
        for row in 0..PITCHES {
            let pitch=LOW_NOTE+(PITCHES-1-row) as u8;
            let yy=y+300+row as i32*11;
            let black=matches!(pitch%12,1|3|6|8|10);
            rect(x+4,yy,75,10,if black { 0x11151c } else { 0x586574 });
            draw::set_draw_color(c(TEXT)); draw::set_font(Font::Helvetica,9);
            draw::draw_text2(&format!("{}{}",names[(pitch%12) as usize],pitch/12-1),x+9,yy,65,10,Align::Left|Align::Inside);
            for k in 0..STEPS {
                let active=selected.notes[(pitch-LOW_NOTE) as usize][k];
                rect(x+84+k as i32*63,yy,61,10,if active { GREEN } else if black { 0x252e3b } else if k/4%2==0 { LINE } else { PANEL });
            }
        }
    });
    editor.handle(move |f,e| {
        if e!=Event::Push || app::event_mouse_button()!=app::MouseButton::Left { return false; }
        let x=app::event_x()-f.x(); let y=app::event_y()-f.y();
        if (56..256).contains(&y) {
            let t=((y-56)/25) as usize;
            if (4..168).contains(&x) { s.send(Msg::Select(t)); }
            else if (180..756).contains(&x) { s.send(Msg::Step(t,((x-180)/36) as usize)); }
            else if (780..1084).contains(&x) { s.send(Msg::Bar(t,((x-780)/38) as usize)); }
        } else if (300..564).contains(&y) && (84..1092).contains(&x) {
            s.send(Msg::Note(PITCHES-1-((y-300)/11) as usize,((x-84)/63) as usize));
        }
        true
    });
    let mut selected = frame(12,636,118,30,"Track 01");
    let mut voice = Choice::new(132,636,128,30,"");
    for v in Voice::ALL { voice.add_choice(v.name()); }
    voice.set_value(0); voice.set_callback(move |w| { if w.value()>=0 { s.send(Msg::Voice(w.value() as usize)); } });
    let _gain_label=frame(270,636,45,30,"Gain");
    let mut gain=HorValueSlider::new(315,636,145,30,""); gain.set_range(0.,1.); gain.set_step(0.01,1);
    gain.set_callback(move |w| s.send(Msg::Gain(w.value() as f32)));
    let _pan_label=frame(470,636,40,30,"Pan");
    let mut pan=HorValueSlider::new(510,636,145,30,""); pan.set_range(-1.,1.); pan.set_step(0.01,1);
    pan.set_callback(move |w| s.send(Msg::Pan(w.value() as f32)));
    let mut mute=CheckButton::new(666,636,70,30,"Mute"); mute.set_label_color(c(TEXT)); mute.set_callback(move |w| s.send(Msg::Mute(w.value())));
    let mut solo=CheckButton::new(740,636,70,30,"Solo"); solo.set_label_color(c(TEXT)); solo.set_callback(move |w| s.send(Msg::Solo(w.value())));
    let _clear=button(822,636,130,"Clear pattern",s,Msg::Clear);
    let _undo=button(958,636,70,"Undo",s,Msg::Undo);
    let _redo=button(1034,636,70,"Redo",s,Msg::Redo);
    let mut status=frame(12,681,1096,27,""); status.set_align(Align::Left|Align::Inside);
    status.set_label(if audio.is_some() {"Ready • Demo loaded. Edit while playing; mixer changes apply live."} else {"No audio device detected. Editing and WAV export still work."});
    win.end(); win.show();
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
            let current_mode=if mode.value()==1 {Mode::Song} else {Mode::Pattern};
            let mut st=state.borrow_mut();
            let t=st.selected;
            let mut dirty=false;
            let before=st.p.clone();
            match m {
                Msg::New | Msg::Demo => {
                    if let Some(a)=audio.as_mut() {a.stop();}
                    st.p=if matches!(m,Msg::Demo) {Project::demo()} else {Project::default()};
                    st.selected=0; st.playhead.store(0,Ordering::Relaxed); st.undo.clear(); st.redo.clear(); status.set_label("Project ready");
                }
                Msg::Open => if let Some(path)=file(false,"*.rgm") {
                    match Project::load(&path) {
                        Ok(p)=>{ if let Some(a)=audio.as_mut(){a.stop();} st.p=p; st.selected=0; st.playhead.store(0,Ordering::Relaxed); st.undo.clear(); st.redo.clear(); status.set_label("Project loaded"); }
                        Err(e)=>status.set_label(&format!("Open failed: {e}")),
                    }
                },
                Msg::Save => if let Some(path)=file(true,"*.rgm") {
                    status.set_label(&match st.p.save(&with_ext(path,"rgm")) {Ok(())=>"Project saved".into(),Err(e)=>format!("Save failed: {e}")});
                },
                Msg::Export => if let Some(path)=file(true,"*.wav") {
                    status.set_label(&match export_wav(&with_ext(path,"wav"),&st.p,current_mode) {Ok(())=>"Stereo WAV exported".into(),Err(e)=>format!("Export failed: {e}")});
                },
                Msg::Play => {
                    if audio.is_none(){ audio=Audio::new().ok(); }
                    if let Some(a)=audio.as_mut() {
                        match a.play(shared.clone(),current_mode,looping.value()) {
                            Ok(position)=>{st.playhead=position;status.set_label(&format!("Playing {current_mode:?} • Live editing enabled"));}
                            Err(e)=>status.set_label(&format!("Playback failed: {e}")),
                        }
                    } else {status.set_label("No output device; WAV export is available.");}
                }
                Msg::Pause => if let Some(sink)=audio.as_ref().and_then(|a|a.sink.as_ref()) {
                    if sink.is_paused(){sink.play();status.set_label("Playing");}else{sink.pause();status.set_label("Paused");}
                },
                Msg::Stop => { if let Some(a)=audio.as_mut(){a.stop();} st.playhead.store(0,Ordering::Relaxed); status.set_label("Stopped"); }
                Msg::Select(i)=>st.selected=i,
                Msg::Bpm(v)=>{st.p.bpm=v;dirty=true;}
                Msg::Master(v)=>{st.p.master=v;dirty=true;}
                Msg::Gain(v)=>{st.p.tracks[t].gain=v;dirty=true;}
                Msg::Pan(v)=>{st.p.tracks[t].pan=v;dirty=true;}
                Msg::Voice(v)=>if let Some(v)=Voice::ALL.get(v){st.p.tracks[t].voice=*v;dirty=true;},
                Msg::Mute(v)=>{st.p.tracks[t].mute=v;dirty=true;}
                Msg::Solo(v)=>{st.p.tracks[t].solo=v;dirty=true;}
                Msg::Step(i,k)=>{st.p.tracks[i].steps[k]=!st.p.tracks[i].steps[k];st.selected=i;dirty=true;}
                Msg::Bar(i,k)=>{st.p.tracks[i].bars[k]=!st.p.tracks[i].bars[k];st.selected=i;dirty=true;}
                Msg::Note(n,k)=>{if !st.p.tracks[t].voice.drum(){st.p.tracks[t].notes[n][k]=!st.p.tracks[t].notes[n][k];dirty=true;}}
                Msg::Undo=>{if let Some(p)=st.undo.pop(){st.redo.push(before.clone());st.p=p;status.set_label("Undo");}}
                Msg::Redo=>{if let Some(p)=st.redo.pop(){st.undo.push(before.clone());st.p=p;status.set_label("Redo");}}
                Msg::Clear=>{st.p.tracks[t].steps=[false;STEPS];st.p.tracks[t].notes=[[false;STEPS];PITCHES];dirty=true;}
            }
            if dirty {
                if st.undo.len() >= 64 { st.undo.remove(0); }
                st.undo.push(before); st.redo.clear();
                status.set_label("Edited • Playback updates live; save to keep changes.");
            }
            if dirty || matches!(m,Msg::Undo|Msg::Redo|Msg::New|Msg::Demo|Msg::Open) {
                if let Ok(mut p)=shared.lock() {p.0=p.0.wrapping_add(1);p.1=st.p.clone();}
            }
            refresh(&st,&mut selected,&mut voice,&mut gain,&mut pan,&mut mute,&mut solo,&mut bpm,&mut master);
            drop(st); editor.redraw();
        }
    }
}
