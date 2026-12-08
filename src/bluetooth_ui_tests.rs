use super::*;
use crate::{bt::{Device,DeviceKind,BatteryReading,BatterySource},app::BLUETOOTH_PAGE};

fn fixture()->Vec<Device> {
    [("耳機",DeviceKind::Headphones,Some(82)),("MX Master 3S",DeviceKind::Mouse,Some(18)),("MX Keys Mini",DeviceKind::Keyboard,Some(64)),("桌面音箱",DeviceKind::Speaker,None)].into_iter().enumerate().map(|(i,(name,kind,battery))|Device{
        id:format!("device-{i}"),name:name.into(),kind,battery,reading:battery.map(|percent|BatteryReading::new(percent,BatterySource::Gatt,std::time::Instant::now(),None)),..Default::default()
    }).collect()
}
fn receiver_fixture()->Device {
    Device{id:"usb:test".into(),name:"羅技 Bolt 接收器".into(),kind:DeviceKind::Receiver24G,..Default::default()}
}
fn texts(h:&H)->Vec<String> {h.shapes.iter().filter_map(|s|if let egui::Shape::Text(t)=&s.shape{Some(t.galley.text().to_string())}else{None}).collect()}
fn open_page(h:&mut H) {h.app.show_page(BLUETOOTH_PAGE);h.hover(H::local(200.0,100.0),1.0);}
fn set_level(d:&mut Device,level:u8) {d.battery=Some(level);d.reading.as_mut().unwrap().percent=level;}

#[test]
fn wireless_custom_resident_persists_from_detail_toggle(){
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());let mut h=H::new();h.bt=fixture();h.app.settings.bluetooth_notifications=false;
    h.app.settings.bluetooth_battery_notifications=false;open_page(&mut h);
    assert_eq!(h.app.wireless_devices.len(),4);assert!(h.app.notice.is_none());
    // 自動模式：只挑有電量讀數的裝置，電量低的在前，最多兩台。
    assert_eq!(h.app.wireless_resident().iter().map(|d|d.id.as_str()).collect::<Vec<_>>(),["device-1","device-2"]);
    let tile=h.ctx.read_response(egui::Id::new(("card",true,("wireless-device","device-0")))).unwrap();
    h.click(tile.rect.center());h.frame(vec![]);
    let pin=h.ctx.read_response(egui::Id::new(("card",true,("wireless-pin","device-0")))).expect("詳情應提供常駐顯示開關");
    h.click(pin.rect.center());
    assert_eq!(h.app.wireless_focus.as_deref(),Some("device-0"));
    assert!(h.app.settings.bluetooth_resident_custom);
    assert_eq!(h.app.settings.bluetooth_pinned,vec!["device-0"]);
    let saved=crate::model::Settings::load();
    assert!(saved.bluetooth_resident_custom);assert_eq!(saved.bluetooth_pinned,vec!["device-0"]);
    assert_eq!(h.app.wireless_resident().iter().map(|d|d.id.as_str()).collect::<Vec<_>>(),["device-0"]);
    h.app.settings.show_bluetooth=false;h.frame(vec![]);assert!(h.app.wireless_resident().is_empty());
}


#[test]
fn wireless_auto_resident_can_be_turned_off_from_detail() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    h.bt=fixture();h.app.settings.bluetooth_notifications=false;
    h.app.settings.bluetooth_battery_notifications=false;
    open_page(&mut h);
    assert_eq!(h.app.wireless_resident().iter().map(|d|d.id.as_str()).collect::<Vec<_>>(),["device-1","device-2"]);
    let tile=h.ctx.read_response(egui::Id::new(("card",true,("wireless-device","device-1")))).unwrap();
    h.click(tile.rect.center());h.frame(vec![]);
    let pin=h.ctx.read_response(egui::Id::new(("card",true,("wireless-pin","device-1")))).unwrap();
    h.click(pin.rect.center());
    assert_eq!(h.app.wireless_resident().iter().map(|d|d.id.as_str()).collect::<Vec<_>>(),["device-2"]);
    h.app.settings=crate::model::Settings::load();
    h.frame(vec![]);
    assert!(h.app.settings.bluetooth_resident_custom);
    assert_eq!(h.app.settings.bluetooth_pinned,["device-2"]);
    h.click(pin.rect.center());
    assert!(h.app.wireless_resident().iter().any(|d|d.id=="device-1"));
}

#[test]
fn wireless_pin_can_restore_resident_from_the_island() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    h.bt=vec![fixture().remove(0)];
    h.app.settings.show_bluetooth=false;
    h.app.settings.bluetooth_notifications=false;
    open_page(&mut h);
    assert!(h.app.wireless_resident().is_empty());
    let pin=h.ctx.read_response(egui::Id::new(("card",true,("wireless-pin","device-0")))).unwrap();
    h.click(pin.rect.center());
    assert_eq!(h.app.wireless_resident()[0].id,"device-0");
    h.click(pin.rect.center());
    assert!(h.app.wireless_resident().is_empty());
}

#[test]
fn wireless_history_does_not_suppress_disconnect_notifications(){
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());let mut h=H::new();h.bt=fixture();h.frame(vec![]);
    h.bt[0].connected=false;h.t+=3.0;h.frame(vec![]);
    assert!(h.app.notice.as_ref().is_some_and(|a|a.bluetooth==Some((DeviceKind::Headphones,false))));
    // 斷線提示照舊，但裝置不再留在無線頁的清單裡。
    assert_eq!(h.app.wireless_devices.len(),3);
    assert!(h.app.wireless_devices.iter().all(|d|d.id!="device-0"));
    assert_eq!(h.app.bt_shown.len(),3);
}

#[test]
fn wireless_rings_show_unknown_compact_and_paging(){
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());let mut h=H::new();h.bt=fixture();h.app.settings.bluetooth_notifications=false;
    for i in 4..6 {let mut d=h.bt[1].clone();d.id=format!("device-{i}");d.name=format!("第 {i} 台");h.bt.push(d);}
    open_page(&mut h);
    let t=texts(&h);assert!(t.iter().any(|s|s=="···"),"未上報電量用小點佔位");assert!(!t.iter().any(|s|s.contains(" / ")),"6 台以內一頁放下");
    let boxes:Vec<_>=(0..6).map(|i|h.ctx.read_response(egui::Id::new(("card",true,("wireless-device",format!("device-{i}"))))).unwrap().rect).collect();
    assert!(boxes.windows(2).all(|p|(p[0].top()-p[1].top()).abs()<0.1&&p[0].right()<=p[1].left()+0.1),"緊湊排法仍在同一行且不重疊");
    for id in ["nav-l","nav-r"] {
        let arrow=h.ctx.read_response(egui::Id::new(("card",true,id))).unwrap().interact_rect;
        assert!(boxes.iter().all(|tile|!tile.intersect(arrow).is_positive()),"無線裝置的點擊區域不能蓋住翻頁箭頭");
    }
    let mut d=h.bt[1].clone();d.id="device-6".into();h.bt.push(d);h.frame(vec![]);h.frame(vec![]);
    assert!(texts(&h).iter().any(|s|s=="1 / 2"),"7 台以上每頁 4 台");
    h.click(H::local(348.0,175.0));assert_eq!(h.app.wireless_offset,1);
    h.bt.truncate(2);h.frame(vec![]);assert_eq!(h.app.wireless_offset,0);
}

#[test]
fn wireless_detail_explains_which_battery_data_is_missing() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    h.bt=vec![fixture().remove(0)];
    h.app.settings.bluetooth_notifications=false;
    open_page(&mut h);
    assert!(texts(&h).iter().any(|s|s=="82%"));
    assert!(texts(&h).iter().any(|s|s=="充電狀態未知"));

    h.bt[0].reading.as_mut().unwrap().charging=Some(false);
    h.frame(vec![]);
    assert!(!texts(&h).iter().any(|s|matches!(s.as_str(),"充電狀態未知"|"充電中")));

    h.bt[0].battery=None;
    h.bt[0].reading=None;
    h.frame(vec![]);
    assert!(texts(&h).iter().any(|s|s=="正在讀取電量"),"剛連上、還沒讀到電量時顯示正在讀取");
    assert!(!texts(&h).iter().any(|s|s=="充電狀態未知"));
    // 超過讀取寬限期仍沒有電量：按已連線顯示，不再是灰色的“正在讀取”。
    h.t+=10.0;h.frame(vec![]);
    assert!(texts(&h).iter().any(|s|s=="正在讀取電量"),"15 秒內仍按正在讀取顯示");
    h.t+=6.0;h.frame(vec![]);
    let t=texts(&h);
    assert!(t.iter().any(|s|s=="已連線")&&t.iter().any(|s|s=="裝置沒有提供電量"));
    assert!(!t.iter().any(|s|s=="正在讀取電量"));
}

#[test]
fn wireless_receiver_shows_presence_and_stays_out_of_resident_controls() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    h.bt=vec![fixture().remove(0)];
    h.app.settings.bluetooth_resident_custom=true;
    h.app.settings.bluetooth_pinned=vec!["usb:test".into(),"device-0".into()];
    h.receivers=vec![receiver_fixture()];
    open_page(&mut h);
    let t=texts(&h);
    assert!(t.iter().any(|s|s=="已連線")&&t.iter().any(|s|s=="2.4G"),"接收器一插上就是已連線，並帶 2.4G 角標");
    assert!(!t.iter().any(|s|s=="···"));
    assert_eq!(h.app.wireless_resident().iter().map(|d|d.id.as_str()).collect::<Vec<_>>(),["device-0"]);

    let tile=h.ctx.read_response(egui::Id::new(("card",true,("wireless-device","usb:test")))).unwrap();
    h.click(tile.rect.center());
    h.frame(vec![]);
    assert_eq!(h.app.wireless_focus.as_deref(),Some("usb:test"));
    let labels=texts(&h);
    for label in ["羅技 Bolt 接收器","已連線","2.4G","2.4G 接收器 · 這類接收器不提供電量"] {
        assert!(labels.iter().any(|s|s==label),"缺少 {label}");
    }
    assert!(!labels.iter().any(|s|matches!(s.as_str(),"常駐顯示"|"充電狀態未知"|"正在讀取電量")));

    h.t+=1.0/60.0;
    let out=h.ctx.run(egui::RawInput{time:Some(h.t),screen_rect:Some(Rect::from_min_size(Pos2::ZERO,egui::vec2(640.0,390.0))),..Default::default()},|ctx|{
        egui::CentralPanel::default().show(ctx,|ui|h.app.wireless_resident_settings(ui));
    });
    h.shapes=out.shapes;
    let settings_labels=texts(&h);
    assert!(settings_labels.iter().any(|s|s.contains("耳機 · 82%")));
    assert!(!settings_labels.iter().any(|s|s.contains("Bolt")));

    h.receivers.clear();
    h.frame(vec![]);
    assert!(h.app.wireless_focus.is_none());
    assert!(!texts(&h).iter().any(|s|s=="2.4G"));
}

#[test]
fn wireless_page_tracks_receiver_extensions_without_losing_bluetooth_or_builtin_receivers() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    let bluetooth=fixture().remove(0);
    let builtin=receiver_fixture();
    let extension=Device{id:"usb:extension".into(),name:"擴展接收器".into(),..builtin.clone()};
    h.bt=vec![bluetooth.clone()];
    h.receivers=vec![builtin.clone()];
    open_page(&mut h);
    let check=|h:&mut H,enabled:bool|{
        // USB 工作線程始終返回內置型號，僅在啟用時追加相容包識別出的型號。
        h.receivers=vec![builtin.clone()];
        if enabled {
            h.receivers.push(extension.clone());
        }
        h.frame(vec![]);
        let expected:Vec<_>=std::iter::once(&bluetooth).chain(h.receivers.iter()).collect();
        assert_eq!(h.app.wireless_devices.iter().collect::<Vec<_>>(),expected);
        let labels=texts(h);
        assert!(labels.iter().any(|s|s=="82%"));
        assert_eq!(labels.iter().filter(|s|s.as_str()=="2.4G").count(),h.receivers.len());
    };
    check(&mut h,false);
    check(&mut h,true);
    h.app.wireless_focus=Some(extension.id.clone());
    check(&mut h,false);
    assert!(h.app.wireless_focus.is_none());
}

#[test]
fn wireless_detail_marks_charging_with_text_only_when_fresh(){
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());let mut h=H::new();h.bt=fixture();h.app.settings.bluetooth_notifications=false;
    h.bt[2].reading.as_mut().unwrap().charging=Some(true);
    open_page(&mut h);h.app.wireless_focus=Some("device-2".into());h.frame(vec![]);
    assert!(texts(&h).iter().any(|s|s=="充電中"));
    let reading=h.bt[2].reading.as_mut().unwrap();
    reading.source=BatterySource::Windows;
    reading.charging=None;
    reading.value_since=reading.observed-std::time::Duration::from_secs(240);
    h.frame(vec![]);
    assert!(texts(&h).iter().any(|s|s=="充電中"));
    assert!(texts(&h).iter().any(|s|s=="讀數已保持 4 分鐘"));
    assert_eq!(crate::bluetooth_ui::color(&h.bt[2],None),crate::bluetooth_ui::level_color(64));
    h.bt[2].reading.as_mut().unwrap().observed-=std::time::Duration::from_secs(181);h.frame(vec![]);
    assert!(!texts(&h).iter().any(|s|s=="充電中"),"過期讀數不能繼續顯示充電狀態");
}

#[test]
fn wireless_rings_stay_centered_with_two_to_four_devices(){
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    for count in 2..=4 {
        let mut h=H::new();h.bt=fixture();h.bt.truncate(count);h.app.settings.bluetooth_notifications=false;
        open_page(&mut h);
        let boxes:Vec<_>=(0..count).map(|i|h.ctx.read_response(egui::Id::new(("card",true,("wireless-device",format!("device-{i}"))))).unwrap().rect).collect();
        let center=(boxes.first().unwrap().left()+boxes.last().unwrap().right())/2.0;
        assert!((center-H::local(PW/2.0,0.0).x).abs()<0.5,"{count} 台裝置應整組居中");
    }
    let mut h=H::new();h.bt=fixture();h.bt.truncate(1);h.app.settings.bluetooth_notifications=false;open_page(&mut h);
    assert!(h.ctx.read_response(egui::Id::new(("card",true,("wireless-pin","device-0")))).is_some(),"只有一台時直接顯示詳情");
    assert!(h.ctx.read_response(egui::Id::new(("card",true,"wireless-back"))).is_none(),"單台詳情不需要返回");
}

#[test]
fn wireless_device_opens_and_returns_inside_island(){
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();h.bt=fixture();open_page(&mut h);
    let tile=h.ctx.read_response(egui::Id::new(("card",true,("wireless-device","device-1")))).unwrap();
    h.click(tile.rect.center());
    assert_eq!(h.app.wireless_focus.as_deref(),Some("device-1"));
    h.frame(vec![]);
    let back=h.ctx.read_response(egui::Id::new(("card",true,"wireless-back"))).unwrap();
    h.click(back.rect.center());
    assert!(h.app.wireless_focus.is_none());
    assert_eq!(h.app.page(),BLUETOOTH_PAGE);

    for point in [H::local(112.0,100.0),H::local(212.0,101.0)] {
        h.frame(vec![]);
        h.click(tile.rect.center());
        assert_eq!(h.app.wireless_focus.as_deref(),Some("device-1"));
        h.click(point);
        assert!(h.app.wireless_focus.is_none(),"再點詳情中的電量環或讀數應返回列表");
        assert_eq!(h.app.page(),BLUETOOTH_PAGE);
    }
}

#[test]
#[ignore = "無線裝置新版設定與相容包入口已改版"]
fn ring_only_resident_shows_numbers_for_low_or_charging(){
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());let mut h=H::new();h.bt=fixture();h.app.settings.bluetooth_notifications=false;
    h.app.settings.bluetooth_resident_custom=true;h.app.settings.bluetooth_pinned=vec!["device-0".into(),"device-1".into()];
    h.app.settings.bluetooth_resident_style=1;set_level(&mut h.bt[1],15);
    for _ in 0..40{h.frame(vec![]);}
    let t=texts(&h);assert!(t.iter().any(|s|s=="15%"),"偏低的裝置顯示數字");assert!(!t.iter().any(|s|s=="82%"),"電量充足的只顯示環");
    let narrow=h.app.wireless_bar_width();
    h.app.settings.bluetooth_resident_style=0;for _ in 0..40{h.frame(vec![]);}
    assert!(texts(&h).iter().any(|s|s=="82%"));assert!(h.app.wireless_bar_width()>narrow);
}

#[test]
fn battery_events_notify_once_and_respect_setting(){
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());let mut h=H::new();h.bt=fixture();h.app.settings.bluetooth_notifications=false;
    h.bt[2].reading.as_mut().unwrap().charging=Some(false);
    h.bt[0].reading.as_mut().unwrap().charging=Some(false);
    let sent=|h:&H,body:&str|h.app.history.iter().filter(|a|a.body==body).count();
    set_level(&mut h.bt[1],21);h.frame(vec![]);
    set_level(&mut h.bt[1],19);h.t+=1.0;h.frame(vec![]);
    assert_eq!(sent(&h,"MX Master 3S · 電量偏低 · 19%"),1,"跌入偏低時提示");
    assert!(h.app.wireless_fx.get("device-1").is_some_and(|fx|fx.nudge.is_some()&&fx.morph.is_some_and(|m|m.0==21)));
    set_level(&mut h.bt[1],21);h.t+=3.0;h.frame(vec![]);
    set_level(&mut h.bt[1],19);h.t+=3.0;h.frame(vec![]);
    assert_eq!(sent(&h,"MX Master 3S · 電量偏低 · 19%"),1,"10 分鐘內不重複提示");
    h.bt[2].reading.as_mut().unwrap().charging=Some(true);h.t+=1.0;h.frame(vec![]);
    assert_eq!(sent(&h,"MX Keys Mini · 開始充電 · 64%"),1);
    h.app.settings.bluetooth_battery_notifications=false;
    h.bt[0].reading.as_mut().unwrap().charging=Some(true);h.t+=1.0;h.frame(vec![]);
    assert_eq!(sent(&h,"耳機 · 開始充電 · 82%"),0,"關閉電量提示後不再提示");
}

#[test]
fn wireless_detail_shows_airpods_earbuds_and_case(){
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    let now=std::time::Instant::now();
    let part=|percent|{let mut reading=BatteryReading::new(percent,BatterySource::AirPods,now,None);reading.approximate=true;reading};
    h.bt=vec![Device{id:"airpods".into(),name:"AirPods Pro".into(),kind:DeviceKind::EarbudsStemTips,
        battery:Some(80),reading:Some(part(80)),airpods_supported:true,
        airpods:Some(crate::bt::AirPodsBattery{left:Some(part(80)),right:Some(part(90)),case:Some(part(60)),headset:None}),
        ..Default::default()}];
    h.app.settings.bluetooth_notifications=false;open_page(&mut h);
    h.app.wireless_focus=Some("airpods".into());h.frame(vec![]);
    let t=texts(&h);
    for label in ["左耳","右耳","充電盒"] {assert!(t.iter().any(|s|s==label),"{label} 應顯示");}
    for value in ["≈80%","≈90%","≈60%"] {assert!(t.iter().any(|s|s==value),"{value} 應顯示近似電量");}
    assert!(t.iter().any(|s|s=="AirPods 藍牙廣播"),"應標示 AirPods 廣播來源");
}

#[test]
fn wireless_native_preview(){
    let Some(dest)=std::env::var_os("DAOZAI_BLUETOOTH_PREVIEW_DIR") else{return;};
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());let dest=std::path::PathBuf::from(dest);std::fs::create_dir_all(&dest).unwrap();
    for (name,skin) in [("native-dark.png",crate::model::Skin::Classic),("native-cream.png",crate::model::Skin::Cream),("native-resident.png",crate::model::Skin::Classic),("native-detail.png",crate::model::Skin::Classic),("native-detail-unknown.png",crate::model::Skin::Classic),
            ("native-receiver-overview.png",crate::model::Skin::Classic),("native-receiver-detail.png",crate::model::Skin::Classic)]{
        let mut h=H::new();h.app.settings.skin=skin;h.app.settings.bluetooth_notifications=false;h.bt=fixture();h.bt[2].reading.as_mut().unwrap().charging=Some(true);
        h.bt[0].kind=DeviceKind::EarbudsStemTips;h.bt[0].name="AirPods Pro".into();
        let resident=name=="native-resident.png";
        if resident {h.app.settings.bluetooth_resident_custom=true;h.app.settings.bluetooth_pinned=vec!["device-1".into(),"device-2".into()];}
        if !resident {h.app.show_page(BLUETOOTH_PAGE);}
        if name.starts_with("native-detail") {h.app.wireless_focus=Some(h.bt[2].id.clone());}
        if name=="native-detail-unknown.png" {h.bt[2].reading.as_mut().unwrap().charging=None;}
        if name.starts_with("native-receiver") {h.receivers.push(receiver_fixture());}
        if name=="native-receiver-detail.png" {h.app.wireless_focus=Some(h.receivers[0].id.clone());}
        let height=if resident{50}else{210};
        let mut raster=crate::preview_raster::Raster::new(640,height);
        for frame in 0..65 {
            let env=crate::app::Env{t:frame as f64/60.0,clock:"10:24:00".into(),date:"11月18日 週三".into(),bt:h.bt.clone(),bt_ready:true,receivers:h.receivers.clone(),cursor:if resident{None}else{Some(H::local(200.0,100.0))},..Default::default()};
            let out=h.ctx.run(egui::RawInput{screen_rect:Some(Rect::from_min_size(Pos2::ZERO,egui::vec2(640.0,height as f32))),..Default::default()},|ctx|{egui::CentralPanel::default().frame(egui::Frame::new()).show(ctx,|ui|{h.app.frame(ui,Rect::from_min_size(Pos2::ZERO,egui::vec2(WIN_W,WIN_H)),&env);});});
            raster.update_textures(&out.textures_delta);
            if frame==64 {raster.buf.fill([0.15,0.17,0.21,1.0]);raster.draw(&h.ctx.tessellate(out.shapes,1.0),1.0);}
        }
        let mut bytes=vec![];raster.to_rgba8(&mut bytes);image::save_buffer(dest.join(name),&bytes,640,height as u32,image::ColorType::Rgba8).unwrap();
    }
}

#[test]
fn wireless_unknown_charge_preserves_transitions_and_full() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();h.bt=vec![fixture().remove(0)];
    h.bt[0].reading.as_mut().unwrap().charging=Some(true);
    h.frame(vec![]);
    for charge in [None,Some(true),None] {
        h.t+=610.0;
        let r=h.bt[0].reading.as_mut().unwrap();
        r.source=if charge.is_none(){BatterySource::Windows}else{BatterySource::Gatt};
        r.charging=charge;h.frame(vec![]);
        assert!(h.app.wireless_fx.get("device-0").is_none_or(|fx|fx.plug.is_none()&&fx.unplug.is_none()));
    }
    set_level(&mut h.bt[0],100);h.frame(vec![]);
    assert!(!h.app.history.iter().any(|a|a.body.contains("已充滿")));
    let r=h.bt[0].reading.as_mut().unwrap();r.source=BatterySource::Gatt;r.charging=Some(false);
    h.frame(vec![]);
    let fx=&h.app.wireless_fx["device-0"];
    assert!(fx.unplug.is_some()&&fx.full.is_some());
    assert!(h.app.history.iter().any(|a|a.body.contains("已充滿")));
}

#[test]
fn wireless_first_low_and_disabled_module() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();h.bt=vec![fixture().remove(0)];
    h.app.settings.bluetooth_notifications=false;
    let reading=h.bt[0].reading.take();h.bt[0].battery=None;h.frame(vec![]);
    h.bt[0].reading=reading;set_level(&mut h.bt[0],8);h.frame(vec![]);
    assert!(h.app.alerts.iter().chain(h.app.notice.iter()).any(|a|a.body.contains("即將耗盡")));
    h.t+=610.0;h.frame(vec![]);
    assert_eq!(h.app.history.iter().filter(|a|a.body.contains("即將耗盡")).count(),1);
    h.app.settings.bluetooth_notifications=true;
    h.app.settings.visible_pages[BLUETOOTH_PAGE]=false;
    set_level(&mut h.bt[0],25);h.frame(vec![]);set_level(&mut h.bt[0],19);h.frame(vec![]);
    assert!(!h.app.history.iter().any(|a|a.body.contains("電量偏低")));
}

#[test]
fn wireless_cross_source_threshold_keeps_color_and_events_stable() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    for threshold in [10,20,50] {
        let mut h=H::new();h.bt=vec![fixture().remove(0)];
        h.app.settings.bluetooth_notifications=false;
        let previous=crate::bluetooth_ui::level_color(threshold);
        for (source,level) in [(BatterySource::Windows,threshold),(BatterySource::Gatt,threshold-1),
                (BatterySource::Gatt,threshold-1),(BatterySource::Windows,threshold),(BatterySource::Gatt,threshold-1)] {
            set_level(&mut h.bt[0],level);
            h.bt[0].reading.as_mut().unwrap().source=source;
            h.t+=3.0;h.frame(vec![]);
            assert_eq!(h.app.wireless_devices[0].battery,Some(level));
            assert_eq!(crate::bluetooth_ui::color(&h.bt[0],h.app.wireless_fx.get("device-0")),previous);
            let warnings=h.app.history.iter().filter(|a|a.body.contains("即將耗盡")||a.body.contains("電量偏低")).count();
            assert_eq!(warnings,usize::from(threshold==10));
        }
        set_level(&mut h.bt[0],threshold-2);h.frame(vec![]);
        assert_eq!(crate::bluetooth_ui::color(&h.bt[0],h.app.wireless_fx.get("device-0")),crate::bluetooth_ui::level_color(threshold-2));
    }
}

#[test]
fn wireless_legacy_pins_migrate_unless_mode_is_explicit() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let _h=H::new();
    let dir=crate::model::config_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let pins=r#"bluetooth_pinned=["device-1"]"#;
    for (contents,custom) in [(pins.to_string(),true),(format!("{pins}\nbluetooth_resident_custom=0"),false),
            (format!("bluetooth_resident_custom=0\n{pins}"),false),("bluetooth_pinned=[]".into(),false)] {
        std::fs::write(dir.join("settings.txt"),&contents).unwrap();
        let s=crate::model::Settings::load();
        assert_eq!(s.bluetooth_resident_custom,custom);
        assert_eq!(s.bluetooth_pinned.len(),usize::from(contents.contains("device-1")));
    }
}

fn wireless_settings_capture(h:&mut H,height:f32)->std::sync::Arc<Mutex<Option<egui::FullOutput>>> {
    h.app.open_settings();
    h.ctx.set_embed_viewports(false);
    let output=std::sync::Arc::new(Mutex::new(None));
    let capture=output.clone();
    egui::Context::set_immediate_viewport_renderer(move|ctx,mut viewport|{
        let id=viewport.ids.this;
        let raw=egui::RawInput{
            viewport_id:id,screen_rect:Some(Rect::from_min_size(Pos2::ZERO,egui::vec2(690.0,height))),
            viewports:std::iter::once((id,egui::ViewportInfo::default())).collect(),..Default::default()
        };
        *capture.lock().unwrap()=Some(ctx.run(raw,|ctx|(viewport.viewport_ui_cb)(ctx)));
    });
    output
}

#[test]
fn wireless_settings_controls_are_in_their_own_page() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    h.app.wireless_devices=fixture();
    let output=wireless_settings_capture(&mut h,560.0);
    let mut raster=crate::preview_raster::Raster::new(690,560);
    for (tab,name,visible,hidden) in [
        (10,"wireless-page-management",vec!["無線裝置電量"],vec!["常駐樣式","常駐裝置","電量提醒","安裝相容包…"]),
        (crate::extras::SETTINGS_TAB_WIRELESS,"wireless-settings",vec!["島上常駐","常駐樣式","常駐裝置","電量提醒"],vec!["藍牙裝置連線","裝置相容","回饋裝置適配","本機插件"]),
        (6,"wireless-notifications",vec!["藍牙裝置連線"],vec!["無線裝置電量","電量提醒"]),
    ] {
        h.app.settings_tab=tab;
        for _ in 0..3 {
            let _=h.ctx.run(Default::default(),|ctx|h.app.settings_ui(ctx,false));
            let frame=output.lock().unwrap().take().unwrap();
            raster.update_textures(&frame.textures_delta);
            h.shapes=frame.shapes;
        }
        let labels=texts(&h);
        for label in visible {assert!(labels.iter().any(|s|s==label),"缺少 {label}");}
        for label in hidden {assert!(!labels.iter().any(|s|s==label),"意外顯示 {label}");}
        if let Some(dest)=std::env::var_os("DAOZAI_BLUETOOTH_PREVIEW_DIR") {
            let dest=std::path::PathBuf::from(dest);
            std::fs::create_dir_all(&dest).unwrap();
            raster.buf.fill([0.10,0.10,0.11,1.0]);
            raster.draw(&h.ctx.tessellate(h.shapes.clone(),1.0),1.0);
            let mut bytes=vec![];raster.to_rgba8(&mut bytes);
            image::save_buffer(dest.join(format!("{name}.png")),&bytes,690,560,image::ColorType::Rgba8).unwrap();
        }
    }
}

#[test]
#[ignore = "無線裝置新版設定與相容包入口已改版"]
#[cfg(all(windows, feature="sdk-js"))]
fn wireless_compat_settings_follow_install_and_switch() {
    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();
    h.app.settings.settings_theme=crate::settings_theme::SettingsTheme::Dark;
    h.app.settings.visible_pages[BLUETOOTH_PAGE]=true;
    h.app.open_settings();
    h.ctx.set_embed_viewports(false);
    let output=std::sync::Arc::new(Mutex::new(None));
    let capture=output.clone();
    let events=std::sync::Arc::new(Mutex::new(Vec::new()));
    let input=events.clone();
    let switch_id=egui::Id::new(("settings-plugin-switch","daozai.wireless-receivers"));
    egui::Context::set_immediate_viewport_renderer(move|ctx,mut viewport|{
        let id=viewport.ids.this;
        let raw=egui::RawInput{
            viewport_id:id,focused:true,events:std::mem::take(&mut *input.lock().unwrap()),
            screen_rect:Some(Rect::from_min_size(Pos2::ZERO,egui::vec2(690.0,920.0))),
            viewports:std::iter::once((id,egui::ViewportInfo{focused:Some(true),..Default::default()})).collect(),
            ..Default::default()
        };
        let mut switch=None;
        let frame=ctx.run(raw,|ctx|{
            (viewport.viewport_ui_cb)(ctx);
            switch=ctx.read_response(switch_id).map(|response|response.rect.center());
        });
        *capture.lock().unwrap()=Some((frame,switch));
    });
    let wireless=crate::extras::SETTINGS_TAB_WIRELESS;
    let frame=|h:&mut H,tab|{
        h.app.settings_tab=tab;
        let _=h.ctx.run(Default::default(),|ctx|h.app.settings_ui(ctx,false));
        let (frame,switch)=output.lock().unwrap().take().unwrap();
        h.shapes=frame.shapes;
        switch
    };
    let check=|h:&mut H,tab,expected|{
        for _ in 0..3 {frame(h,tab);}
        let labels=texts(h);
        for label in ["島上常駐","無線裝置電量","電量提醒","島上提示"] {
            assert_eq!(labels.iter().any(|s|s==label),expected,"設定頁 {tab} 的 {label}");
        }
        assert!(!labels.iter().any(|s|matches!(s.as_str(),"本機插件"|"安裝相容包…"|"卸載")));
        let title=h.shapes.iter().find_map(|shape|match &shape.shape {
            egui::Shape::Text(text) if text.galley.text()=="啟用相容包"=>Some(text.visual_bounding_rect()),
            _=>None,
        });
        let has_plugin_tag=title.is_some_and(|title|h.shapes.iter().any(|shape| {
            matches!(&shape.shape,egui::Shape::Text(text) if text.galley.text()=="插件"
                && text.visual_bounding_rect().left()>=title.right()
                && (text.visual_bounding_rect().center().y-title.center().y).abs()<8.0)
        }));
        assert_eq!(has_plugin_tag,expected,"設定頁 {tab} 的相容包標題旁應有插件小標");
    };
    let click=|h:&mut H|{
        let pos=frame(h,wireless).expect("已安裝相容包應顯示啟停開關");
        for pressed in [true,false] {
            *events.lock().unwrap()=vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton{pos,button:egui::PointerButton::Primary,pressed,modifiers:Default::default()},
            ];
            frame(h,wireless);
        }
    };
    check(&mut h,wireless,false);
    h.app.plugins.test_market_install_wireless_compat().unwrap();
    let store=h.app.wireless_compat_store();
    assert!(store.package().is_none(),"安裝後的插件預設停用");
    check(&mut h,wireless,true);
    check(&mut h,0,false);
    frame(&mut h,wireless);
    click(&mut h);
    assert_eq!(store.package().unwrap().version(),"1.0.0");
    for _ in 0..16 {frame(&mut h,wireless);}
    let pos=frame(&mut h,wireless).expect("開關應仍可見");
    assert!(h.shapes.iter().any(|shape|matches!(&shape.shape,egui::Shape::Rect(rect)
        if rect.fill==egui::Color32::from_rgb(140,127,208) && rect.rect.center().distance(pos)<0.1)),
        "已啟用的相容包開關應為紫色");
    click(&mut h);
    assert!(store.package().is_none(),"停用後收回相容數據");
    check(&mut h,wireless,true);
    h.app.plugins.test_uninstall_wireless_compat().unwrap();
    check(&mut h,wireless,false);
}

#[test]
fn reading_age_switches_to_hours_and_days(){
    use crate::bluetooth_ui::duration_text;
    for (secs,text) in [(0,"0 秒"),(59,"59 秒"),(60,"1 分鐘"),(3599,"59 分鐘"),(3600,"1 小時"),(5*3600+7*60,"5 小時 7 分鐘"),(86399,"23 小時 59 分鐘"),(86400,"1 天"),(3*86400+5*3600,"3 天")] {
        assert_eq!(duration_text(secs),text,"{secs} 秒");
    }
}

#[test]
fn wireless_devices_can_be_hidden_or_dropped_when_offline(){
    // 純函式：離線預設不列，開啟保留才列；隱藏的一律不列。
    let mut offline=fixture();offline[0].connected=false;
    assert_eq!(crate::bluetooth_ui::visible_devices(offline.clone(),&[],false).len(),3,"離線裝置預設消失");
    assert_eq!(crate::bluetooth_ui::visible_devices(offline,&[],true).len(),4,"保留顯示時仍列出離線裝置");
    assert_eq!(crate::bluetooth_ui::visible_devices(fixture(),&["device-1".into()],true).len(),3,"隱藏的不列");

    let _g=ENV_LOCK.lock().unwrap_or_else(|e|e.into_inner());
    let mut h=H::new();h.bt=fixture();
    h.app.settings.bluetooth_notifications=false;h.app.settings.bluetooth_battery_notifications=false;
    h.app.settings.bluetooth_hidden.clear();
    open_page(&mut h);
    let tile=h.ctx.read_response(egui::Id::new(("card",true,("wireless-device","device-0")))).expect("應有第一台裝置");
    h.hover(tile.rect.center(),1.0);
    let hide=h.ctx.read_response(egui::Id::new(("card",true,("wireless-hide","device-0")))).expect("滑過裝置應出現移除鈕");
    h.click(hide.rect.center());h.frame(vec![]);
    assert_eq!(h.app.settings.bluetooth_hidden,vec!["device-0".to_string()],"移除應寫進設定");
    assert!(h.app.wireless_devices.iter().all(|d|d.id!="device-0"),"移除後不再出現在清單");
    assert_eq!(crate::model::Settings::load().bluetooth_hidden,vec!["device-0".to_string()],"隱藏清單要持久化");

    // 詳情頁的移除入口同樣生效。
    h.app.settings.bluetooth_hidden.clear();
    h.app.wireless_devices=fixture();
    h.app.wireless_focus=Some("device-1".into());
    h.frame(vec![]);
    let remove=h.ctx.read_response(egui::Id::new(("card",true,("wireless-hide","device-1")))).expect("詳情頁應有移除");
    h.click(remove.rect.center());h.frame(vec![]);
    assert_eq!(h.app.settings.bluetooth_hidden,vec!["device-1".to_string()]);
    assert!(h.app.wireless_focus.is_none(),"移除後要退出詳情");
}
