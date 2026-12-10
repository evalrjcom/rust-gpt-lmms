//! Original chord and accompaniment templates.
use super::*;
const NAMES:[&str;12]=["C","C#","D","Eb","E","F","F#","G","Ab","A","Bb","B"];
pub fn chord(p:&Pattern,step:usize)->String{
    if step>=STEPS{return "—".into();}let mut pcs=[false;12];
    for row in 0..PITCHES{for s in 0..=step{if p.notes[row][s] && s+p.lengths[row][s].max(1)as usize>step{pcs[(LOW_NOTE as usize+row)%12]=true;}}}
    let count=pcs.iter().filter(|&&v|v).count();if count<3{return "—".into();}
    for root in 0..12{if !pcs[root]{continue;}for (suffix,intervals) in [("maj7",&[0,4,7,11][..]),("m7",&[0,3,7,10][..]),("7",&[0,4,7,10][..]),("",&[0,4,7][..]),("m",&[0,3,7][..]),("dim",&[0,3,6][..]),("sus4",&[0,5,7][..])]{if intervals.len()==count&&intervals.iter().all(|&i|pcs[(root+i)%12]){return format!("{}{}",NAMES[root],suffix);}}} "Other".into()
}
fn put(p:&mut Pattern,row:usize,step:usize,len:u8,vel:u8){let row=row+ROOT_ROW;if row<PITCHES&&step<STEPS{p.notes[row][step]=true;p.lengths[row][step]=len.min((STEPS-step)as u8);p.velocities[row][step]=vel;}}
pub fn generate(style:usize,key:usize)->Project{
    let mut p=Project::default();p.bpm=match style{1=>96,2=>140,_=>120};
    p.tracks[4].voice=Voice::Triple;p.tracks[5].voice=Voice::Triangle;p.tracks[6].voice=Voice::Fm;p.tracks[7].voice=Voice::Sine;
    p.tracks[4].gain=0.55;p.tracks[5].gain=0.28;p.tracks[6].gain=0.23;p.tracks[7].gain=0.18;
    let progression=match style{1=>[(0,true),(8,false),(3,false),(10,false)],2=>[(0,true),(10,false),(8,false),(7,false)],_=>[(0,false),(7,false),(9,true),(5,false)]};
    for (b,(root,minor)) in progression.into_iter().enumerate(){let root=(root+key)%12;let third=if minor{3}else{4};let notes=[root,(root+third)%12,(root+7)%12];
        for i in 0..8{let mut pat=Pattern::default();
            match i{0=>for s in if style==1{vec![0,6,10]}else{vec![0,4,8,12]}{pat.steps[s]=true;},
            1=>{pat.steps[4]=true;pat.steps[12]=true;},2=>for s in (0..16).step_by(if style==2{1}else{2}){pat.steps[s]=true;},
            3=>{pat.steps[12]=true;},4=>for s in [0,6,8,14]{put(&mut pat,root,s,2,105);},
            5=>for n in notes{put(&mut pat,n+12,0,16,78);},
            6=>for s in (0..16).step_by(2){put(&mut pat,notes[(s/2)%3]+12,s,1,80);},
            _=>for n in notes{put(&mut pat,n,0,8,60);}}
            p.tracks[i].set_pattern(b,pat);p.tracks[i].bars[b]=true;p.tracks[i].bars[b+4]=true;p.tracks[i].clip_patterns[b]=b as u8;p.tracks[i].clip_patterns[b+4]=b as u8;p.session[i]=1;
        }
    } p
}
#[cfg(test)]mod tests{use super::*;#[test]fn generation_and_chords(){let p=generate(0,0);assert!(p.validate().is_ok());assert_eq!(p.song_bars(),8);assert_eq!(chord(&p.tracks[5].pattern(0),4),"C");assert_eq!(chord(&p.tracks[5].pattern(2),4),"Am");}}
