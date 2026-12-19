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
        let manifest = serde_json::json!({
            "id": COUNTDOWN_ID, "name": "倒數計時器", "author": "鬼島", "version": "2.1.1",
            "api": 1, "runtime": "js", "entry": "main.js", "cover": "cover.png", "owner": "tasks",
            "capabilities": ["card"], "dataVersion": 1, "permissions": {}, "settings": [],
        });
        fs::write(plugin_dir.join("plugin.json"), serde_json::to_vec(&manifest).unwrap()).unwrap();
        fs::write(plugin_dir.join("main.js"), "function setup(){}").unwrap();
        fs::write(
            plugin_dir.join("cover.png"),
            include_bytes!("../spike/examples/payday/cover.png"),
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
