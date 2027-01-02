; -*- coding: utf-8 -*-
; 開發版專用安裝檔：每位使用者自己安裝，不需要管理員權限。
; 安裝檔直接帶當次建置的程式與素材（dist），裝完就能開，不必等網路；
; 另外附一支極小的啟動器（KuidaoDevLauncher.exe），之後每次啟動都比版本、自動換整包。
; 開發版裝在 %LOCALAPPDATA%\KuidaoDev，跟正式版互不覆蓋，也不會去關正式版。
Unicode true
!include "MUI2.nsh"
!include "x64.nsh"
!include "WinVer.nsh"
!include "FileFunc.nsh"

!ifndef BOOTSTRAP_EXE
  !error "BOOTSTRAP_EXE is required"
!endif
!ifndef DISPLAY_VERSION
  !define DISPLAY_VERSION "0.8.8.10"
!endif
!ifndef DISPLAY_VERSION_NUM
  !define DISPLAY_VERSION_NUM "0.8.8.10.0"
!endif
!ifndef OUTPUT_FILE
  !define OUTPUT_FILE "KuidaoDev-Setup-TW-x64.exe"
!endif

!define APP_ID "KuidaoDev"
!define APP_NAME "鬼島 Kuidao 開發版"
!define LAUNCHER_NAME "KuidaoDevLauncher.exe"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_ID}"

Name "${APP_NAME}"
OutFile "${OUTPUT_FILE}"
InstallDir "$LOCALAPPDATA\${APP_ID}"
InstallDirRegKey HKCU "${UNINSTALL_KEY}" "InstallLocation"
RequestExecutionLevel user
ManifestDPIAware true
SetCompressor /SOLID lzma
VIProductVersion "${DISPLAY_VERSION_NUM}"
VIAddVersionKey /LANG=1028 "ProductName" "${APP_NAME}"
VIAddVersionKey /LANG=1028 "FileDescription" "${APP_NAME}安裝程式"
VIAddVersionKey /LANG=1028 "FileVersion" "${DISPLAY_VERSION}"
VIAddVersionKey /LANG=1028 "LegalCopyright" "鬼島貢獻者"
!define MUI_ICON "${PROJECT_DIR}\assets\kuidao.ico"
!define MUI_UNICON "${PROJECT_DIR}\assets\kuidao.ico"
!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TITLE "${APP_NAME}"
!define MUI_WELCOMEPAGE_TEXT "開發版安裝在自己的使用者資料夾（%LOCALAPPDATA%\KuidaoDev），不需要管理員權限，也不會跟正式版互相蓋掉。$\r$\n$\r$\n安裝在自己的使用者資料夾，不需要管理員權限。安裝前會先關閉正在執行的開發版，不會再出現「檔案被佔用」的寫入失敗；程式與素材隨安裝檔一起裝好，按完成會自動開啟並檢查更新。正式版不會被關閉，也不會被覆蓋。"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_TITLE "鬼島開發版已安裝完成"
!define MUI_FINISHPAGE_TEXT "程式與素材已一起裝好，按「完成」會自動開啟並立刻向線上確認版本，有新版就直接換掉整包（設定與資料都會保留）。之後每次開啟也會先比版本，每天 00:00 再檢查一次。"
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_FUNCTION LaunchDev
!define MUI_FINISHPAGE_RUN_TEXT "立即啟動並檢查更新下載"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "TradChinese"
BrandingText " "

; 關掉開發版與啟動器。taskkill 一次只認一個 /IM，所以要分開呼叫，
; 舊版把兩個 /IM 塞在同一行，指令整條失效，才會有「無法開啟要寫入的檔案」。
Function KillDev
  nsExec::ExecToStack 'taskkill /F /T /IM "${APP_NAME}.exe"'
  Pop $0
  Pop $0
  nsExec::ExecToStack 'taskkill /F /T /IM "${LAUNCHER_NAME}"'
  Pop $0
  Pop $0
  Sleep 400
FunctionEnd

; 卸載段只能呼叫 un. 開頭的函式，內容與 KillDev 相同。
Function un.KillDev
  nsExec::ExecToStack 'taskkill /F /T /IM "${APP_NAME}.exe"'
  Pop $0
  Pop $0
  nsExec::ExecToStack 'taskkill /F /T /IM "${LAUNCHER_NAME}"'
  Pop $0
  Pop $0
  Sleep 400
FunctionEnd

; 完成頁的「立即啟動」：直接帶 --update，開起來就去線上抓最新整包。
Function LaunchDev
  Exec '"$INSTDIR\${LAUNCHER_NAME}" --update'
FunctionEnd

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "鬼島需要 Windows 10 或 Windows 11 的 64 位系統。" /SD IDOK
    SetErrorLevel 1
    Quit
  ${EndIf}
  ${IfNot} ${AtLeastWin10}
    MessageBox MB_OK|MB_ICONSTOP "鬼島需要 Windows 10 或 Windows 11。" /SD IDOK
    SetErrorLevel 1
    Quit
  ${EndIf}
  SetShellVarContext current
  SetRegView 64
  ; 一開啟安裝檔就先關掉開發版，避免安裝過程中它又被使用者開起來鎖住檔案。
  Call KillDev
FunctionEnd

Section "Install"
  ; 開發版與正式版可以同時存在：只關掉開發版自己的程式。
  Call KillDev
  SetOutPath "$INSTDIR"
  ; 先刪掉舊的執行檔；還在被佔用就再關一次，確認刪掉才複製，
  ; 這樣才不會在寫入階段跳出「無法開啟要寫入的檔案」。
  Delete "$INSTDIR\${APP_NAME}.exe"
  Delete "$INSTDIR\${LAUNCHER_NAME}"
  ${If} ${FileExists} "$INSTDIR\${APP_NAME}.exe"
    Call KillDev
    Delete "$INSTDIR\${APP_NAME}.exe"
  ${EndIf}
  ${If} ${FileExists} "$INSTDIR\${LAUNCHER_NAME}"
    Call KillDev
    Delete "$INSTDIR\${LAUNCHER_NAME}"
  ${EndIf}
  File /oname=${LAUNCHER_NAME} "${BOOTSTRAP_EXE}"
  ; 程式與素材隨安裝檔一起裝好，安裝完不必再等網路下載；之後由啟動器負責換版。
  File /r "${PROJECT_DIR}\dist\*"
  FileOpen $0 "$INSTDIR\dev-version.txt" w
  FileWrite $0 "${DISPLAY_VERSION}"
  FileClose $0
  File "${PROJECT_DIR}\THIRD_PARTY_NOTICES.txt"
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  CreateShortcut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\${LAUNCHER_NAME}"
  CreateShortcut "$SMPROGRAMS\${APP_NAME}.lnk" "$INSTDIR\${LAUNCHER_NAME}"
  CreateShortcut "$SMPROGRAMS\${APP_NAME}解除安裝.lnk" "$INSTDIR\Uninstall.exe"

  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${DISPLAY_VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "鬼島"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${LAUNCHER_NAME},0"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  nsExec::ExecToLog 'schtasks /Delete /TN "KuidaoDevMidnightUpdate" /F'
  Call un.KillDev
  Delete "$INSTDIR\${LAUNCHER_NAME}"
  Delete "$INSTDIR\${APP_NAME}.exe"
  Delete "$INSTDIR\dev-version.txt"
  Delete "$INSTDIR\installed-version.txt"
  Delete "$INSTDIR\midnight-update-task.txt"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\THIRD_PARTY_NOTICES.txt"
  RMDir /r "$INSTDIR\assets"
  Delete "$INSTDIR\Uninstall.exe"
  Delete "$DESKTOP\${APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${APP_NAME}解除安裝.lnk"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  ; 設定與歌詞庫留在 %APPDATA%\Kuidao，重新安裝後仍可使用。
  RMDir /r "$INSTDIR"
SectionEnd
