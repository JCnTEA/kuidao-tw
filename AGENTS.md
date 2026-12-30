# 分支與環境

| 環境 | 對應 | 內容 |
|---|---|---|
| 線上 | `main` 上的版本標籤（如 `v0.6.66`） | 用戶正在用的正式版 |
| 預發佈 | `main` | 已驗收、準備進下一版的改動 |
| 測試 | `test/acceptance` | `main` 加上所有待驗收的功能分支 |

- 確定無爭議的小修復直接提交到 `main`。
- 新功能和較大改動在 `feat/…`、`fix/…` 分支開發，做完先合進 `test/acceptance`，不進 `main`。
- 功能驗收通過後才合進 `main`；被否掉的從 `test/acceptance` 撤出，`main` 保持乾淨。
- `main` 有新提交後，把 `main` 合進 `test/acceptance`。合併衝突在 `test/acceptance` 上解決，不回寫 `main`。
- 發版只在 `main` 上進行：改版本號、寫 CHANGELOG 和公告、打標籤。線上急修而 `main` 有不想帶出去的改動時，從線上標籤拉 `hotfix/…`，發版後合回 `main`。
- 待驗收的功能分支列在 `test/acceptance` 的合併記錄裡；臨時測試分支用完就刪，不長期保留。

# 對話工作方式

用戶只說要做什麼，分支、工作樹和出包由對話按本文件處理。

- 開工前先判斷：確定無爭議的小修覆在 `main` 工作樹改；新功能和較大改動新建 `feat/…` 或 `fix/…` 分支和對應工作樹，已有對應分支的接著用。同一時間只由一個對話改 `main`，`main` 正被其他對話修改時改用 `fix/…` 分支。開工時告訴用戶放在哪條分支。
- 改完跑相關的定向檢查或測試，提交到所在分支，然後直接出包：把這次的改動合進 `test/acceptance`（`main` 的提交先同步進去），跑測試，編測試版並替換桌面測試版，完成後告訴用戶改了什麼、在哪條分支、可以看了。用戶明確說不用出包時只提交。
- 用戶說「出包給我看」而沒有新改動時，把 `main` 和所有待驗收分支的新提交合進 `test/acceptance` 後出包。
- 用戶驗收說「可以」時，把對應功能分支合進 `main`，刪除分支和工作樹；說「不要」時，從 `test/acceptance` 撤出該分支的合併，刪除分支和工作樹，撤出後重新出包。
- 一個對話只做一件事；用戶中途提出不相關的事，另開對話處理。

# 插件設置

插件提供的設置在所屬設置頁的標題旁顯示「插件」小標。插件開關開啟用紫色，關閉用灰色。新增或修改這類設置時複用宿主的小標和開關組件，顯示位置開關只調整對應的顯示偏好。驗收以所屬設置頁的實際顯示為準。 具體見[插件 SDK 的設置規範](docs/plugins/sdk-v1-design.md)。

# 工作樹

一條分支對應一個固定工作樹：

| 分支 | 工作樹 |
|---|---|
| `main` | `D:\A-TangHao\REA\Windows小工具\00-主工程\daozai` |
| `test/acceptance` | `D:\daozai-build\worktrees\acceptance` |
| `feat/…`、`fix/…` | `D:\A-TangHao\REA\Windows小工具\01-專項工程\<功能中文名>` |
| 臨時複測、審 PR | `D:\daozai-build\tmp\<事由>` |

- 功能分支用 `feat/` 或 `fix/` 開頭，名字說清功能，不帶日期。
- 功能合進 `main` 後，刪除分支和它的工作樹。
- 複測舊版本、審 PR 等臨時任務在 `tmp` 下建工作樹，任務結束時刪除；需要提交的臨時分支用 `test/…`，一併刪除。
- 工作樹不建在 `target`、`D:\Temp` 或其他工作樹裡面。

# 本機測試版交付

桌面「島仔－當前測試版」只運行 `test/acceptance` 的編譯結果，快捷方式指向測試分支工作樹 `D:\daozai-build\worktrees\acceptance` 裡的 `target/x86_64-pc-windows-msvc/release/daozai.exe`。任何會話都不用自己的分支或 `main` 直接覆蓋測試版。

交付步驟：把改動合進 `test/acceptance`，在該工作樹跑測試，再以 `DAOZAI_TEST_BUILD=1` 編譯 release。交付前核對快捷方式目標和文件哈希；如果島仔正在運行，切換到新程序並核對進程路徑。後續交付沿用同一入口，不另建臨時交付目錄。

# 發佈通道

開發版與正式版永久分開，只靠標籤名稱區隔，兩軌不共用標籤、不互相覆蓋。

| 通道 | 標籤 | 版號 | 狀態 |
|---|---|---|---|
| 正式版 | `v<三段>-tw`，如 `v0.8.6-tw` | 三段 `0.8.6` | 一般發佈 |
| 開發版 | `v<四段>-tw-dev`，如 `v0.8.6.8-tw-dev` | 四段 `0.8.6.8` | prerelease |
| 開發版固定位址 | `dev-latest` | 跟隨最新開發版 | prerelease，只放安裝檔 |

- 開發版只在 `-tw-dev` 標籤發，正式版只在 `-tw` 標籤發。
- 開發版資產固定三件：`Kuidao-Dev-v<四段>-tw-windows-x64.zip`、`KuidaoDev-Setup-TW-x64.exe`、`SHA256SUMS.txt`；正式版資產為 `Kuidao-Setup-TW-x64.exe`、`Kuidao-v<三段>-tw-windows-x64.zip`、`SHA256SUMS.txt`。
- 同一版號只留一筆 release；重跑建置用 `--clobber` 覆蓋既有資產，不要另開第二筆。
- 程式內更新檢查按這條規則挑選：開發版認 `prerelease` 且標籤以 `-tw-dev` 結尾、資產名完全相符的那筆，正式版認最新的一般發佈。
