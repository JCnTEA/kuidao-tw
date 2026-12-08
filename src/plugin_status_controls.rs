use std::collections::BTreeMap;

use eframe::egui;

use crate::{
    paint::{self, Card, H},
    plugin_status::{CanvasField, PluginStatus, StatusAction, StatusField, StatusItem, StatusLayout},
    theme::{self, size, W},
};

pub(super) const MAX_FIELDS: usize = 3;
pub(super) const ACTION_HEIGHT: f32 = 26.0;
const ACTION_HEIGHT_COMPACT: f32 = 22.0;
const ACTION_WIDTH_MAX: f32 = 98.0;
const ACTION_WIDTH_MAX_COMPACT: f32 = 88.0;
const FIELD_HEIGHT: f32 = 31.0;
const FIELD_HEIGHT_COMPACT: f32 = 26.0;
const FIELD_INPUT_HEIGHT: f32 = 24.0;
const FIELD_INPUT_HEIGHT_COMPACT: f32 = 20.0;
const FIELD_LABEL_WIDTH: f32 = 82.0;
const FIELD_LABEL_WIDTH_COMPACT: f32 = 62.0;
const MULTILINE_ROW_HEIGHT: f32 = 15.0;
pub(crate) const DEFAULT_FORM_HEIGHT: f32 = FIELD_HEIGHT * MAX_FIELDS as f32 + ACTION_HEIGHT;

/// 精簡密度只縮表單與按鈕，讀數與列表另有自己的尺寸。
pub(super) fn compact_layout(layout: Option<&StatusLayout>) -> bool {
    layout.is_some_and(|layout| layout.style.density == crate::plugin_status::StatusDensity::Compact)
}

pub(super) fn field_height(layout: Option<&StatusLayout>) -> f32 {
    if compact_layout(layout) { FIELD_HEIGHT_COMPACT } else { FIELD_HEIGHT }
}

fn field_input_height(layout: Option<&StatusLayout>) -> f32 {
    if compact_layout(layout) { FIELD_INPUT_HEIGHT_COMPACT } else { FIELD_INPUT_HEIGHT }
}

pub(super) fn action_height(layout: Option<&StatusLayout>) -> f32 {
    if compact_layout(layout) { ACTION_HEIGHT_COMPACT } else { ACTION_HEIGHT }
}

fn field_extra_height(field: &StatusField, text: &str) -> f32 {
    if !field.multiline {
        return 0.0;
    }
    // 狀態頁字段使用固定內容寬度，中文佔兩個半角字符的寬度。
    let rows: usize = text.split('\n').map(|line| {
        line.chars().map(|ch| if ch.is_ascii() { 1usize } else { 2 }).sum::<usize>()
            .div_ceil(36).max(1)
    }).sum();
    (rows.clamp(1, 6) - 1) as f32 * MULTILINE_ROW_HEIGHT
}

pub(crate) fn extra_fields_height(status: &PluginStatus) -> f32 {
    status.fields.iter().map(|field| {
        field_extra_height(field, field.value.as_deref().unwrap_or_default())
    }).sum()
}

/// 畫布外單獨顯示的輸入框總高度；多行輸入按已有內容加高。
pub(super) fn fields_height(status: Option<&PluginStatus>, layout: Option<&StatusLayout>) -> f32 {
    let row = field_height(layout);
    status.map_or(row * MAX_FIELDS as f32, |status| {
        standalone_fields(status, layout)
            .map(|field| row + field_extra_height(field, field.value.as_deref().unwrap_or_default()))
            .sum()
    })
}

pub(super) fn standalone_fields<'a>(
    status: &'a PluginStatus,
    layout: Option<&'a StatusLayout>,
) -> impl Iterator<Item = &'a StatusField> + 'a {
    status.fields.iter().filter(move |field| {
        layout.is_none_or(|layout| !layout.active_canvas_fields(status).any(|anchor| anchor.key == field.key))
    })
}

pub(super) fn standalone_actions<'a>(
    status: &'a PluginStatus,
    layout: Option<&'a StatusLayout>,
) -> impl Iterator<Item = (usize, &'a StatusAction)> + Clone + 'a {
    status.actions.iter().enumerate().filter(move |(_, action)| {
        layout.is_none_or(|layout| !layout.active_canvas_fields(status)
            .any(|anchor| anchor.action.as_deref() == Some(action.id.as_str())))
    })
}

#[derive(Default)]
pub(crate) struct InteractionResponse {
    pub(crate) focused: bool,
    pub(crate) gained_focus: bool,
    pub(crate) canvas_animating: bool,
    pub(crate) canvas_scroll: Option<egui::Rect>,
    pub(crate) canvas_repaint: Option<std::time::Duration>,
}

#[derive(Clone)]
pub(crate) enum ClickTarget {
    Button(usize),
    Item(usize),
    CopyItem(usize),
    Canvas(crate::plugin_canvas::live::Hit),
}

pub(crate) struct Interaction<'a> {
    plugin: &'a str,
    revision: u64,
    form: &'a mut BTreeMap<String, String>,
    enabled: bool,
    clicked: Option<ClickTarget>,
    response: InteractionResponse,
}

impl<'a> Interaction<'a> {
    pub(crate) fn new(
        plugin: &'a str,
        revision: u64,
        form: &'a mut BTreeMap<String, String>,
        enabled: bool,
    ) -> Self {
        Self {
            plugin,
            revision,
            form,
            enabled,
            clicked: None,
            response: Default::default(),
        }
    }

    pub(crate) fn finish(self) -> (InteractionResponse, Option<ClickTarget>) {
        (self.response, self.clicked)
    }

    pub(super) fn actions(&mut self, c: &Card, status: &PluginStatus, x: f32, y: f32, width: f32, layout: Option<&StatusLayout>) {
        let actions = standalone_actions(status, layout);
        let gap = 6.0;
        let compact = compact_layout(layout);
        let height = action_height(layout);
        let cap = if compact { ACTION_WIDTH_MAX_COMPACT } else { ACTION_WIDTH_MAX };
        let width = ((width + gap) / actions.clone().count().max(1) as f32 - gap).min(cap);
        for (column, (index, action)) in actions.enumerate() {
            let x = x + column as f32 * (width + gap);
            let card = if self.enabled || action.open.is_some() || action.copy.is_some() {
                c.clone()
            } else {
                c.ghost().faded(0.65)
            };
            let id = format!(
                "plugin-action:{}:{}:{}",
                self.plugin, self.revision, action.id
            );
            let (button, body) = paint::capsule(
                &card,
                x,
                y,
                width,
                height,
                &id,
                theme::BTN,
                theme::BTN_HOVER,
            );
            let label = body.fit(&action.label, size::SMALL, W::Semibold, width - 12.0);
            body.centered_text(
                x + width / 2.0,
                y + height / 2.0,
                &label,
                size::SMALL,
                W::Semibold,
                theme::WHITE,
                H::Center,
            );
            if button.clicked() {
                self.clicked = Some(ClickTarget::Button(index));
            }
        }
    }

    pub(super) fn list_target(
        &mut self,
        c: &Card,
        item: &StatusItem,
        index: usize,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> f32 {
        let mut body_width = width;
        let key = (self.plugin, self.revision, index);
        if item.copy.is_some() && item.action.is_some() {
            let copy_width = 44.0;
            body_width -= copy_width + 6.0;
            let copy_x = x + width - copy_width;
            let (button, body) = paint::capsule(
                c,
                copy_x,
                y + 1.0,
                copy_width,
                height - 2.0,
                &format!("plugin-list-copy:{key:?}"),
                theme::BTN,
                theme::BTN_HOVER,
            );
            body.centered_text(
                copy_x + copy_width / 2.0,
                y + height / 2.0,
                "複製",
                size::TINY,
                W::Semibold,
                theme::WHITE,
                H::Center,
            );
            if button.clicked() {
                self.clicked = Some(ClickTarget::CopyItem(index));
            }
        }
        if item.open.is_some()
            || (item.copy.is_some() && item.action.is_none())
            || (self.enabled && item.action.is_some())
        {
            let hit = c.hit(x, y, body_width, height, ("plugin-list-item", key));
            if hit.hovered() && c.live {
                c.fill(x, y, body_width, height, 6.0, theme::BTN);
            }
            if hit.clicked() {
                self.clicked = Some(ClickTarget::Item(index));
            }
        }
        body_width
    }

    pub(super) fn fields(&mut self, c: &Card, status: &PluginStatus, x: f32, mut y: f32, width: f32, layout: Option<&StatusLayout>) {
        let compact = compact_layout(layout);
        let label_width = if compact { FIELD_LABEL_WIDTH_COMPACT } else { FIELD_LABEL_WIDTH };
        let input_height = field_input_height(layout);
        for field in standalone_fields(status, layout) {
            let extra = field_extra_height(field, field.value.as_deref().unwrap_or_default());
            let top = y;
            y += field_height(layout) + extra;
            let label = c.fit(&field.label, size::SMALL, W::Regular, label_width - 6.0);
            c.centered_text(
                x,
                top + input_height / 2.0,
                &label,
                size::SMALL,
                W::Regular,
                theme::GRAY,
                H::Left,
            );
            let rect = c.rect(x + label_width, top, width - label_width, input_height + extra);
            if self.field(c, field, rect, None, compact).submitted {
                if let Some(index) = status.actions.iter().position(|action| action.open.is_none() && action.copy.is_none()) {
                    self.clicked = Some(ClickTarget::Button(index));
                }
            }
        }
    }

    pub(super) fn canvas_fields(&mut self, c: &Card, status: &PluginStatus, layout: &StatusLayout, x: f32, y: f32) {
        for anchor in layout.active_canvas_fields(status) {
            let field = status.fields.iter().find(|field| field.key == anchor.key).unwrap();
            let [left, top, width, height] = anchor.rect.map(f32::from);
            let rect = c.rect(x + left, y + top, width, height);
            let entry = self.field(c, field, rect, Some(anchor), compact_layout(Some(layout)));
            // 單行在回車時提交；多行回車換行，Ctrl+Enter 提交。
            let enter = !field.multiline && c.live && self.enabled && entry.response.lost_focus()
                && c.ui.input(|input| input.key_pressed(egui::Key::Enter));
            if enter || entry.submitted {
                self.clicked = status.actions.iter()
                    .position(|action| Some(action.id.as_str()) == anchor.action.as_deref())
                    .map(ClickTarget::Button);
            }
        }
    }

    fn field(&mut self, c: &Card, field: &StatusField, rect: egui::Rect, anchor: Option<&CanvasField>, compact: bool) -> FieldEntry {
        let id = egui::Id::new(("plugin-field", self.plugin, self.revision, &field.key, c.live));
        let mut ui = egui::Ui::new(
            c.ui.ctx().clone(),
            id,
            egui::UiBuilder::new()
                .max_rect(rect)
                .layer_id(c.painter.layer_id())
                .style(c.ui.style().clone()),
        );
        ui.set_clip_rect(rect.intersect(c.painter.clip_rect()));
        ui.multiply_opacity(c.painter.opacity());
        let value = self.form.entry(field.key.clone()).or_default();
        let input_id = id.with("value");
        let submitted = field.multiline && c.live && self.enabled
            && ui.memory(|memory| memory.has_focus(input_id))
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::Enter));
        let mut input = if field.multiline {
            egui::TextEdit::multiline(value)
        } else {
            egui::TextEdit::singleline(value).vertical_align(egui::Align::Center)
        }
            .id(input_id)
            .font(c.font(if compact { size::SMALL } else { size::BODY }, W::Regular))
            .text_color(theme::WHITE)
            .desired_width(rect.width())
            .desired_rows(1)
            .char_limit(field.max)
            .interactive(c.live && self.enabled);
        if let Some(anchor) = anchor {
            input = input.frame(false).margin(egui::Margin::symmetric((6.0 * c.s).round() as i8, 0));
            if let Some(hint) = &anchor.placeholder {
                input = input.hint_text(hint);
            }
        }
        let response = if field.multiline {
            egui::ScrollArea::vertical().id_salt(id.with("scroll"))
                .max_height(rect.height()).auto_shrink([false, false])
                .show(&mut ui, |ui| ui.add(input)).inner
        } else {
            ui.put(rect, input)
        }.on_hover_text(&field.label);
        if response.changed() {
            value.retain(|ch| field.accepts_char(ch));
            if field.multiline {
                ui.ctx().request_repaint();
            }
        }
        self.response.gained_focus |= response.gained_focus();
        self.response.focused |= c.live && self.enabled && response.has_focus();
        FieldEntry { response, submitted }
    }
}

/// 一個輸入框本幀的結果：多行輸入用 Ctrl+Enter 提交。
struct FieldEntry {
    response: egui::Response,
    submitted: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiline_status_field_grows_until_six_rows() {
        let field: StatusField = serde_json::from_value(serde_json::json!({
            "key":"note","label":"便籤","max":100,"multiline":true
        })).unwrap();
        assert!(field.accepts("第一行\n第二行"));
        assert!(!field.accepts("第一行\u{0000}"));
        assert_eq!(field_extra_height(&field, "單行"), 0.0);
        assert_eq!(field_extra_height(&field, "第一行\n第二行"), MULTILINE_ROW_HEIGHT);
        assert_eq!(field_extra_height(&field, &"空行\n".repeat(10)), 5.0 * MULTILINE_ROW_HEIGHT);
        let legacy: StatusField = serde_json::from_value(serde_json::json!({
            "key":"note","label":"便籤","max":100
        })).unwrap();
        assert!(!legacy.accepts("舊版\n單行"));
    }
}
