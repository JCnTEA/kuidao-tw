//! 內建插件的退場處理。
//!
//! 計時器原本是預裝的內建插件（`tw.kuidao.countdown`），現在已改成程式本體的原生
//! 「計時器」頁，不再經過插件沙箱。這裡只負責把舊版留下的那份插件與暫存檔案清掉，
//! 避免島上同時出現「計時器」頁和一個舊的倒數計時插件。

use std::fs;

/// 舊版內建計時器的插件 ID。
pub const COUNTDOWN_ID: &str = "tw.kuidao.countdown";

/// 啟動時呼叫：偵測到舊的內建計時器插件就移除（含 `builtin-plugins/countdown` 的暫存檔）。
/// 回傳 `Some(訊息)` 表示這一步失敗，呼叫端可選擇顯示或忽略。
pub fn seed(plugins: &mut crate::sdk_spike::local::LocalPlugins) -> Option<String> {
    let dir = crate::model::config_dir()
        .join("builtin-plugins")
        .join("countdown");
    let mut error = None;
    if plugins.installed_version(COUNTDOWN_ID).is_some() && !plugins.remove_installed(COUNTDOWN_ID) {
        error = Some("舊的內建計時器插件移除失敗".to_string());
    }
    if dir.exists() {
        if let Err(cause) = fs::remove_dir_all(&dir) {
            error.get_or_insert(cause.to_string());
        }
    }
    error
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sdk_spike::local::LocalPlugins;

    fn temp_root(name: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!(
            "kuidao-retire-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&root);
        root
    }

    #[test]
    fn seed_removes_the_old_builtin_countdown_plugin() {
        let root = temp_root("countdown");
        let plugin_dir = root.join("plugin");
        fs::create_dir_all(&plugin_dir).unwrap();
        fs::write(
            plugin_dir.join("plugin.json"),
            // 清單格式與 assets/builtin-plugins/countdown/plugin.json 一致：Manifest 是
            // deny_unknown_fields，缺 api／owner 等必填欄位會在 install 時就解析失敗。
            r#"{"id":"tw.kuidao.countdown","name":"倒數計時器","author":"島仔","version":"2.1.1","api":1,"runtime":"js","entry":"main.js","owner":"status","capabilities":["status.page","timer"],"dataVersion":1,"permissions":{},"refreshSeconds":3600,"settings":[],"cover":"cover.png"}"#,
        )
        .unwrap();
        fs::write(plugin_dir.join("main.js"), "function setup(){}").unwrap();
        // install 會要求清單聲明的封面真的存在，這裡放一張 1x1 的 PNG。
        fs::write(
            plugin_dir.join("cover.png"),
            [
                0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
                0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
                0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78,
                0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00,
                0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
            ],
        )
        .unwrap();
        let mut plugins = LocalPlugins::open(root.join("local-plugins"));
        plugins.install(&plugin_dir.join("plugin.json")).unwrap();
        assert!(plugins.is_installed(COUNTDOWN_ID));

        assert_eq!(seed(&mut plugins), None);
        assert!(!plugins.is_installed(COUNTDOWN_ID), "舊計時器插件應被移除");

        // 第二次呼叫不會出錯，也不會對不存在的插件動手。
        assert_eq!(seed(&mut plugins), None);
        let _ = fs::remove_dir_all(&root);
    }
}
