//! 本機歌詞庫管理視窗：搜尋歌手或歌名、逐首刪除。
//! 刪掉之後，下次播到同一首歌就會重新上網抓，不用清整個資料夾。

use eframe::egui;

use crate::lyrics_library::{self, Entry};

/// 視窗狀態；跟著 App 存活，關掉再開會重新讀一次清單。
#[derive(Default)]
pub(crate) struct LibraryWindow {
    open: bool,
    query: String,
    entries: Vec<Entry>,
    loaded: bool,
    /// 剛刪掉哪一首，顯示在標題下方，讓使用者知道真的刪了。
    notice: Option<String>,
}

impl LibraryWindow {
    pub(crate) fn open(&mut self) {
        self.open = true;
        self.loaded = false;
        self.notice = None;
    }

    pub(crate) fn show(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        if !self.loaded {
            self.entries = lyrics_library::entries();
            self.loaded = true;
        }
        let palette = crate::settings_theme::color(
            ctx,
            egui::Color32::from_gray(235),
            egui::Color32::from_gray(30),
        );
        let mut close = false;
        egui::Modal::new(egui::Id::new("lyrics-library"))
            .frame(crate::extras::settings_modal_frame(ctx))
            .backdrop_color(egui::Color32::from_black_alpha(110))
            .show(ctx, |ui| {
                ui.visuals_mut().override_text_color = Some(palette);
                ui.set_width(540.0);
                if crate::extras::settings_modal_title(ui, "本機歌詞庫") {
                    close = true;
                }
                let bytes: u64 = self.entries.iter().map(|entry| entry.bytes).sum();
                ui.label(
                    egui::RichText::new(format!(
                        "已存 {} 首（{} KB）。刪掉哪一首，下次播到它就會重新上網抓。",
                        self.entries.len(),
                        bytes.saturating_div(1024)
                    ))
                    .size(12.0)
                    .weak(),
                );
                ui.add_space(10.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text("搜尋歌手或歌名")
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(8.0);
                if let Some(notice) = &self.notice {
                    ui.label(egui::RichText::new(notice).size(12.0).weak());
                    ui.add_space(4.0);
                }
                let height = (ctx.screen_rect().height() - 300.0).clamp(120.0, 360.0);
                let mut remove: Option<usize> = None;
                egui::ScrollArea::vertical()
                    .id_salt("lyrics-library-list")
                    .max_height(height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let rows: Vec<usize> = self
                            .entries
                            .iter()
                            .enumerate()
                            .filter(|(_, entry)| entry.matches(&self.query))
                            .map(|(index, _)| index)
                            .collect();
                        if rows.is_empty() {
                            ui.add_space(12.0);
                            ui.label(
                                egui::RichText::new(if self.entries.is_empty() {
                                    "還沒存過歌詞，播放幾首歌之後就會自己長出來。"
                                } else {
                                    "找不到符合的歌手或歌名。"
                                })
                                .size(12.0)
                                .weak(),
                            );
                            return;
                        }
                        for index in rows {
                            let entry = &self.entries[index];
                            ui.add_space(2.0);
                            ui.horizontal(|ui| {
                                let meta_width = ui.available_width() - 56.0;
                                ui.vertical(|ui| {
                                    ui.set_width(meta_width.max(80.0));
                                    ui.label(
                                        egui::RichText::new(&entry.title)
                                            .size(13.0)
                                            .strong(),
                                    );
                                    let mut meta = format!(
                                        "{} · {} 行 · {} KB",
                                        if entry.artist.is_empty() {
                                            "未知歌手"
                                        } else {
                                            entry.artist.as_str()
                                        },
                                        entry.lines,
                                        entry.bytes.saturating_div(1024).max(1)
                                    );
                                    if !entry.source.is_empty() {
                                        meta.push_str(" · ");
                                        meta.push_str(&entry.source);
                                    }
                                    if !entry.synced {
                                        meta.push_str(" · 無時間軸");
                                    }
                                    ui.label(egui::RichText::new(meta).size(11.0).weak());
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.button("刪除").on_hover_text("明年再播這首就重新抓").clicked() {
                                            remove = Some(index);
                                        }
                                    },
                                );
                            });
                            ui.separator();
                        }
                    });
                if let Some(index) = remove {
                    let entry = self.entries[index].clone();
                    if lyrics_library::remove(&entry.title, &entry.artist) {
                        self.entries.remove(index);
                        self.notice = Some(format!(
                            "已刪除「{}」，下次播放會重新抓取。",
                            entry.title
                        ));
                    } else {
                        self.notice = Some(format!("刪不掉「{}」，檔案可能被其他程式佔用。", entry.title));
                    }
                }
            });
        if close {
            self.open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_matches_artist_or_title_and_covers_everything_when_empty() {
        let entry = Entry {
            title: "晴天".into(),
            artist: "周杰倫".into(),
            source: "lrclib".into(),
            synced: true,
            lines: 40,
            bytes: 2048,
            saved: 0,
        };
        assert!(entry.matches(""));
        assert!(entry.matches("周杰"));
        assert!(entry.matches("晴"));
        assert!(!entry.matches("陳華"));
    }
}
