//! Preallocated channel, bus and master DSP. No allocations in process_frame.
use super::{RATE,TRACKS};
use serde::{Serialize,Deserialize};
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]
pub struct ChannelFx{pub bass:f32,pub treble:f32,pub compression:f32,pub reverb_send:f32,pub bus:u8}
impl Default for ChannelFx{fn default()->Self{Self{bass:0.,treble:0.,compression:0.,reverb_send:0.,bus:0}}}
impl ChannelFx{pub fn validate(&self)->Result<(),String>{if self.bus>2||[self.bass,self.treble].iter().any(|v|!v.is_finite()||!(-1.0..=1.).contains(v))||[self.compression,self.reverb_send].iter().any(|v|!v.is_finite()||!(0.0..=1.).contains(v)){return Err("Invalid channel FX".into());}Ok(())}}
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]
pub struct MixerFx{pub bus_gain:[f32;2],pub bus_compression:[f32;2],pub master_compression:f32,pub reverb_return:f32}
impl Default for MixerFx{fn default()->Self{Self{bus_gain:[1.;2],bus_compression:[0.;2],master_compression:0.,reverb_return:0.5}}}
impl MixerFx{pub fn validate(&self)->Result<(),String>{if self.bus_gain.iter().chain(self.bus_compression.iter()).chain([&self.master_compression,&self.reverb_return]).any(|v|!v.is_finite()||!(0.0..=1.).contains(v)){return Err("Invalid mixer FX".into());}Ok(())}}
#[derive(Clone,Copy,Default)]
struct Dynamics{env:f32}
impl Dynamics{
    fn process(&mut self,x:[f32;2],amount:f32)->[f32;2]{
        let peak=x[0].abs().max(x[1].abs());self.env+=(if peak>self.env{0.015}else{0.00035})*(peak-self.env);
        if amount<=0.||self.env<0.30{return x;}
        let gain=(0.30+(self.env-0.30)/(1.+amount*9.))/self.env;[x[0]*gain,x[1]*gain]
    }
}
struct Comb{samples:Vec<[f32;2]>,pos:usize,feedback:f32}
impl Comb{fn new(ms:usize,feedback:f32)->Self{Self{samples:vec![[0.;2];(RATE as usize*ms/1000).max(1)],pos:0,feedback}}fn process(&mut self,x:[f32;2])->[f32;2]{let y=self.samples[self.pos];self.samples[self.pos]=[x[0]+y[0]*self.feedback,x[1]+y[1]*self.feedback];self.pos=(self.pos+1)%self.samples.len();y}}
pub struct Rack{low:[[f32;2];TRACKS],high_low:[[f32;2];TRACKS],eq:[[f32;2];TRACKS],channel:[Dynamics;TRACKS],bus:[Dynamics;2],master:Dynamics,combs:[Comb;4]}
impl Rack{
    pub fn new()->Self{Self{low:[[0.;2];TRACKS],high_low:[[0.;2];TRACKS],eq:[[1.;2];TRACKS],channel:[Dynamics::default();TRACKS],bus:[Dynamics::default();2],master:Dynamics::default(),combs:[Comb::new(29,0.68),Comb::new(37,0.64),Comb::new(41,0.61),Comb::new(47,0.58)]}}
    pub fn configure(&mut self,i:usize,f:ChannelFx){self.eq[i]=[10.0_f32.powf(f.bass*12./20.),10.0_f32.powf(f.treble*12./20.)];}
    pub fn channel(&mut self,i:usize,x:[f32;2],f:ChannelFx)->[f32;2]{
        let mut y=[0.;2];for ch in 0..2{self.low[i][ch]+=0.028*(x[ch]-self.low[i][ch]);self.high_low[i][ch]+=0.49*(x[ch]-self.high_low[i][ch]);let high=x[ch]-self.high_low[i][ch];y[ch]=x[ch]+(self.eq[i][0]-1.)*self.low[i][ch]+(self.eq[i][1]-1.)*high;}
        self.channel[i].process(y,f.compression)
    }
    pub fn mix(&mut self,mut direct:[f32;2],buses:[[f32;2];2],send:[f32;2],f:MixerFx)->[f32;2]{
        for i in 0..2{let y=self.bus[i].process(buses[i],f.bus_compression[i]);for ch in 0..2{direct[ch]+=y[ch]*f.bus_gain[i];}}
        let mut wet=[0.;2];for (i,c) in self.combs.iter_mut().enumerate(){let y=c.process(if i%2==0{send}else{[send[1],send[0]]});wet[0]+=y[0]*0.18;wet[1]+=y[1]*0.18;}
        for ch in 0..2{direct[ch]+=wet[ch]*f.reverb_return;}
        self.master.process(direct,f.master_compression)
    }
}
#[cfg(test)]mod tests{use super::*;
#[test]fn bus_mute_and_reverb(){let mut r=Rack::new();let mut f=MixerFx::default();f.bus_gain[0]=0.;assert_eq!(r.mix([0.;2],[[0.8;2],[0.;2]],[0.;2],f),[0.;2]);r.mix([0.;2],[[0.;2];2],[1.;2],f);assert!((0..RATE/10).any(|_|r.mix([0.;2],[[0.;2];2],[0.;2],f)[0].abs()>0.01));}
#[test]fn compressor_reduces_sustained_signal(){let mut r=Rack::new();let mut f=ChannelFx::default();f.compression=1.;r.configure(0,f);let mut y=[0.;2];for _ in 0..2000{y=r.channel(0,[0.9;2],f);}assert!(y[0]<0.5&&y[0]>0.25);}
}
