//! 無線裝置電量環：展開頁、詳情、常駐條和側邊島。
//! 動效只在展開時出現（充電流光、低電量呼吸、一次性事件）；常駐條保持靜止，不搶注意力。
use crate::{anim,app::{App,Env,BLUETOOTH_PAGE},bt::{BatteryReading,BatterySource,Device,DeviceKind},paint::{self,Card,H},theme::{self,W},bar_layout};
use eframe::egui::Color32;
use std::f32::consts::{PI,TAU};
use std::time::Instant;

/// 一次性事件的起始時間（秒，取 App::t）。
#[derive(Clone,Debug,Default)]
pub(crate) struct WirelessFx {
    /// 電量變化：從哪個百分比緩動過來。
    pub morph:Option<(u8,f64)>,
    last_level:Option<(BatterySource,u8)>,
    last_charge:Option<ChargeReport>,
    band_level:u8,
    morph_from_band:u8,
    pub plug:Option<f64>,
    pub unplug:Option<f64>,
    pub full:Option<f64>,
    /// 跌進橙色或紅色時，圖標左右輕晃。
    pub nudge:Option<f64>,
}
#[derive(Clone,Copy,Debug)]
struct ChargeReport { charging:bool, level:u8, at:Instant }
const FLOW:f64=1.8;
const ENTER:f32=0.9;
const STAGGER:f32=0.07;
const LINKED:&str="已連線";
const RECEIVER_NOTE:&str="2.4G 接收器 · 這類接收器不提供電量";
const NO_BATTERY_NOTE:&str="裝置沒有提供電量";
/// 連上後這麼久還沒有電量讀數，就當作裝置不提供電量。新連線會立即讀一次，讀數通常幾秒內到。
const READ_GRACE:f64=15.0;

fn charge_state(device:&Device,fx:Option<&WirelessFx>)->Option<bool> {
    let now=Instant::now();
    if device.stale_at(now) {return None;}
    device.reading.as_ref().and_then(|r|r.charging).or_else(|| {
        let report=fx?.last_charge?;
        (now.saturating_duration_since(report.at)<=crate::bt::FRESH_FOR).then_some(report.charging)
    })
}

fn charging(device:&Device,fx:Option<&WirelessFx>)->bool {
    charge_state(device,fx)==Some(true)
}
fn stale(device:&Device)->bool {device.stale_at(Instant::now())}
/// 無線頁要看哪些裝置：手動移除的不列，離線的預設也不列（`show_offline` 開啟才保留）。
pub(crate) fn visible_devices(devices:Vec<Device>,hidden:&[String],show_offline:bool)->Vec<Device> {
    devices.into_iter()
        .filter(|d|!hidden.iter().any(|h|h==&d.id))
        .filter(|d|show_offline||d.connected)
        .collect()
}
/// 綠 ≥50 · 黃 20–49 · 橙 10–19 · 紅 <10。
pub(crate) fn level_color(level:u8)->Color32 {
    band_color(band(level))
}
fn band(level:u8)->u8 {if level>=50 {3} else if level>=20 {2} else if level>=10 {1} else {0}}
fn band_color(value:u8)->Color32 {[theme::RED,theme::ORANGE,theme::YELLOW,theme::GREEN][value as usize]}
fn display_band(device:&Device,fx:Option<&WirelessFx>)->Option<u8> {
    device.battery.map(|level|fx.filter(|f|f.last_level.is_some()).map_or_else(||band(level),|f|band(f.band_level)))
}
pub(crate) fn color(device:&Device,fx:Option<&WirelessFx>)->Color32 {
    display_band(device,fx).filter(|_|!stale(device)).map_or(theme::DIM,band_color)
}
fn low(device:&Device,fx:Option<&WirelessFx>)->bool {
    !stale(device)&&!charging(device,fx)&&device.battery.map(band).is_some_and(|b|b<2)
}

/// 閃電由兩個三角拼成（填充多邊形只支援凸形）。設計稿座標系 12×16。
fn bolt(c:&Card,cx:f32,cy:f32,h:f32,col:Color32) {
    if h<=0.2 {return;}
    let s=h/16.0;let p=|x:f32,y:f32|(cx+(x-6.0)*s,cy+(y-8.0)*s);
    c.poly(&[p(7.6,0.6),p(1.2,9.0),p(7.0,9.0)],col);
    c.poly(&[p(4.2,15.4),p(10.8,6.8),p(5.0,6.8)],col);
}
/// 充電標識的縮放：接電時彈出、拔電時縮回；展開時跟流光同拍跳一下。
fn bolt_scale(device:&Device,fx:Option<&WirelessFx>,t:f64,live:bool)->f32 {
    let is_charging=charging(device,fx);
    let fx=fx.filter(|_|live).cloned().unwrap_or_default();
    if !is_charging {
        return fx.unplug.map_or(0.0,|at|{let k=((t-at)/0.35) as f32;if k<1.0 {1.0-anim::clamp01(k)}else{0.0}});
    }
    if let Some(at)=fx.plug {
        let k=((t-at)/0.55) as f32;
        if (0.0..1.0).contains(&k) {return if k<0.6 {k/0.6*1.35}else{1.35-0.35*(k-0.6)/0.4};}
    }
    if !live||device.battery==Some(100) {return 1.0;}
    let u=((t%FLOW)/FLOW) as f32;
    if u<0.82 {1.0} else if u<0.91 {1.0+0.22*(u-0.82)/0.09} else {1.22-0.22*(u-0.91)/0.09}
}

/// linked：已連線但沒有電量可看（2.4G 接收器，或確認不報電量的裝置），畫藍色連線環。
struct RingSpec {r:f32,w:f32,icon:f32,live:bool,enter:f32,hover:bool,linked:bool}

/// 弧線從 12 點鐘順時針。展開時疊加：低電量呼吸、充電流光與弧端閃點、接電/充滿波紋、充滿掃光、跌檔晃動。
fn ring(c:&Card,cx:f32,cy:f32,spec:&RingSpec,device:&Device,fx:Option<&WirelessFx>,t:f64) {
    let rr=spec.r-spec.w/2.0;let chg=charging(device,fx);
    let mut track=if spec.hover {paint::mix(theme::TRACK,theme::WHITE,0.18)} else {theme::TRACK};
    let critical=display_band(device,fx)==Some(0);
    let is_low=low(device,fx);
    let mut col=color(device,fx);
    let fx=fx.filter(|_|spec.live);
    if spec.live&&critical&&!stale(device)&&!chg {track=paint::mix(track,theme::RED,0.22);}
    match device.battery {
        // 已連線無電量：軌道中線壓一條細藍環，表示“連著”，不表示電量。
        None if spec.linked=>{c.ring_centered(cx,cy,rr,spec.w,track);c.ring_centered(cx,cy,rr,spec.w*0.5,paint::alpha(theme::LINK,0.9));}
        // 虛線只留給“正在讀取”。
        None=>for i in 0..24 {let a=i as f32/24.0*TAU;c.arc(cx,cy,rr,a,a+TAU/24.0*0.42,spec.w*0.8,track);},
        Some(_)=>c.ring_centered(cx,cy,rr,spec.w,track),
    }
    let target=device.battery.map_or(0.0,|b|b as f32/100.0);
    let mut frac=target;
    if let Some(fx)=fx {
        if let Some((from,at))=fx.morph {
            let k=anim::clamp01(((t-at)/0.8) as f32);
            if k<1.0 {
                let e=anim::ease_out_cubic(k);frac=from as f32/100.0+(target-from as f32/100.0)*e;
                if !stale(device) {col=paint::mix(band_color(fx.morph_from_band),col,e);}
            }
        }
    }
    frac*=anim::ease_out_cubic(spec.enter);
    if spec.live&&is_low {
        // 呼吸用混向軌道色代替透明度，弧線和圓頭疊在一起時不會出現深色接縫。
        let period=if critical {1.3} else {2.6};
        let k=0.5-0.5*((t/period) as f32*TAU).cos();col=paint::mix(col,track,0.6*k);
    }
    let a0=-PI/2.0;let a1=a0+TAU*frac;
    if frac>0.002 {
        c.arc(cx,cy,rr,a0,a1,spec.w,col);
        for a in [a0,a1] {c.circle(cx+rr*a.cos(),cy+rr*a.sin(),spec.w/2.0,col);}
    }
    if let Some(fx)=fx.filter(|_|spec.live) {
        for at in [fx.plug,fx.full].into_iter().flatten() {
            for i in 0..2 {
                let k=((t-at) as f32-i as f32*0.9)/0.9;
                if (0.0..1.0).contains(&k) {c.ring_centered(cx,cy,spec.r*(0.95+0.5*k),(spec.w*0.5).max(1.0),paint::alpha(col,0.85*(1.0-k)));}
            }
        }
        if let Some(at)=fx.full {
            let k=((t-at)/1.1) as f32;
            if (0.0..1.0).contains(&k) {let e=anim::ease_in_out(k);let s=a0+e*TAU;c.arc(cx,cy,rr,s,s+0.14*TAU,spec.w,paint::alpha(paint::mix(col,theme::WHITE,0.7),1.0-k));}
        }
    }
    if spec.live&&chg&&frac<0.999&&spec.enter>=1.0&&frac>0.02 {
        let span=TAU*frac;let seg=(0.1*TAU).min(span*0.5);
        let u=((t%FLOW)/FLOW) as f32;let e=anim::ease_in_out(u);
        let fade=anim::smoothstep(0.0,0.15,u)*(1.0-anim::smoothstep(0.85,1.0,u))*0.95;
        let s=a0+e*(span-seg);
        c.arc(cx,cy,rr,s,s+seg,spec.w,paint::alpha(paint::mix(col,theme::WHITE,0.65),fade));
        if u>0.8 {
            let k=(u-0.8)/0.2;let (scale,op)=if k<0.5 {(0.3+1.2*k/0.5,k/0.5)} else {(1.5-0.5*(k-0.5)/0.5,1.0-(k-0.5)/0.5)};
            c.circle(cx+rr*a1.cos(),cy+rr*a1.sin(),spec.w*0.55*scale,paint::alpha(paint::mix(col,theme::WHITE,0.6),op));
        }
    }
    let mut dx=0.0;
    if let Some(at)=fx.and_then(|fx|fx.nudge).filter(|_|spec.live) {
        let e=(t-at) as f32;if (0.0..1.2).contains(&e) {dx=2.5*(e/0.6*TAU).sin()*(1.0-e/1.2);}
    }
    let tint=if (stale(device)&&!spec.linked)||!device.connected {theme::DIM} else {theme::WHITE};
    // 2.4G 接收器在環底壓一枚“2.4G”角標，圖標略上移給角標讓位；常駐小環裡不畫。
    let chip=device.kind==DeviceKind::Receiver24G&&device.battery.is_none()&&spec.r>=15.0;
    let dy=if chip {-spec.r*0.08} else {0.0};
    crate::extras::device_icon_tinted(c,device.icon_kind(),cx-spec.icon/2.0+dx,cy-spec.icon/2.0+dy,spec.icon,tint);
    if chip {
        let k=if spec.r>35.0 {1.4} else {1.0};
        let (w,h)=(28.0*k,14.0*k);let y=cy+spec.r-h/2.0+spec.r*0.08;
        c.fill(cx-w/2.0-2.0,y-h/2.0-2.0,w+4.0,h+4.0,h/2.0+2.0,Color32::BLACK);
        c.fill(cx-w/2.0,y-h/2.0,w,h,h/2.0,theme::LINK);
        c.centered_text(cx,y,"2.4G",9.0*k,W::Bold,theme::WHITE,H::Center);
    }
}

fn battery_percent(percent:u8,reading:Option<&BatteryReading>)->String {
    let marker=if reading.is_some_and(|reading|reading.approximate) {"≈"} else {""};
    format!("{marker}{percent}%")
}

/// 百分比（充電時前面帶閃電）。centered 時整組以 x 居中，否則從 x 左對齊。返回總寬。
fn reading(c:&Card,x:f32,cy:f32,size:f32,device:&Device,fx:Option<&WirelessFx>,t:f64,live:bool,enter:f32,centered:bool,linked:bool)->f32 {
    if linked&&device.battery.is_none() {
        let size=size*0.87;let tw=c.text_w(LINKED,size,W::Semibold);
        c.centered_text(if centered {x-tw/2.0} else {x},cy,LINKED,size,W::Semibold,theme::LINK_SOFT,H::Left);
        return tw;
    }
    let col=color(device,fx);
    let text=match device.battery {
        None=>"···".to_string(),
        Some(level)=>{
            let mut shown=level as f32;
            if let Some((from,at))=fx.filter(|_|live).and_then(|fx|fx.morph) {
                let k=anim::clamp01(((t-at)/0.8) as f32);shown=from as f32+(level as f32-from as f32)*anim::ease_out_cubic(k);
            }
            format!("{}%",(shown*anim::ease_out_cubic(enter)).round() as u8)
        }
    };
    let weight=if device.battery.is_some()&&!stale(device) {W::Bold} else {W::Semibold};
    let tw=c.text_w(&text,size,weight);
    let scale=bolt_scale(device,fx,t,live);
    let bw=if scale>0.0 {size*0.62+2.0} else {0.0};
    let left=if centered {x-(tw+bw)/2.0} else {x};
    if scale>0.0 {bolt(c,left+size*0.31,cy,size*0.84*scale,col);}
    c.centered_text(left+bw,cy,&text,size,weight,col,H::Left);
    tw+bw
}

/// 讀數時長：1 分鐘內按秒，1 小時內按分鐘，1 天內按小時（帶零頭分鐘），再往上按天。
pub(crate) fn duration_text(secs:u64)->String {
    let (minutes,hours,days)=(secs/60,secs/3600,secs/86400);
    if secs<60 {format!("{secs} 秒")}
    else if hours==0 {format!("{minutes} 分鐘")}
    else if days==0 {if minutes%60==0 {format!("{hours} 小時")} else {format!("{hours} 小時 {} 分鐘",minutes%60)}}
    else {format!("{days} 天")}
}
fn reading_age(reading:&BatteryReading)->String {
    let secs=match reading.source {
        BatterySource::Windows=>reading.observed.saturating_duration_since(reading.value_since).as_secs(),
        _=>reading.observed.elapsed().as_secs(),
    };
    let age=duration_text(secs);
    match reading.source {
        BatterySource::Windows if secs==0=>"剛讀到".into(),
        BatterySource::Windows=>format!("讀數已保持 {age}"),
        _=>format!("{age}前讀取"),
    }
}

fn unavailable_note(device:&Device)->&'static str {
    if device.airpods_supported {"電量未知"} else {NO_BATTERY_NOTE}
}

fn battery_label(device:&Device)->String {
    device.battery.map_or_else(||"未上報電量".into(),|percent|battery_percent(percent,device.reading.as_ref()))
}

/// 只識別到接收器不代表讀到外設電量；其他藍牙裝置沿用原本規則。
fn wireless_resident_eligible(device:&Device)->bool {
    device.kind!=DeviceKind::Receiver24G
        ||(device.connected&&device.battery.is_some()&&!stale(device))
}

impl App {
    /// 展開頁入場進度：每台裝置錯開 70ms，0.9s 畫完。
    fn wireless_enter(&self,index:usize)->f32 {
        self.wireless_enter_at.map_or(1.0,|at|anim::clamp01(((self.t-at) as f32-index as f32*STAGGER)/ENTER))
    }
    /// 展開頁是否需要持續重繪：入場、充電流光、低電量呼吸或一次性事件進行中。
    pub(crate) fn wireless_animating(&self)->bool {
        if !(self.open&&self.page==BLUETOOTH_PAGE) {return false;}
        self.wireless_enter_at.is_some_and(|at|self.t-at<ENTER as f64+0.5)
            || self.wireless_devices.iter().any(|d|{let fx=self.wireless_fx.get(&d.id);d.connected&&(charging(d,fx)||low(d,fx))})
            || self.wireless_fx.values().any(|fx|[fx.morph.map(|m|m.1),fx.plug,fx.unplug,fx.full,fx.nudge].into_iter().flatten().any(|at|self.t-at<2.0))
    }
    /// 已連線但沒有電量可看：接收器一插上就是；其他裝置連上超過 READ_GRACE 仍沒讀數才算。
    fn wireless_linked(&self,device:&Device)->bool {
        device.connected&&device.battery.is_none()&&(device.kind==DeviceKind::Receiver24G
            ||self.wireless_seen_at.get(&device.id).is_none_or(|at|self.t-at>=READ_GRACE))
    }
    /// 手動移除一台裝置：記進隱藏清單、取消常駐，立刻從清單消失（無線設定可恢復）。
    pub(crate) fn hide_wireless(&mut self,id:&str) {
        if !self.settings.bluetooth_hidden.iter().any(|h|h==id) {self.settings.bluetooth_hidden.push(id.to_owned());}
        self.settings.bluetooth_pinned.retain(|p|p!=id);
        self.wireless_devices.retain(|d|d.id!=id);
        if self.wireless_focus.as_deref()==Some(id) {self.wireless_focus=None;}
        self.settings.save();
    }
    /// 對比新舊快照，記錄一次性動效並按需在島上提示。
    pub(crate) fn track_wireless_changes(&mut self,next:&[Device]) {
        let now=self.t;
        self.wireless_seen_at.retain(|id,_|next.iter().any(|d|d.connected&&d.id==*id));
        for device in next.iter().filter(|d|d.connected) {self.wireless_seen_at.entry(device.id.clone()).or_insert(now);}
        self.wireless_fx.retain(|id,_|next.iter().any(|d|d.connected&&d.id==*id));
        self.wireless_alerted.retain(|_,at|now-*at<600.0);
        for device in next.iter().filter(|d|d.connected&&!stale(d)) {
            let Some(r)=device.reading.as_ref() else {continue};
            let fx=self.wireless_fx.entry(device.id.clone()).or_default();
            let was=fx.last_charge;
            let mut events=vec![];
            match (was.map(|r|r.charging),r.charging) {
                (Some(false),Some(true))=>{fx.plug=Some(now);fx.unplug=None;events.push("開始充電");}
                (Some(true),Some(false))=>{fx.unplug=Some(now);fx.plug=None;}
                _=>{}
            }
            if let Some(charging)=r.charging {
                if r.percent==100&&was.is_some_and(|r|r.level<100&&(r.charging||charging)) {
                    fx.full=Some(now);events.push("已充滿，可以拔掉了");
                }
                fx.last_charge=Some(ChargeReport{charging,level:r.percent,at:r.observed});
            }
            let old=fx.last_level;
            let old_band=band(fx.band_level);
            if old!=Some((r.source,r.percent)) {
                // 換來源時容忍兩個百分點的偏差，百分比仍展示原值。
                let hold=old.is_some_and(|(source,_)|source!=r.source&&fx.band_level.abs_diff(r.percent)<=2);
                if !hold {fx.band_level=r.percent;}
                let new_band=band(fx.band_level);
                if let Some((_,from))=old.filter(|(_,level)|*level!=r.percent) {
                    fx.morph=Some((from,now));fx.morph_from_band=old_band;
                }
                fx.last_level=Some((r.source,r.percent));
                if !charging(device,Some(fx))&&new_band<2&&(old.is_none()||new_band<old_band) {
                    fx.nudge=Some(now);
                    events.push(if new_band==0 {"電量即將耗盡，請儘快充電"} else {"電量偏低"});
                }
            }
            for event in events {self.battery_alert(device,event);}
        }
    }
    /// 電量事件提示：同一台裝置的同一件事 10 分鐘內只提示一次。
    fn battery_alert(&mut self,device:&Device,event:&'static str) {
        if !self.settings.bluetooth_battery_notifications||!self.module_on(BLUETOOTH_PAGE) {return;}
        let key=(device.id.clone(),event);
        if self.wireless_alerted.get(&key).is_some_and(|at|self.t-at<600.0) {return;}
        self.wireless_alerted.insert(key,self.t);
        let Some(level)=device.battery else {return};
        self.enqueue_alert(crate::extras::Alert{
            source:crate::extras::AlertSource::Internal,title:"藍牙裝置".into(),
            body:format!("{} · {event} · {}",device.name,battery_percent(level,device.reading.as_ref())),page:BLUETOOTH_PAGE,at:self.t,duration:2.6,
            bluetooth:Some((device.kind,true)),meeting:None,unread:None,
        },false);
    }

    /// 常駐候選：自動模式取有電量讀數的裝置，自定義只取勾選的；按電量從低到高，最多兩台。
    pub(crate) fn wireless_resident(&self)->Vec<Device> {
        if !self.settings.show_bluetooth||!self.module_on(BLUETOOTH_PAGE){return vec![];}
        let custom=self.settings.bluetooth_resident_custom;
        let mut devices:Vec<_>=self.wireless_devices.iter().filter(|d|d.connected&&wireless_resident_eligible(d))
            .filter(|d|if custom {self.settings.bluetooth_pinned.contains(&d.id)} else {d.battery.is_some()}).cloned().collect();
        devices.sort_by_key(|d|(stale(d),d.battery.unwrap_or(101)));
        devices.truncate(2);devices
    }
    fn resident_value(&self,device:&Device)->bool {
        let fx=self.wireless_fx.get(&device.id);
        device.battery.is_some()&&(self.settings.bluetooth_resident_style==0||charging(device,fx)||low(device,fx))
    }
    fn resident_slot(&self,device:&Device)->f32 {
        if !self.resident_value(device) {return 18.0;}
        let digits=device.battery.map_or(1,|b|b.to_string().len()) as f32;
        let marker=if device.reading.as_ref().is_some_and(|reading|reading.approximate){8.0}else{0.0};
        18.0+3.0+if charging(device,self.wireless_fx.get(&device.id)){8.0}else{0.0}+digits*5.8+8.0+marker
    }
    /// 常駐條上無線裝置一組的寬度（含裝置之間 8 的間距）。
    pub(crate) fn wireless_bar_width(&self)->f32 {
        let devices=self.wireless_resident();
        devices.iter().map(|d|self.resident_slot(d)).sum::<f32>()+8.0*devices.len().saturating_sub(1) as f32
    }
    /// 常駐條：靜止的小環 + 數字，不走流光、不呼吸。
    pub(crate) fn draw_wireless_bar(&mut self,c:&Card,cx:f32,layout:&bar_layout::Layout) {
        let Some(x)=layout.x[bar_layout::BLUETOOTH] else{return;};
        let devices=self.wireless_resident();let total=self.wireless_bar_width().min(layout.widths[bar_layout::BLUETOOTH]+0.5);
        let mut left=cx+x-total/2.0;
        for device in &devices {
            let w=self.resident_slot(device);if left+w>cx+x+total/2.0+0.5 {break;}
            let spec=RingSpec{r:9.0,w:2.0,icon:10.0,live:false,enter:1.0,hover:false,linked:self.wireless_linked(device)};
            let fx=self.wireless_fx.get(&device.id);
            ring(c,left+9.0,15.0,&spec,device,fx,self.t);
            if self.resident_value(device) {reading(c,left+21.0+(w-21.0)/2.0,15.5,9.5,device,fx,self.t,false,1.0,true,false);}
            let tip=format!("{} · {}",device.name,battery_label(device));
            let hit=c.hit(left-2.0,2.0,w+4.0,26.0,("wireless-resident",&device.id));
            if crate::quota_ui::bar_tooltip(hit,tip).clicked(){self.wireless_focus=Some(device.id.clone());self.show_page(BLUETOOTH_PAGE);}
            left+=w+8.0;
        }
    }
    pub(crate) fn draw_wireless_side(&mut self,c:&Card,cx:f32,y:f32) {
        let Some(device)=self.wireless_resident().into_iter().next() else{return;};
        let spec=RingSpec{r:11.0,w:2.2,icon:12.0,live:false,enter:1.0,hover:false,linked:self.wireless_linked(&device)};
        let value=self.resident_value(&device);
        let ring_y=if value {y-6.0} else {y};
        let fx=self.wireless_fx.get(&device.id);
        ring(c,cx,ring_y,&spec,&device,fx,self.t);
        if value {reading(c,cx,y+14.0,8.5,&device,fx,self.t,false,1.0,true,false);}
        let hit=c.hit(cx-17.0,y-18.0,34.0,37.0,"wireless-side");
        if crate::quota_ui::bar_tooltip(hit,device.name.clone()).clicked(){self.wireless_focus=Some(device.id.clone());self.show_page(BLUETOOTH_PAGE);}
    }

    pub(crate) fn page_wireless(&mut self,c:&Card,env:&Env) {
        if self.wireless_enter_at.is_none() {self.wireless_enter_at=Some(self.t);}
        let devices=self.wireless_devices.clone();
        // 只有一台時直接用詳情版式，不讓一個小環孤零零地待在中間。
        if devices.len()==1 {self.wireless_detail(c,&devices[0],false);return;}
        if let Some(id)=self.wireless_focus.clone() {
            if let Some(device)=devices.iter().find(|d|d.id==id) {
                self.wireless_detail(c,device,true);
                return;
            }
            self.wireless_focus=None;
        }
        if devices.is_empty(){
            crate::extras::device_icon(c,DeviceKind::Other,191.5,51.0,36.0);
            let hidden=self.settings.bluetooth_hidden.len();
            c.text(209.5,112.0,if env.bt_ready{"還沒有連線的裝置"}else{"正在讀取無線裝置"},13.0,W::Semibold,theme::WHITE,H::Center);
            let hint=if hidden>0 {format!("已隱藏 {hidden} 台裝置 · 設定 → 無線裝置可恢復")} else {"連線藍牙裝置或插入支援的 2.4G 接收器".into()};
            c.text(209.5,135.0,&hint,10.5,W::Regular,theme::DIM,H::Center);return;
        }
        let per_page=if devices.len()<=6 {devices.len()} else {4};
        let pages=devices.len().div_ceil(per_page);self.wireless_offset=self.wireless_offset.min(pages-1);
        let shown:Vec<_>=devices.iter().skip(self.wireless_offset*per_page).take(per_page).collect();
        let compact=per_page>4;
        let (col_w,gap,r,w,icon,pct,name,ring_y,pct_y,name_y)=if compact {(64.0,4.0,23.0,3.5,19.0,13.0,9.5,78.0,118.0,136.0)} else {(82.0,12.0,29.0,4.0,24.0,15.0,10.0,80.0,127.0,146.0)};
        let count=shown.len() as f32;
        // 展開頁兩側留給翻頁箭頭，兩端的裝置也能完整點擊。
        let col_w=f32::min(col_w,(crate::app::PW-72.0-(count-1.0)*gap)/count);
        let start=(crate::app::PW-(count*col_w+(count-1.0)*gap))/2.0;
        for (index,device) in shown.iter().enumerate() {
            let x=start+index as f32*(col_w+gap);let cx=x+col_w/2.0;
            let linked=self.wireless_linked(device);
            let details=if device.kind==DeviceKind::Receiver24G&&device.battery.is_none() {format!("{}\n{RECEIVER_NOTE}",device.name)}
                else if linked {format!("{}\n{} · {}",device.name,LINKED,unavailable_note(device))} else {
                device.reading.as_ref().map(|r|format!("{}\n{} · {}",device.name,r.source.label(),reading_age(r))).unwrap_or_else(||format!("{}\n正在讀取電量",device.name))
            };
            let tile_top=ring_y-r-6.0;
            let tile_bottom=name_y+8.0;
            let hit=c.hit(x,tile_top,col_w,tile_bottom-tile_top,("wireless-device",&device.id)).on_hover_text(details);
            // 用「指標在格子裡」而不是 hovered()：滑到右上角移除鈕時，格子本身就不再是 hovered，
            // 會讓移除鈕一閃一閃點不到。
            let hover=hit.contains_pointer();
            let enter=self.wireless_enter(index);let fx=self.wireless_fx.get(&device.id).cloned();
            let cc=if device.connected {c.clone()} else {c.faded(0.4)};
            ring(&cc,cx,ring_y,&RingSpec{r,w,icon,live:true,enter,hover,linked},device,fx.as_ref(),self.t);
            let rise=(1.0-anim::ease_out_cubic(anim::clamp01((enter-0.25)/0.55)))*6.0;
            let tc=cc.faded(anim::clamp01((enter-0.25)/0.55));
            reading(&tc,cx,pct_y+rise,pct,device,fx.as_ref(),self.t,true,enter,true,linked);
            let label=tc.fit(&device.name,name,W::Regular,col_w-2.0);
            tc.centered_text(cx,name_y+rise,&label,name,W::Regular,if hover{theme::WHITE}else{theme::DIM},H::Center);
            // 滑過才出現的移除鈕：從清單拿掉，設定頁可恢復。
            if hover {
                let (bx,by)=(x+col_w-7.0,tile_top+7.0);
                c.circle(bx,by,6.5,Color32::from_black_alpha(170));
                let d=2.1;
                c.seg((bx-d,by-d),(bx+d,by+d),1.3,theme::WHITE);
                c.seg((bx-d,by+d),(bx+d,by-d),1.3,theme::WHITE);
                if c.hit(bx-8.0,by-8.0,16.0,16.0,("wireless-hide",&device.id))
                    .on_hover_text("從清單移除這台裝置（設定 → 無線裝置可恢復）").clicked() {
                    self.hide_wireless(&device.id);
                }
            }
            if hit.clicked() && !self.settings.bluetooth_hidden.iter().any(|h|h==&device.id) {self.wireless_focus=Some(device.id.clone());}
        }
        if pages>1 {
            c.text(322.0,178.0,&format!("{} / {pages}",self.wireless_offset+1),9.5,W::Regular,theme::GRAY,H::Center);
            for (x,next,text) in [(296.0,false,"‹"),(348.0,true,"›")] {
                c.text(x,179.0,text,15.0,W::Semibold,theme::WHITE,H::Center);
                if c.hit(x-12.0,165.0,24.0,20.0,("wireless-page",next)).clicked(){self.wireless_offset=(self.wireless_offset+if next{1}else{pages-1})%pages;}
            }
        }
    }
    /// 詳情：環、名稱、讀數與總覽同一順序，只是放大。有返回入口時標題前帶“‹”。
    pub(crate) fn wireless_detail(&mut self,c:&Card,device:&Device,back:bool) {
        if back {
            let wa=c.text(15.0,25.0,"‹ 無線",crate::theme::size::TITLE,W::Bold,theme::WHITE,H::Left);
            c.text(15.0+wa+1.5,25.0,"裝置",crate::theme::size::TITLE,W::Bold,theme::CYAN,H::Left);
            let title_back=c.hit(6.0,4.0,wa+46.0,30.0,"wireless-back");
            let detail_back=c.hit(36.0,46.0,346.0,100.0,"wireless-detail-back")
                .on_hover_cursor(eframe::egui::CursorIcon::PointingHand);
            if title_back.clicked()||detail_back.clicked(){self.wireless_focus=None;}
        }
        let fx=self.wireless_fx.get(&device.id).cloned();let enter=self.wireless_enter(0);
        let parts=device.airpods.as_ref().filter(|parts|device.connected&&parts.headset.is_none());
        let linked=self.wireless_linked(device)||(parts.is_some()&&device.battery.is_none());
        ring(c,112.0,100.0,&RingSpec{r:50.0,w:6.0,icon:38.0,live:true,enter,hover:false,linked},device,fx.as_ref(),self.t);
        let x=190.0;
        c.centered_text(x,66.0,&c.fit(&device.name,15.0,W::Bold,190.0),15.0,W::Bold,theme::WHITE,H::Left);
        if device.kind==DeviceKind::Receiver24G&&device.reading.is_none() {
            reading(c,x,101.0,26.0,device,None,self.t,true,1.0,false,true);
            c.text(x,140.0,RECEIVER_NOTE,10.5,W::Regular,theme::DIM,H::Left);
            return;
        }
        let mut mx=x;
        let detail_reading=if let Some(parts)=parts {
            let now=Instant::now();
            let mut latest:Option<&BatteryReading>=None;
            for (i,(label,reading)) in [("左耳",&parts.left),("右耳",&parts.right),("充電盒",&parts.case)].into_iter().enumerate() {
                let left=x+i as f32*67.0;
                c.centered_text(left,88.0,label,10.5,W::Regular,theme::DIM,H::Left);
                let Some(reading)=reading.as_ref().filter(|r|now.saturating_duration_since(r.observed)<=crate::bt::FRESH_FOR) else {
                    // 現值過期仍保留最後一次讀數，讓使用者知道大約剩多少，而不是一片空白。
                    match reading.as_ref() {
                        Some(old)=>c.centered_text(left,111.0,&format!("上次 {}%",old.percent),11.5,W::Semibold,theme::DIM,H::Left),
                        None=>c.centered_text(left,111.0,"未讀到",12.0,W::Semibold,theme::DIM,H::Left),
                    }
                    continue;
                };
                if latest.is_none_or(|previous|reading.observed>previous.observed) {latest=Some(reading);}
                let col=level_color(reading.percent);
                let pct=battery_percent(reading.percent,Some(reading));
                let text_x=if reading.charging==Some(true) {bolt(c,left+3.0,111.0,10.0,col);left+8.0} else {left};
                c.centered_text(text_x,111.0,&pct,14.0,W::Bold,col,H::Left);
            }
            latest
        } else {
            reading(c,x,101.0,if linked {26.0} else {34.0},device,fx.as_ref(),self.t,true,enter,false,linked);
            match charge_state(device,fx.as_ref()) {
                Some(true)=>{mx+=c.text(mx,140.0,"充電中",10.5,W::Semibold,color(device,fx.as_ref()),H::Left)+10.0;}
                None if device.reading.is_some()&&!stale(device)=>{
                    c.text(x,126.0,"充電狀態未知",10.5,W::Regular,theme::DIM,H::Left);
                }
                _=>{}
            }
            device.reading.as_ref()
        };
        let source=detail_reading.map_or(if linked {unavailable_note(device)} else {"正在讀取電量"},|r|r.source.label());
        mx+=c.text(mx,140.0,source,10.5,W::Regular,theme::DIM,H::Left)+10.0;
        if let Some(reading)=detail_reading {c.text(mx,140.0,&reading_age(reading),10.5,W::Regular,theme::DIM,H::Left);}
        let automatic=(!self.settings.bluetooth_resident_custom).then(||self.wireless_resident());
        let selected=automatic.as_ref().map_or_else(
            ||self.settings.bluetooth_pinned.contains(&device.id),
            |devices|devices.iter().any(|d|d.id==device.id),
        );
        let on=self.settings.show_bluetooth&&selected;
        let (tx,ty)=(x,158.0);
        c.fill(tx,ty-7.0,24.0,14.0,7.0,if on{theme::CYAN}else{theme::TRACK});
        c.circle(if on{tx+17.0}else{tx+7.0},ty,5.0,if on{Color32::BLACK}else{theme::DIM});
        c.centered_text(tx+31.0,ty,"常駐顯示",10.5,W::Regular,if on{theme::WHITE}else{theme::DIM},H::Left);
        let hint=match (on,automatic.is_some()) {
            (true,true)=>"取消這台裝置的常駐，保留其他常駐裝置",
            (true,false)=>"取消這台裝置的常駐",
            (false,_)=>"在收起的島上常駐顯示這台裝置",
        };
        if c.hit(tx-4.0,ty-11.0,92.0,22.0,("wireless-pin",&device.id)).on_hover_text(hint).clicked() {
            if let Some(devices)=automatic {
                self.settings.bluetooth_resident_custom=true;
                self.settings.bluetooth_pinned.clear();
                if on {
                    self.settings.bluetooth_pinned.extend(devices.into_iter().map(|d|d.id));
                }
            }
            if on {
                self.settings.bluetooth_pinned.retain(|id|id!=&device.id);
            } else {
                self.settings.show_bluetooth=true;
                if !self.settings.bluetooth_pinned.contains(&device.id) {
                    self.settings.bluetooth_pinned.push(device.id.clone());
                }
            }
            self.settings.save();
        }
        // 移除：連著也拿掉，之後不再出現在無線頁；設定 → 無線裝置可恢復。
        let remove=c.hit(296.0,ty-11.0,52.0,22.0,("wireless-hide",&device.id))
            .on_hover_text("從清單移除這台裝置，需在無線設定恢復");
        let remove_hover=remove.hovered();
        c.centered_text(303.0,ty,"移除",10.5,W::Regular,if remove_hover{theme::WHITE}else{theme::DIM},H::Left);
        if remove.clicked() {self.hide_wireless(&device.id);}
    }
}

impl App {
    /// 無線裝置設定中的常駐樣式與裝置選擇。
    pub(crate) fn wireless_resident_settings(&mut self,ui:&mut eframe::egui::Ui) {
        use crate::extras::{settings_control_row_right,settings_segmented,settings_hint};
        let mut style=self.settings.bluetooth_resident_style;
        settings_control_row_right(ui,"常駐樣式",|ui|{settings_segmented(ui,&mut style,&[(0,"環 + 數字"),(1,"只顯示環")],76.0);});
        self.settings.bluetooth_resident_style=style;
        settings_hint(ui,if style==0 {"顯示電量環和百分比"} else {"電量偏低或充電時顯示百分比"});
        ui.separator();
        let mut custom=self.settings.bluetooth_resident_custom;
        settings_control_row_right(ui,"常駐裝置",|ui|{settings_segmented(ui,&mut custom,&[(false,"自動"),(true,"自定義")],62.0);});
        self.settings.bluetooth_resident_custom=custom;
        settings_hint(ui,if custom {"優先顯示所選裝置中電量較低的裝置"} else {"自動挑電量最低的裝置常駐"});
        if custom {
            let mut devices=self.wireless_devices.iter().filter(|d|wireless_resident_eligible(d)).peekable();
            if devices.peek().is_none() {settings_hint(ui,"連線藍牙裝置後可以在這裡勾選");}
            for device in devices {
                let mut on=self.settings.bluetooth_pinned.contains(&device.id);
                let label=format!("{} · {}",device.name,battery_label(device));
                if ui.checkbox(&mut on,label).changed() {
                    if on {self.settings.bluetooth_pinned.push(device.id.clone());} else {self.settings.bluetooth_pinned.retain(|id|id!=&device.id);}
                }
            }
        }
        ui.separator();
        let mut offline=self.settings.bluetooth_show_offline as u8;
        settings_control_row_right(ui,"離線裝置",|ui|{settings_segmented(ui,&mut offline,&[(0,"自動消失"),(1,"保留顯示")],92.0);});
        self.settings.bluetooth_show_offline=offline==1;
        settings_hint(ui,if self.settings.bluetooth_show_offline {"斷線的裝置留在清單，方便看最後一次讀到的電量"} else {"裝置斷線後直接從無線頁消失"});
        let hidden=self.settings.bluetooth_hidden.len();
        settings_control_row_right(ui,"已移除的裝置",|ui|{
            ui.label(format!("{hidden} 台"));
            if hidden>0 && ui.button("全部恢復").clicked() {
                self.settings.bluetooth_hidden.clear();
                self.settings.save();
            }
        });
        settings_hint(ui,"在無線頁滑過裝置按右上角 ×，或進詳情按「移除」，就會收到這裡");
    }
}
