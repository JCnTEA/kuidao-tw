//! 開發版預裝的內建插件。
//!
//! 目前只有倒數計時器：程式把 `assets/builtin-plugins/` 的檔案編進 exe，開發版第一次啟動時
//! 寫到 `%APPDATA%\Kuidao\builtin-plugins\` 再走一次正常的安裝流程，之後就跟使用者自己安裝的
//! 插件完全一樣，可以停用、改設定、移除。正式版（建置未帶 `KUIDAO_CHANNEL=dev`）不會做任何事。

use std::fs;
use std::path::Path;

/// 倒數計時器的插件 ID，與 `assets/builtin-plugins/countdown/plugin.json` 一致。
pub const COUNTDOWN_ID: &str = "tw.kuidao.countdown";

const COUNTDOWN_MANIFEST: &[u8] = include_bytes!("../assets/builtin-plugins/countdown/plugin.json");
const COUNTDOWN_SCRIPT: &[u8] = include_bytes!("../assets/builtin-plugins/countdown/main.js");
const COUNTDOWN_COVER: &[u8] = include_bytes!("../assets/builtin-plugins/countdown/cover.png");

/// 是否為開發版建置。CI 產生開發版時會帶 `KUIDAO_CHANNEL=dev`。
pub fn dev_channel() -> bool {
    matches!(option_env!("KUIDAO_CHANNEL"), Some("dev"))
}

/// 開發版啟動時把內建插件補上；已安裝就跳過，不覆蓋使用者改過的設定。
/// 回傳 `Some(訊息)` 表示這一步失敗，呼叫端可選擇顯示或忽略。
pub fn seed(plugins: &mut crate::sdk_spike::local::LocalPlugins) -> Option<String> {
    if !dev_channel() {
        return None;
    }
    let dir = crate::model::config_dir()
        .join("builtin-plugins")
        .join("countdown");
    // 內建清單換版時一併更新已安裝的舊版，設定值與私有數據都保留。
    let installed = plugins.installed_version(COUNTDOWN_ID).map(str::to_owned);
    match installed {
        Some(current) if embedded_version().as_deref() == Some(current.as_str()) => None,
        Some(_) => upgrade_countdown(plugins, &dir).err(),
        None => install_countdown(plugins, &dir).err(),
    }
}

/// 內建清單宣告的版本號；讀不到就當作需要重新安裝。
fn embedded_version() -> Option<String> {
    let value: serde_json::Value = serde_json::from_slice(COUNTDOWN_MANIFEST).ok()?;
    value.get("version")?.as_str().map(str::to_owned)
}

/// 舊版已安裝時換成內建的新版，保留使用者設定與私有數據。
fn upgrade_countdown(
    plugins: &mut crate::sdk_spike::local::LocalPlugins,
    dir: &Path,
) -> Result<(), String> {
    write_if_changed(&dir.join("plugin.json"), COUNTDOWN_MANIFEST)?;
    write_if_changed(&dir.join("main.js"), COUNTDOWN_SCRIPT)?;
    write_if_changed(&dir.join("cover.png"), COUNTDOWN_COVER)?;
    plugins
        .reinstall(&dir.join("plugin.json"))
        .map_err(|error| error.to_string())?;
    plugins
        .enable(COUNTDOWN_ID, true)
        .map_err(|error| error.to_string())?;
    Ok(())
}

/// 先把插件檔案寫到 `dir`，再按一般本機插件的方式安裝並啟用。
fn install_countdown(
    plugins: &mut crate::sdk_spike::local::LocalPlugins,
    dir: &Path,
) -> Result<(), String> {
    write_if_changed(&dir.join("plugin.json"), COUNTDOWN_MANIFEST)?;
    write_if_changed(&dir.join("main.js"), COUNTDOWN_SCRIPT)?;
    write_if_changed(&dir.join("cover.png"), COUNTDOWN_COVER)?;
    plugins
        .install(&dir.join("plugin.json"))
        .map_err(|error| error.to_string())?;
    plugins
        .enable(COUNTDOWN_ID, true)
        .map_err(|error| error.to_string())?;
    Ok(())
}

/// 內容相同就不重寫，避免每次啟動都動到檔案時間。
fn write_if_changed(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if fs::read(path).is_ok_and(|current| current == bytes) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    fs::write(path, bytes).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sdk_spike::local::LocalPlugins;

    fn temp_root(name: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("kuidao-builtin-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        root
    }

    #[test]
    fn countdown_installs_enabled_and_is_not_duplicated() {
        let root = temp_root("countdown");
        let mut plugins = LocalPlugins::open(root.join("local-plugins"));
        let dir = root.join("builtin-plugins").join("countdown");

        install_countdown(&mut plugins, &dir).expect("首次安裝應成功");
        assert!(plugins.is_installed(COUNTDOWN_ID));

        // 已安裝時再次安裝要被拒絕，不能長出第二份。
        assert!(install_countdown(&mut plugins, &dir).is_err());

        // 檔案內容沒變時不重寫。
        let before = fs::metadata(dir.join("plugin.json")).unwrap().modified().unwrap();
        write_if_changed(&dir.join("plugin.json"), COUNTDOWN_MANIFEST).unwrap();
        let after = fs::metadata(dir.join("plugin.json")).unwrap().modified().unwrap();
        assert_eq!(before, after);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn builtin_countdown_upgrades_in_place() {
        let root = temp_root("countdown-upgrade");
        let mut plugins = LocalPlugins::open(root.join("local-plugins"));
        let dir = root.join("builtin-plugins").join("countdown");

        install_countdown(&mut plugins, &dir).expect("首次安裝應成功");
        assert_eq!(plugins.installed_version(COUNTDOWN_ID), embedded_version().as_deref());
        // 內建清單換版時走換裝流程，同一個路徑可以再裝一次，不會長出第二份。
        upgrade_countdown(&mut plugins, &dir).expect("同路徑換版應成功");
        assert!(plugins.is_installed(COUNTDOWN_ID));

        let _ = fs::remove_dir_all(&root);
    }
}