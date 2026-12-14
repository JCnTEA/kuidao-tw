//! 插件開發者工具中的模板、校驗與指南。

use super::{market, option_card, settings_control_row, settings_hint};
use eframe::egui;
use std::path::PathBuf;

pub(super) const GUIDE: &str =
    "https://github.com/Renly1994/xiaotang-daozai-plugins/blob/main/docs/author-submission.md";

#[derive(Clone, Default)]
pub(super) struct AuthorTools {
    draft: Option<TemplateDraft>,
    notice: Option<Notice>,
}

#[derive(Clone, Default)]
struct TemplateDraft {
    id: String,
    name: String,
    author: String,
}

#[derive(Clone)]
enum Notice {
    Created(PathBuf),
    Valid(String),
    Error(String),
}

pub(super) enum Action {
    Create,
    Validate,
}

impl AuthorTools {
    /// 直接進入「從模板創建」表單，教程裡的按鈕用。
    pub(super) fn template() -> Self {
        Self {
            draft: Some(TemplateDraft::default()),
            notice: None,
        }
    }

    /// 剛創建好的插件文件夾。
    pub(super) fn created_dir(&self) -> Option<&std::path::Path> {
        match self.notice.as_ref() {
            Some(Notice::Created(manifest)) => manifest.parent(),
            _ => None,
        }
    }

    pub(super) fn creating(&self) -> bool {
        self.draft.is_some()
    }

    pub(super) fn menu(
        &mut self,
        ui: &mut egui::Ui,
        watching: &mut bool,
        logs: &[String],
    ) -> Option<Action> {
        if option_card(
            ui,
            "從模板建立",
            "生成可編輯的發薪倒數計時插件、封面和許可證",
            false,
        ) {
            self.draft = Some(TemplateDraft::default());
            self.notice = None;
            ui.ctx().request_repaint();
        }
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("本地校驗")
                .on_hover_text("選擇 plugin.json，檢查清單、入口和封面並試跑卡片")
                .clicked()
            {
                action = Some(Action::Validate);
            }
            if ui.link("投稿指南").clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(GUIDE));
            }
        });
        ui.checkbox(watching, "監視文件變化");
        ui.collapsing("腳本日誌", |ui| {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(500));
            if logs.is_empty() {
                settings_hint(ui, "本地插件運行後，日誌顯示在這裡。");
            }
            egui::ScrollArea::vertical()
                .max_height(145.0)
                .show(ui, |ui| {
                    for line in logs {
                        ui.label(line);
                    }
                });
        });
        self.show_notice(ui);
        action
    }

    pub(super) fn form(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let draft = self.draft.as_mut()?;
        for (label, value, hint, limit) in [
            ("插件 ID", &mut draft.id, "例如 xiaoming.payday", 64),
            ("插件名稱", &mut draft.name, "例如 我的發薪倒數計時", 80),
            ("作者名稱", &mut draft.author, "你的名字或暱稱", 80),
        ] {
            settings_control_row(ui, label, 90.0, |ui| {
                ui.add_sized(
                    [ui.available_width(), 26.0],
                    egui::TextEdit::singleline(value)
                        .hint_text(hint)
                        .char_limit(limit),
                )
            });
        }
        let ready = [&draft.id, &draft.name, &draft.author]
            .iter()
            .all(|value| !value.trim().is_empty());
        self.show_notice(ui);
        let (back, create) = ui
            .horizontal_wrapped(|ui| {
                let back = ui.button("返回").clicked();
                let create = ui
                    .add_enabled(ready, egui::Button::new("選擇位置並建立…"))
                    .clicked();
                (back, create)
            })
            .inner;
        if back {
            self.draft = None;
            self.notice = None;
            ui.ctx().request_repaint();
        }
        create.then_some(Action::Create)
    }

    pub(super) fn run(&mut self, action: Action) {
        match action {
            Action::Create => {
                let Some(draft) = self.draft.as_ref() else {
                    return;
                };
                if !super::super::valid_id(draft.id.trim()) {
                    self.notice = Some(Notice::Error(
                        "請輸入有效的插件 ID，例如 xiaoming.payday".into(),
                    ));
                    return;
                }
                match crate::system::pick_folder_for("選擇插件模板的儲存位置") {
                    Ok(Some(parent)) => match market::create_template(
                        &parent,
                        draft.id.trim(),
                        draft.name.trim(),
                        draft.author.trim(),
                    ) {
                        Ok(manifest) => {
                            self.draft = None;
                            self.notice = Some(Notice::Created(manifest));
                        }
                        Err(error) => self.notice = Some(Notice::Error(error.to_string())),
                    },
                    Ok(None) => {}
                    Err(error) => self.notice = Some(Notice::Error(error.to_string())),
                }
            }
            Action::Validate => {
                match crate::system::pick_files_for("選擇要校驗的 plugin.json", false) {
                    Ok(files) => {
                        if let Some(path) = files.first() {
                            self.notice = Some(match market::validate_project(path) {
                                Ok(message) => Notice::Valid(message),
                                Err(error) => Notice::Error(format!("校驗失敗：{error}")),
                            });
                        }
                    }
                    Err(error) => self.notice = Some(Notice::Error(error.to_string())),
                }
            }
        }
    }

    fn show_notice(&mut self, ui: &mut egui::Ui) {
        match self.notice.as_ref() {
            Some(Notice::Created(manifest)) => {
                ui.label("已建立插件模板");
                settings_hint(ui, &manifest.display().to_string());
                if let Some(directory) = manifest.parent() {
                    if ui.button("打開目錄").clicked() {
                        let mut explorer = std::process::Command::new("explorer.exe");
                        explorer.arg(directory);
                        if let Err(error) = crate::child_process::spawn(&mut explorer) {
                            self.notice = Some(Notice::Error(format!("無法打開目錄：{error}")));
                        }
                    }
                }
            }
            Some(Notice::Valid(message)) => {
                ui.label(message);
            }
            Some(Notice::Error(message)) => {
                ui.colored_label(ui.visuals().error_fg_color, message);
            }
            None => {}
        }
    }
}
