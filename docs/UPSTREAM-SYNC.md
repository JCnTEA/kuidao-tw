# 上游同步記錄

本文件記錄台灣版與上游專案的版本差距、每版關鍵改動，以及合併時需要注意的衝突點。
上游專案：`Renly1994/xiaotang-daozai`。本倉庫為其繁體中文（台灣）衍生版，倉庫路徑 `JCnTEA/kuidao-tw`。

## 目前狀態

| 項目 | 值 |
| --- | --- |
| 上游最新版本 | v0.6.75（2026-12-06 發布） |
| 本倉庫同步基準 | v0.6.70 |
| 落後版本數 | 5 個（v0.6.71 ~ v0.6.75） |
| 本倉庫產品版本 | VERSION 0.8.5.4 / Cargo.toml 0.8.5 |

> 說明：本倉庫的產品版本號（0.8.x）與 CHANGELOG 中沿用的上游編號（v0.6.x）是兩套體系。
> 補 CHANGELOG 時請沿用既有慣例，只追加有實際依據的條目，不要補寫無法追溯的版本記錄。

**已完成的部分同步**:
- 藍牙 / 2.4G 外設電量模組（`src/bt.rs` 與 `src/bt/` 21 個檔案）已於 2026-12-10 預先同步至 v0.6.75，分支 `sync/upstream-bt`（提交 e5a3f22）
- 連帶更新: `assets/builtin-usb-receivers.json`（23 → 105 條，補上 `battery_protocol` 欄位）、`Cargo.toml` windows features（新增 Win32_Devices_Display、Win32_Devices_HumanInterfaceDevice、Win32_Globalization、Win32_System_IO）、`src/updates.rs` 可見性（Package 欄位與 transfer / http_agent 改為 pub(crate)）
- `device_kind` 改採上游邏輯: 先判藍牙類別碼，並新增 Xiaomi 數字機型（如 Xiaomi 15）識別
- 驗證: `cargo check --locked --lib --bins --features record,sdk-js,sdk-material` 0 error；`cargo test --lib bt::` 85 passed / 0 failed / 7 ignored（ignored 需真實硬體或外部服務）
- 注意: 同步基準仍為 v0.6.70，其餘模組尚未合併

## 待同步版本與關鍵改動

| 版本 | 關鍵改動 |
| --- | --- |
| v0.6.71 | 內置頁面與插件頁面一起排序；無線電量適配；修復相容渲染的內存積壓 |
| v0.6.72 | 2.4G 外設電量常駐上島；AirPods 電量顯示；插件 SDK 獨立設置頁；文件與圖片拖放；Codex 任務 |
| v0.6.73 | 31 個內置無線接收器；性能頁顯示 CPU / 顯卡功耗；歌詞組合樣式與 LRC 時間校準 |
| v0.6.74 | 後台下載自動更新；托盤退出時安裝；逐小時天氣（未來 12 小時）；交互動畫支援 60/120/144/240 幀 |
| v0.6.75 | 鼠標穿透（按住 Alt 點擊下層窗口）；全屏遊戲自動隱藏；切頁外框寬度穩定；插件頁連續點擊響應；剪貼板單條置頂；健康提醒修復 |

## 合併方式建議

1. **不要直接 `git merge` 上游主線。** 台灣版獨有的 KKBOX 整合、LINE 登入、農曆節氣、rrule 重複日程在上游並不存在，整支合併會產生大量衝突，且容易把台灣版功能改壞。
2. 按版本 `git cherry-pick`，一次只處理一個版本（從 v0.6.71 開始往上）。
3. 每次 cherry-pick 後立刻跑 `cargo check --locked --features record,sdk-js,sdk-material`，確認 0 error 再進行下一個版本。
4. 高衝突預期檔案：歌詞相關（lyrics，v0.6.73 有歌詞改動）、島嶼主界面佈局（app / extras，v0.6.71~v0.6.75 連續改動）、日程（台灣版有 rrule，上游無）。
5. 每個版本合併完成、本地驗證通過後，才更新本文件的「同步基準」。

## 追蹤機制

- 本機已有定時任務每日檢查上游新版本，有新版本時會推送更新摘要。
- 手工查詢上游版本：
  ```powershell
  Invoke-RestMethod -Uri 'https://api.github.com/repos/Renly1994/xiaotang-daozai/releases?per_page=30' `
    -Headers @{ 'User-Agent' = 'kuidao-upstream-watch'; 'Accept' = 'application/vnd.github+json' } |
    Select-Object -First 5 tag_name, published_at
  ```
