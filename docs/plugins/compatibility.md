# 鬼島插件相容性對照

對照基準：上游島仔 v0.6.77 的插件清單與能力表。這份對照只講「能不能裝、裝了會不會默默失效」，
細節規格仍看 [SDK v1 設計稿](sdk-v1-design.md)。

## 現在支援

- 清單 API：v1（`api: 1`、`dataVersion: 1`）。
- 運行環境：`js`（QuickJS）、`material`（WGSL）、`assets`（外觀資源、導航快捷、無線相容包）。
- 能力：`card`、`calendar.marker`、`quota.source`、`status.page`、`status.canvas`、
  `island.pinned`、`settings`、`timer`、`storage`、`action`、`event`、`notice`、
  `appearance.material`、`appearance.skin`、`appearance.icon`、`appearance.pet`、
  `appearance.font`、`navigation.shortcuts`、`wireless.receivers`。
- 狀態頁組件：`state`、`summary`、`progress`、`metrics`、`alert`、`updatedAt`、`actions`、
  `fields`、`list`、`chart`、`text`、`badge`、`counter`、`clock`、`countdown`、`canvas`，
  另加鬼島自己的 `timer`。
- 訂閱事件：`focus.finished`。
- 腳本提醒的 `openPage`：聲明 `notice` 與 `status.page` 時，腳本輸入會多一個
  `supports_notice_open_page: true`；帶 `openPage: true` 的提醒點開後直接進插件自己的狀態頁，
  不先開詳情卡。只換頁，不替插件觸發動作或開連結。

## 還沒支援

安裝時會直接說明缺哪一項，不會收下之後才默默失效。

| 類別 | 上游有、鬼島沒有 | 說明 |
| --- | --- | --- |
| 清單欄位 | `settingsInfo`、`writeSources`、`loopbackBearer`、`loopbackDefaultUrl`、`sourceFileOptional`、`keyboardKeys`、`fileDrop` | 設定分區說明、寫入資料源、本機資料源憑證與預設位址、可省略的檔案來源、鍵盤快捷鍵、檔案拖放 |
| 能力 | `apps.launch`、`browser.open`、`codex.tasks`、`file.drop`、`input.state`、`mail.view`、`navigation.goto`、`quota.read`、`selection.read`、`appearance.christmas`、`appearance.lyrics` | 啟動程式、開瀏覽器、Codex 任務、拖放檔案、輸入狀態、信箱檢視、頁面跳轉、讀取額度、讀取選取文字、聖誕主題、歌詞樣式 |
| 事件 | `device.use`、`keyboard.key`、`selection.triggered` | 目前只開放 `focus.finished` |

用清單裡的能力宣告是唯一入口：能力沒開，插件就不會被載入，也不會拿到對應的宿主資料。

## 判定順序

1. `api` 高於當前版本 → 提示「需要更新島仔」。
2. 清單出現上表欄位或未支援事件 → 指明是哪一項、屬於哪個功能。
3. 能力不在表內 → 指出能力名稱；若屬上表，附上功能名稱。
4. 其餘結構問題（ID、版本、權限、入口檔、封面）→ 逐項驗證並回報中文原因。

## 已退場

內建計時器插件 `tw.kuidao.countdown` 已改成程式本體的「計時器」頁（第 14 頁）。
啟動時會自動移除舊插件與它的暫存檔，島上不會同時出現兩個計時器；
舊插件曾寫入的島上常駐內容也一併收回。

## 驗證

- `cargo test --features sdk-js`（Windows CI）：清單欄位、能力、事件的中文提示都有對應測試。
- `spike/local_tests.rs`：上游欄位、未支援事件、重複與空事件清單。
- `spike/capabilities.rs`：能力表與未支援能力的功能名稱。
