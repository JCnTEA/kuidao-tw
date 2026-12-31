//! 開發版自動更新：主線每次推送就出開發版包，這裡在背景確認並靜默換版，不打擾使用者。
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const RELEASES_API: &str = "https://api.github.com/repos/JCnTEA/kuidao-tw/releases?per_page=10";
/// 免安裝的開發版也用整包更新：程式與素材要一起換，否則島上會出現新程式配舊素材。
const ASSET_PREFIX: &str = "Kuidao-Dev-v";
const ASSET_SUFFIX: &str = "-tw-windows-x64.zip";
const START_DELAY: Duration = Duration::from_secs(20);
const MAX_PACKAGE: u64 = 200 * 1024 * 1024;

static STARTED: AtomicBool = AtomicBool::new(false);

struct Asset {
    version: String,
    url: String,
    size: u64,
    hash: String,
}

/// 這支程式自己的版本；`VERSION` 每次出包都會同步，比 Cargo.toml 可靠。
fn local_version() -> &'static str {
    include_str!("../VERSION").trim()
}

/// 把 `0.8.5.13` 這種版本拆成可比較的數字；格式不對就回 `None`。
fn version_ord(text: &str) -> Option<[u64; 4]> {
    let mut parts = [0u64; 4];
    let mut count = 0;
    for piece in text.split(['.', '-', '+']) {
        if count == parts.len() {
            break;
        }
        parts[count] = piece.parse::<u64>().ok()?;
        count += 1;
    }
    (count > 0).then_some(parts)
}

/// 只有開發版（建置時帶 KUIDAO_CHANNEL=dev）才自動更新；正式版仍走原本需確認的流程。
pub(crate) fn enabled() -> bool {
    if cfg!(test) {
        return false;
    }
    if !matches!(option_env!("KUIDAO_CHANNEL"), Some("dev")) {
        return false;
    }
    // 由開發版啟動器安裝的版本，程式與素材都由啟動器整包換新；程式內就不再自己只換 exe，
    // 免得主程式先跳版、素材還停在舊版。免安裝壓縮包沒有版本檔，仍走原本的程式內更新。
    !installed_by_launcher()
}

/// 啟動器安裝完會留下 dev-version.txt；有這個檔就代表整包更新交給啟動器。
fn installed_by_launcher() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|exe| {
            exe.parent()
                .map(|dir| dir.join("dev-version.txt").is_file())
        })
        .unwrap_or(false)
}

/// 啟動後延遲一次檢查；有新版就下載、換版、自動重開。
pub fn tick(ctx: &eframe::egui::Context) {
    if !enabled() || STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        std::thread::sleep(START_DELAY);
        if let Ok(true) = refresh() {
            ctx.send_viewport_cmd_to(
                eframe::egui::ViewportId::ROOT,
                eframe::egui::ViewportCommand::Close,
            );
        }
    });
}

/// 跟正式版更新一樣支援系統代理，避免開發版在代理環境下抓不到包。
fn agent() -> Result<ureq::Agent, String> {
    let proxy = [
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
        "HTTP_PROXY",
        "http_proxy",
    ]
    .iter()
    .find_map(|key| {
        std::env::var(key)
            .ok()
            .filter(|value| !value.trim().is_empty())
    })
    .or_else(crate::quota::system_proxy);
    let mut builder = ureq::AgentBuilder::new()
        .try_proxy_from_env(false)
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(30))
        .timeout_write(Duration::from_secs(30));
    if let Some(proxy) = proxy {
        builder = builder.proxy(ureq::Proxy::new(proxy).map_err(|_| "代理設定無效".to_owned())?);
    }
    Ok(builder.build())
}

fn refresh() -> Result<bool, String> {
    let agent = agent()?;
    let response = agent
        .get(RELEASES_API)
        .set("User-Agent", &format!("Kuidao/{}", local_version()))
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|_| "開發版更新檢查失敗".to_owned())?;
    let list: serde_json::Value = serde_json::from_reader(response.into_reader().take(512 * 1024))
        .map_err(|_| "開發版更新資訊格式異常".to_owned())?;
    let Some(asset) = dev_asset(&list) else {
        return Ok(false);
    };
    // 版本不比現在新就不動，免得每次啟動都下載四十幾 MB。
    if asset.version == local_version() {
        return Ok(false);
    }
    match (version_ord(&asset.version), version_ord(local_version())) {
        (Some(latest), Some(current)) if latest > current => {}
        _ => return Ok(false),
    }
    let work = work_dir()?;
    let file = work.join("update.zip");
    if let Err(error) = download(&agent, &asset, &file) {
        let _ = std::fs::remove_dir_all(&work);
        return Err(error);
    }
    let stage = work.join("stage");
    if let Err(error) = extract(&file, &stage) {
        let _ = std::fs::remove_dir_all(&work);
        return Err(error);
    }
    let target = std::env::current_exe().map_err(|_| "找不到目前程式".to_owned())?;
    std::fs::write(
        work.join("apply.ps1"),
        concat!("\u{feff}", include_str!("../installer/dev-update-portable.ps1")),
    )
    .map_err(|_| "無法準備更新程式".to_owned())?;
    launch(&work, &target)?;
    Ok(true)
}

/// 從發布清單挑出最新的開發版，並確認它帶著可下載、可校驗的整包。
fn dev_asset(list: &serde_json::Value) -> Option<Asset> {
    let releases = list.as_array()?;
    for release in releases {
        if release["draft"].as_bool() != Some(false)
            || release["prerelease"].as_bool() != Some(true)
        {
            continue;
        }
        // 清單照時間排，最上面常是固定下載位址的 dev-latest，遇到就跳過。
        let Some(tag) = release["tag_name"].as_str() else {
            continue;
        };
        let Some(version) = tag
            .strip_prefix('v')
            .and_then(|text| text.strip_suffix("-tw-dev"))
        else {
            continue;
        };
        if version_ord(version).is_none() {
            continue;
        }
        let expected = format!("{ASSET_PREFIX}{version}{ASSET_SUFFIX}");
        let Some(assets) = release["assets"].as_array() else {
            continue;
        };
        let Some(asset) = assets
            .iter()
            .find(|asset| asset["name"].as_str() == Some(expected.as_str()))
        else {
            continue;
        };
        let Some(url) = asset["browser_download_url"].as_str() else {
            continue;
        };
        if !url.starts_with("https://") {
            continue;
        }
        let Some(size) = asset["size"].as_u64() else {
            continue;
        };
        if size == 0 || size > MAX_PACKAGE {
            continue;
        }
        let Some(hash) = asset["digest"]
            .as_str()
            .and_then(|text| text.strip_prefix("sha256:"))
        else {
            continue;
        };
        let hash = hash.to_ascii_lowercase();
        if hash.len() != 64 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        return Some(Asset {
            version: version.to_owned(),
            url: url.to_owned(),
            size,
            hash,
        });
    }
    None
}

fn work_dir() -> Result<PathBuf, String> {
    let root = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or("無法找到更新快取目錄")?
        .join("Kuidao/DevUpdate");
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let work = root.join(format!("{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&work).map_err(|_| "無法建立更新快取".to_owned())?;
    Ok(work)
}

fn download(agent: &ureq::Agent, asset: &Asset, path: &Path) -> Result<(), String> {
    let response = agent
        .get(&asset.url)
        .call()
        .map_err(|_| "連線下載伺服器失敗".to_owned())?;
    if !response.get_url().starts_with("https://") {
        return Err("更新下載未使用安全連線".into());
    }
    let mut input = response.into_reader();
    let mut output = std::fs::File::create(path).map_err(|_| "無法儲存更新檔".to_owned())?;
    let mut hash = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buffer = [0u8; 65536];
    let mut total = 0u64;
    loop {
        let length = input
            .read(&mut buffer)
            .map_err(|_| "下載中斷，請稍後重試".to_owned())?;
        if length == 0 {
            break;
        }
        total += length as u64;
        if total > asset.size {
            return Err("更新檔大小不符".into());
        }
        std::io::Write::write_all(&mut output, &buffer[..length])
            .map_err(|_| "無法儲存更新檔".to_owned())?;
        hash.update(&buffer[..length]);
    }
    let digest: String = hash
        .finish()
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if total != asset.size || digest != asset.hash {
        return Err("更新檔校驗失敗".into());
    }
    Ok(())
}

/// 解壓縮交給我 Windows 內建的 .NET：`tar` 對含中文檔名的 ZIP 會失敗，
/// `Expand-Archive` 在部分 .NET 版本會踩到多載問題，這裡逐筆解並自行擋異常路徑。
#[cfg(windows)]
fn extract(zip: &Path, stage: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::fs::create_dir_all(stage).map_err(|_| "無法建立解壓資料夾".to_owned())?;
    let shell = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .ok_or("無法找到 Windows 目錄")?
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let script = r#"$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip=[System.IO.Compression.ZipFile]::OpenRead($env:KUIDAO_ZIP)
try {
  $root=[System.IO.Path]::GetFullPath($env:KUIDAO_STAGE)
  foreach($entry in $zip.Entries){
    $name=$entry.FullName.Replace('\','/')
    if($name -match '(^/|^[A-Za-z]:|(^|/)\.\.(/|$))'){throw 'ZIP 內含異常路徑'}
    $dest=[System.IO.Path]::GetFullPath([System.IO.Path]::Combine($root,$name))
    if(-not $dest.StartsWith($root,[System.StringComparison]::OrdinalIgnoreCase)){throw 'ZIP 路徑超出解壓資料夾'}
    if($entry.Name -eq ''){
      New-Item -ItemType Directory -Force -Path $dest | Out-Null
    } else {
      New-Item -ItemType Directory -Force -Path (Split-Path -Parent $dest) | Out-Null
      if(Test-Path -LiteralPath $dest){Remove-Item -LiteralPath $dest -Force}
      [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry,$dest)
    }
  }
} finally {$zip.Dispose()}"#;
    let status = std::process::Command::new(&shell)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ])
        .env("KUIDAO_ZIP", zip)
        .env("KUIDAO_STAGE", stage)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|_| "無法啟動 Windows 解壓工具".to_owned())?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| "解壓縮失敗，請稍後重試".to_owned())
}

#[cfg(not(windows))]
fn extract(_: &Path, _: &Path) -> Result<(), String> {
    Err("僅支援 Windows".into())
}

#[cfg(windows)]
fn launch(work: &Path, target: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let shell = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .ok_or("無法找到 Windows 目錄")?
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let mut child = std::process::Command::new(shell)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(work.join("apply.ps1"))
        .arg("-WorkPath")
        .arg(work)
        .arg("-TargetExe")
        .arg(target)
        .arg("-ParentProcessId")
        .arg(std::process::id().to_string())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|_| "無法啟動更新程式".to_owned())?;
    // 腳本先確認快取與目標可用，才讓主程序退出。
    for _ in 0..100 {
        if work.join("ready").exists() {
            return Ok(());
        }
        if child.try_wait().ok().flatten().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let message = std::fs::read_to_string(work.join("error.txt"))
        .unwrap_or_else(|_| "無法準備更新，請稍後重試".into());
    let _ = std::fs::remove_dir_all(work);
    Err(message)
}
#[cfg(not(windows))]
fn launch(_: &Path, _: &Path) -> Result<(), String> {
    Err("僅支援 Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn release(tag:&str,name:&str)->serde_json::Value{
        serde_json::json!({"tag_name":tag,"draft":false,"prerelease":true,"assets":[
            {"name":name,"browser_download_url":format!("https://github.com/JCnTEA/kuidao-tw/releases/download/{tag}/{name}"),
             "size":1024,"digest":format!("sha256:{}","a".repeat(64))}]})
    }
    /// 開發版整包固定叫 `Kuidao-Dev-v<版號>-tw-windows-x64.zip`；標籤剝掉 `-tw-dev` 後只剩版號，
    /// 別再補一次 `-tw`，否則會變 `-tw-tw` 而永遠抓不到包。
    #[test]
    fn dev_asset_matches_dev_package_name(){
        let list=serde_json::json!([
            {"tag_name":"dev-latest","draft":false,"prerelease":false,"assets":[]},
            release("v0.8.9.3-tw-dev","Kuidao-Dev-v0.8.9.3-tw-windows-x64.zip"),
            release("v0.8.9.2-tw-dev","Kuidao-Dev-v0.8.9.2-tw-windows-x64.zip")
        ]);
        let asset=dev_asset(&list).expect("要認得 -tw-dev 的整包");
        assert_eq!(asset.version,"0.8.9.3");
        // 檔名對不上（例如多一個 -tw）就當沒這版，不會下載錯檔案。
        let wrong=serde_json::json!([release("v0.8.9.3-tw-dev","Kuidao-Dev-v0.8.9.3-tw-tw-windows-x64.zip")]);
        assert!(dev_asset(&wrong).is_none());
    }
}
