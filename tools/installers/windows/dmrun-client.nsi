; ============================================================================
; DMRun Client - Windows x86_64 One-Click Installer (NSIS 3.x Unicode)
; ============================================================================
; Per-user installation (%LOCALAPPDATA%\DMRunClient by default):
;   - Application payload (dmrun-client.exe, WebView2Loader.dll, assets/, .ico,
;     optional launcher-presets.json)
;   - Optional DMRun Engine & Studio component (dmrun.exe + studio\dist\*,
;     selected by default)
;   - Localized Desktop shortcut & Start Menu shortcuts (Classic, GI, Uninstall)
;   - User Environment Variables:
;       * HKCU\Environment\PATH (idempotent, preserves REG_EXPAND_SZ, >1024-safe)
;       * HKCU\Environment\DMRUN_CLIENT_HOME
;       * Broadcasts WM_SETTINGCHANGE ("Environment")
;   - URI Protocol Handlers:
;       * HKCU\Software\Classes\dmrun  -> "<INSTDIR>\dmrun-client.exe" "%1"
;       * HKCU\Software\Classes\dmruns -> "<INSTDIR>\dmrun-client.exe" "%1"
;   - Windows Add/Remove Programs registration + full clean Uninstall.exe
;   - WebView2 Evergreen Runtime presence check (skips immediately when present)
;
; Compile on Windows (Scoop/NSIS) or Linux (nix-shell -p nsis):
;   makensis -DAPP_VERSION=0.1.0 -DAPP_VERSION_VI=0.1.0.0 \
;            -DSTAGE_DIR=/path/to/dmrun-client-windows-x86_64 \
;            -DICON_FILE=/path/to/dmrun-client.ico \
;            -DOUT_FILE=/path/to/DMRun-Client-Setup-x86_64.exe \
;            tools/installers/windows/dmrun-client.nsi
; ============================================================================

Unicode true
SetCompressor /SOLID lzma
SetCompressorDictSize 32

ManifestDPIAware true
ManifestSupportedOS all
RequestExecutionLevel user

; --- Build-time defaults (overridden via -D flags by build wrappers) ---
!ifndef APP_NAME_EN
  !ifdef APP_NAME
    !define APP_NAME_EN "${APP_NAME}"
  !else
    !define APP_NAME_EN "DMRun Client"
  !endif
!endif
!ifndef APP_NAME_ZH
  !define APP_NAME_ZH "DMRun 客户端"
!endif
!ifndef APP_PUBLISHER
  !define APP_PUBLISHER "DMRun"
!endif
!ifndef APP_VERSION
  !define APP_VERSION "0.1.0"
!endif
!ifndef APP_VERSION_VI
  !define APP_VERSION_VI "0.1.0.0"
!endif
!ifndef APP_URL
  !define APP_URL "https://github.com/sernseek/dmrun"
!endif
!ifndef APP_EXE
  !define APP_EXE "dmrun-client.exe"
!endif
!ifndef APP_ICO_NAME
  !define APP_ICO_NAME "dmrun-client.ico"
!endif
!ifndef HOST_SEP
  !ifdef NSIS_WIN32_MAKENSIS
    !define HOST_SEP "\"
  !else
    !define HOST_SEP "/"
  !endif
!endif
!ifndef STAGE_DIR
  !define STAGE_DIR "..${HOST_SEP}..${HOST_SEP}..${HOST_SEP}dist${HOST_SEP}client-windows${HOST_SEP}dmrun-client-windows-x86_64"
!endif
!ifndef ICON_FILE
  !define ICON_FILE "dmrun-client.ico"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "..${HOST_SEP}..${HOST_SEP}..${HOST_SEP}dist${HOST_SEP}installers${HOST_SEP}DMRun-Client-Setup-x86_64.exe"
!endif

!define UNINST_REG_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\DMRunClient"
!define WEBVIEW2_CLIENT_GUID "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
!define WEBVIEW2_BOOTSTRAPPER_URL "https://go.microsoft.com/fwlink/p/?LinkId=2124703"
!define WEBVIEW2_INFO_URL "https://developer.microsoft.com/microsoft-edge/webview2/"
!define SMTO_ABORTIFHUNG 0x0002
!define SHCNE_ASSOCCHANGED 0x08000000

; --- Standard NSIS headers ---
!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!include "WinMessages.nsh"
!include "x64.nsh"

; --- General installer attributes ---
Name "$(STR_APP_NAME) ${APP_VERSION}"
Caption "$(STR_CAPTION)"
UninstallCaption "$(STR_UNINST_CAPTION)"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\DMRunClient"
InstallDirRegKey HKCU "${UNINST_REG_KEY}" "InstallLocation"
BrandingText "$(STR_BRANDING)"
ShowInstDetails show
ShowUninstDetails show

; --- Modern UI 2 configuration ---
!define MUI_ABORTWARNING
!define MUI_ICON "${ICON_FILE}"
!define MUI_UNICON "${ICON_FILE}"

!define MUI_WELCOMEPAGE_TITLE "$(STR_WELCOME_TITLE)"
!define MUI_WELCOMEPAGE_TEXT "$(STR_WELCOME_TEXT)"

!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "$(STR_FINISH_LAUNCH)"

; --- Installer pages ---
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

; --- Uninstaller pages ---
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_UNPAGE_FINISH

; --- Bilingual UI (English default fallback; auto-selects SimpChinese on Zh-CN Windows) ---
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "SimpChinese"

; --- PE Version Info ---
VIProductVersion "${APP_VERSION_VI}"
VIFileVersion "${APP_VERSION_VI}"
VIAddVersionKey /LANG=${LANG_ENGLISH} "ProductName" "${APP_NAME_EN}"
VIAddVersionKey /LANG=${LANG_ENGLISH} "FileDescription" "${APP_NAME_EN} Setup (x86_64)"
VIAddVersionKey /LANG=${LANG_ENGLISH} "CompanyName" "${APP_PUBLISHER}"
VIAddVersionKey /LANG=${LANG_ENGLISH} "FileVersion" "${APP_VERSION}"
VIAddVersionKey /LANG=${LANG_ENGLISH} "ProductVersion" "${APP_VERSION}"
VIAddVersionKey /LANG=${LANG_ENGLISH} "LegalCopyright" "MIT License"
VIAddVersionKey /LANG=${LANG_SIMPCHINESE} "ProductName" "${APP_NAME_ZH}"
VIAddVersionKey /LANG=${LANG_SIMPCHINESE} "FileDescription" "${APP_NAME_ZH} 安装程序 (x86_64)"
VIAddVersionKey /LANG=${LANG_SIMPCHINESE} "CompanyName" "${APP_PUBLISHER}"
VIAddVersionKey /LANG=${LANG_SIMPCHINESE} "FileVersion" "${APP_VERSION}"
VIAddVersionKey /LANG=${LANG_SIMPCHINESE} "ProductVersion" "${APP_VERSION}"
VIAddVersionKey /LANG=${LANG_SIMPCHINESE} "LegalCopyright" "MIT License"

; --- Localized strings ---
LangString STR_APP_NAME ${LANG_ENGLISH} "${APP_NAME_EN}"
LangString STR_APP_NAME ${LANG_SIMPCHINESE} "${APP_NAME_ZH}"

LangString STR_CAPTION ${LANG_ENGLISH} "${APP_NAME_EN} ${APP_VERSION} Setup"
LangString STR_CAPTION ${LANG_SIMPCHINESE} "${APP_NAME_ZH} ${APP_VERSION} 安装程序"

LangString STR_UNINST_CAPTION ${LANG_ENGLISH} "Uninstall ${APP_NAME_EN}"
LangString STR_UNINST_CAPTION ${LANG_SIMPCHINESE} "卸载 ${APP_NAME_ZH}"

LangString STR_BRANDING ${LANG_ENGLISH} "${APP_NAME_EN} v${APP_VERSION}"
LangString STR_BRANDING ${LANG_SIMPCHINESE} "${APP_NAME_ZH} v${APP_VERSION}"

LangString STR_WELCOME_TITLE ${LANG_ENGLISH} "Welcome to ${APP_NAME_EN} ${APP_VERSION} Setup"
LangString STR_WELCOME_TITLE ${LANG_SIMPCHINESE} "欢迎安装 ${APP_NAME_ZH} ${APP_VERSION}"

LangString STR_WELCOME_TEXT ${LANG_ENGLISH} "This wizard will guide you through installing ${APP_NAME_EN} ${APP_VERSION}.$\r$\n$\r$\nClick Next to choose your install location and components."
LangString STR_WELCOME_TEXT ${LANG_SIMPCHINESE} "本向导将引导您安装 ${APP_NAME_ZH} ${APP_VERSION}。$\r$\n$\r$\n点击“下一步”选择安装目录与组件。"

LangString STR_FINISH_LAUNCH ${LANG_ENGLISH} "Launch ${APP_NAME_EN}"
LangString STR_FINISH_LAUNCH ${LANG_SIMPCHINESE} "立即启动 ${APP_NAME_ZH}"

LangString STR_ERR_X64 ${LANG_ENGLISH} "${APP_NAME_EN} requires 64-bit Windows (x86_64)."
LangString STR_ERR_X64 ${LANG_SIMPCHINESE} "${APP_NAME_ZH} 需要 64 位 Windows (x86_64) 系统。"

LangString STR_SEC_CORE ${LANG_ENGLISH} "${APP_NAME_EN} (Required)"
LangString STR_SEC_CORE ${LANG_SIMPCHINESE} "${APP_NAME_ZH} 主程序（必需）"

LangString STR_SEC_ENGINE ${LANG_ENGLISH} "DMRun Engine & Studio"
LangString STR_SEC_ENGINE ${LANG_SIMPCHINESE} "DMRun 引擎与工坊"

LangString STR_SEC_DESKTOP ${LANG_ENGLISH} "Desktop Shortcut"
LangString STR_SEC_DESKTOP ${LANG_SIMPCHINESE} "创建桌面图标"

LangString STR_SEC_STARTMENU ${LANG_ENGLISH} "Start Menu Shortcuts"
LangString STR_SEC_STARTMENU ${LANG_SIMPCHINESE} "创建开始菜单快捷方式"

LangString STR_SEC_ENV ${LANG_ENGLISH} "Add to User PATH & DMRUN_CLIENT_HOME"
LangString STR_SEC_ENV ${LANG_SIMPCHINESE} "注册环境变量（PATH 与 DMRUN_CLIENT_HOME）"

LangString STR_SEC_PROTO ${LANG_ENGLISH} "Register dmrun:// & dmruns:// Protocol Handlers"
LangString STR_SEC_PROTO ${LANG_SIMPCHINESE} "注册 dmrun:// 与 dmruns:// 协议处理器"

LangString STR_DESC_CORE ${LANG_ENGLISH} "Install dmrun-client.exe, WebView2Loader.dll, native shell assets, icon, and uninstaller."
LangString STR_DESC_CORE ${LANG_SIMPCHINESE} "安装 dmrun-client.exe、WebView2Loader.dll、原生界面资源、应用图标与卸载程序。"

LangString STR_DESC_ENGINE ${LANG_ENGLISH} "Install the local DMRun engine (dmrun.exe) and Studio web interface (studio/dist) for local worlds, Atelier, Operator, and Developer tools."
LangString STR_DESC_ENGINE ${LANG_SIMPCHINESE} "安装本地 DMRun 引擎（dmrun.exe）与工坊界面（studio/dist），支持本地运行世界及工坊美术、服主与开发工具。"

LangString STR_DESC_DESKTOP ${LANG_ENGLISH} "Create a ${APP_NAME_EN} shortcut on your Desktop."
LangString STR_DESC_DESKTOP ${LANG_SIMPCHINESE} "在桌面创建 ${APP_NAME_ZH} 快捷方式。"

LangString STR_DESC_STARTMENU ${LANG_ENGLISH} "Create Start Menu entries for ${APP_NAME_EN}, Radiance Cascades GI mode, and Uninstaller."
LangString STR_DESC_STARTMENU ${LANG_SIMPCHINESE} "在开始菜单创建 ${APP_NAME_ZH}、Radiance Cascades 全局光照模式及卸载入口。"

LangString STR_DESC_ENV ${LANG_ENGLISH} "Append the install folder to HKCU\Environment\PATH and set DMRUN_CLIENT_HOME so dmrun-client works from any terminal."
LangString STR_DESC_ENV ${LANG_SIMPCHINESE} "将安装目录加入用户 PATH 并设置 DMRUN_CLIENT_HOME，打开终端即可直接运行 dmrun-client。"

LangString STR_DESC_PROTO ${LANG_ENGLISH} "Allow browser links starting with dmrun:// or dmruns:// to launch ${APP_NAME_EN} directly."
LangString STR_DESC_PROTO ${LANG_SIMPCHINESE} "允许浏览器或聊天软件中的 dmrun:// 与 dmruns:// 链接直接拉起 ${APP_NAME_ZH}。"

LangString STR_WV2_FOUND ${LANG_ENGLISH} "Microsoft Edge WebView2 Runtime detected"
LangString STR_WV2_FOUND ${LANG_SIMPCHINESE} "检测到系统已安装 Microsoft Edge WebView2 运行时"

LangString STR_WV2_MISSING ${LANG_ENGLISH} "Microsoft Edge WebView2 Runtime was not detected."
LangString STR_WV2_MISSING ${LANG_SIMPCHINESE} "未检测到 Microsoft Edge WebView2 运行时。"

LangString STR_WV2_PROMPT ${LANG_ENGLISH} "Microsoft Edge WebView2 Runtime is required for the native in-game UI but was not found on this system.$\r$\n$\r$\nDownload and install the official Microsoft Evergreen WebView2 Runtime now?"
LangString STR_WV2_PROMPT ${LANG_SIMPCHINESE} "原生客户端界面依赖 Microsoft Edge WebView2 运行时，当前系统尚未检测到。$\r$\n$\r$\n是否立即下载并安装微软官方 Evergreen WebView2 运行时？"

LangString STR_WV2_DOWNLOADING ${LANG_ENGLISH} "Downloading Microsoft Edge WebView2 Evergreen Bootstrapper..."
LangString STR_WV2_DOWNLOADING ${LANG_SIMPCHINESE} "正在下载微软官方 WebView2 运行时引导程序..."

LangString STR_WV2_INSTALLING ${LANG_ENGLISH} "Installing Microsoft Edge WebView2 Runtime..."
LangString STR_WV2_INSTALLING ${LANG_SIMPCHINESE} "正在安装 Microsoft Edge WebView2 运行时..."

LangString STR_WV2_FALLBACK ${LANG_ENGLISH} "Automatic WebView2 download failed. Please install Microsoft Edge WebView2 Runtime from: ${WEBVIEW2_INFO_URL}"
LangString STR_WV2_FALLBACK ${LANG_SIMPCHINESE} "自动下载 WebView2 运行时失败，请稍后手动访问官网安装：${WEBVIEW2_INFO_URL}"

LangString STR_SHORTCUT_NAME ${LANG_ENGLISH} "${APP_NAME_EN}"
LangString STR_SHORTCUT_NAME ${LANG_SIMPCHINESE} "${APP_NAME_ZH}"

LangString STR_SHORTCUT_DESC ${LANG_ENGLISH} "${APP_NAME_EN}"
LangString STR_SHORTCUT_DESC ${LANG_SIMPCHINESE} "${APP_NAME_ZH}"

LangString STR_SHORTCUT_GI_NAME ${LANG_ENGLISH} "${APP_NAME_EN} (Radiance Cascades GI)"
LangString STR_SHORTCUT_GI_NAME ${LANG_SIMPCHINESE} "${APP_NAME_ZH}（Radiance Cascades 全局光照）"

LangString STR_SHORTCUT_GI_DESC ${LANG_ENGLISH} "${APP_NAME_EN} (2D Radiance Cascades GI)"
LangString STR_SHORTCUT_GI_DESC ${LANG_SIMPCHINESE} "${APP_NAME_ZH}（2D Radiance Cascades 全局光照）"

LangString STR_UNINST_SHORTCUT ${LANG_ENGLISH} "Uninstall ${APP_NAME_EN}"
LangString STR_UNINST_SHORTCUT ${LANG_SIMPCHINESE} "卸载 ${APP_NAME_ZH}"

; ============================================================================
; Helper Macros & Functions
; ============================================================================

!macro BroadcastSystemChanges
  ; Notify Explorer and future shells that HKCU\Environment changed
  System::Call 'user32::SendMessageTimeoutW(p 0xFFFF, i ${WM_SETTINGCHANGE}, p 0, w "Environment", i ${SMTO_ABORTIFHUNG}, i 5000, *p .r0)'
  ; Notify Explorer that icons / URI protocol associations changed
  System::Call 'shell32::SHChangeNotify(i ${SHCNE_ASSOCCHANGED}, i 0, p 0, p 0)'
!macroend

; Wait briefly for a still-exiting process to unlock an executable/DLL before overwriting.
; If it remains locked (for example during an in-place silent update), move the running
; image aside to `*.old` (allowed on Windows for loaded binaries) and schedule deletion on
; reboot so the new version is ALWAYS installed cleanly on the first attempt.
Function PrepareReplaceLockedFileFn
  Exch $R0
  Push $0
  Push $1
  Delete "$R0.old"
  IfFileExists "$R0" 0 _dmrun_ready
    StrCpy $1 0
    _dmrun_wait:
      ClearErrors
      FileOpen $0 "$R0" a
      IfErrors _dmrun_locked
        FileClose $0
        Goto _dmrun_ready
    _dmrun_locked:
      IntOp $1 $1 + 1
      IntCmp $1 8 _dmrun_rename 0 _dmrun_rename
      Sleep 500
      Goto _dmrun_wait
    _dmrun_rename:
      ClearErrors
      Rename "$R0" "$R0.old"
      IfErrors _dmrun_ready
      Delete /REBOOTOK "$R0.old"
  _dmrun_ready:
  Pop $1
  Pop $0
  Pop $R0
FunctionEnd

!macro PrepareReplaceLockedFile TARGET_PATH
  Push "${TARGET_PATH}"
  Call PrepareReplaceLockedFileFn
!macroend

; Safely append $INSTDIR to HKCU\Environment\PATH without NSIS 1024-char truncation.
; Passes $INSTDIR via environment variable DMRUN_PATH_TARGET to avoid any shell escaping
; issues with spaces, quotes, or Unicode characters, preserves REG_EXPAND_SZ, and is idempotent.
Function AddDirToUserPath
  Push $0
  Push $1
  System::Call 'kernel32::SetEnvironmentVariableW(w "DMRUN_PATH_TARGET", w "$INSTDIR")'
  nsExec::ExecToStack `"$WINDIR\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -Command "$$t=$$env:DMRUN_PATH_TARGET.TrimEnd('\');$$k=[Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment');$$n=($$k.GetValueNames()|?{$$_ -ieq 'PATH'}|select -First 1);if(!$$n){$$n='Path'};$$c=[string]$$k.GetValue($$n,'',[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames);$$p=@($$c -split ';'|?{$$_});if(!($$p|?{$$_.Trim().TrimEnd('\') -ieq $$t})){$$k.SetValue($$n,(($$p+$$t)-join ';'),[Microsoft.Win32.RegistryValueKind]::ExpandString)};$$k.Close()"`
  Pop $0
  Pop $1
  System::Call 'kernel32::SetEnvironmentVariableW(w "DMRUN_PATH_TARGET", p 0)'
  ${If} $0 != 0
    DetailPrint "Warning: PowerShell PATH update exited $0 ($1); attempting direct fallback"
    ClearErrors
    ReadRegStr $1 HKCU "Environment" "Path"
    ${IfNot} ${Errors}
      StrLen $0 $1
      ${If} $0 == 0
        WriteRegExpandStr HKCU "Environment" "Path" "$INSTDIR"
      ${ElseIf} $0 < 800
        WriteRegExpandStr HKCU "Environment" "Path" "$1;$INSTDIR"
      ${EndIf}
    ${Else}
      WriteRegExpandStr HKCU "Environment" "Path" "$INSTDIR"
    ${EndIf}
  ${EndIf}
  Pop $1
  Pop $0
FunctionEnd

; Surgically remove $INSTDIR from HKCU\Environment\PATH (case-insensitive, trailing-slash safe,
; preserves all unrelated PATH entries and REG_EXPAND_SZ, >1024-char safe).
Function un.RemoveDirFromUserPath
  Push $0
  Push $1
  System::Call 'kernel32::SetEnvironmentVariableW(w "DMRUN_PATH_TARGET", w "$INSTDIR")'
  nsExec::ExecToStack `"$WINDIR\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -Command "$$t=$$env:DMRUN_PATH_TARGET.TrimEnd('\');$$k=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment',$$true);if($$k){$$n=($$k.GetValueNames()|?{$$_ -ieq 'PATH'}|select -First 1);if($$n){$$c=[string]$$k.GetValue($$n,'',[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames);$$o=@($$c -split ';'|?{$$_});$$r=@($$o|?{$$_.Trim().TrimEnd('\') -ine $$t});if($$r.Count -ne $$o.Count){if($$r.Count -eq 0){$$k.DeleteValue($$n,$$false)}else{$$k.SetValue($$n,($$r -join ';'),[Microsoft.Win32.RegistryValueKind]::ExpandString)}}};$$k.Close()}"`
  Pop $0
  Pop $1
  System::Call 'kernel32::SetEnvironmentVariableW(w "DMRUN_PATH_TARGET", p 0)'
  Pop $1
  Pop $0
FunctionEnd

; Check Microsoft Edge WebView2 Evergreen Runtime registry keys (machine WOW6432Node,
; machine native, and per-user). Skips immediately with zero network traffic when present.
Function CheckWebView2Runtime
  Push $0
  Push $1

  ClearErrors
  ReadRegStr $0 HKLM "SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\${WEBVIEW2_CLIENT_GUID}" "pv"
  ${If} $0 == ""
  ${OrIf} $0 == "0.0.0.0"
    ClearErrors
    ReadRegStr $0 HKLM "SOFTWARE\Microsoft\EdgeUpdate\Clients\${WEBVIEW2_CLIENT_GUID}" "pv"
  ${EndIf}
  ${If} $0 == ""
  ${OrIf} $0 == "0.0.0.0"
    ClearErrors
    ReadRegStr $0 HKCU "Software\Microsoft\EdgeUpdate\Clients\${WEBVIEW2_CLIENT_GUID}" "pv"
  ${EndIf}

  ${If} $0 != ""
  ${AndIf} $0 != "0.0.0.0"
    DetailPrint "$(STR_WV2_FOUND): $0"
    Goto wv2_done
  ${EndIf}

  DetailPrint "$(STR_WV2_MISSING)"
  IfSilent wv2_done

  MessageBox MB_YESNO|MB_ICONINFORMATION "$(STR_WV2_PROMPT)" IDNO wv2_done
  DetailPrint "$(STR_WV2_DOWNLOADING)"
  InitPluginsDir
  nsExec::ExecToStack `"$WINDIR\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -Command "[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; Invoke-WebRequest -UseBasicParsing -Uri '${WEBVIEW2_BOOTSTRAPPER_URL}' -OutFile '$PLUGINSDIR\MicrosoftEdgeWebview2Setup.exe'"`
  Pop $0
  Pop $1
  ${If} $0 == 0
  ${AndIf} ${FileExists} "$PLUGINSDIR\MicrosoftEdgeWebview2Setup.exe"
    DetailPrint "$(STR_WV2_INSTALLING)"
    ExecWait '"$PLUGINSDIR\MicrosoftEdgeWebview2Setup.exe" /silent /install' $0
    Delete "$PLUGINSDIR\MicrosoftEdgeWebview2Setup.exe"
  ${Else}
    MessageBox MB_OK|MB_ICONEXCLAMATION "$(STR_WV2_FALLBACK)"
    ExecShell "open" "${WEBVIEW2_INFO_URL}"
  ${EndIf}

wv2_done:
  Pop $1
  Pop $0
FunctionEnd

; ============================================================================
; Init Callbacks
; ============================================================================

Function .onInit
  SetRegView 64
  SetShellVarContext current
  ${Unless} ${RunningX64}
    IfSilent +2
    MessageBox MB_OK|MB_ICONSTOP "$(STR_ERR_X64)"
    Abort
  ${EndUnless}
FunctionEnd

Function un.onInit
  SetRegView 64
  SetShellVarContext current
FunctionEnd

; ============================================================================
; Install Sections
; ============================================================================

Section "$(STR_SEC_CORE)" SecCore
  SectionIn RO
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  SetOverwrite on

  ; Core executable & icon (required at compile time)
  !insertmacro PrepareReplaceLockedFile "$INSTDIR\${APP_EXE}"
  File "${STAGE_DIR}${HOST_SEP}${APP_EXE}"
  File "/oname=${APP_ICO_NAME}" "${ICON_FILE}"

  ; WebView2Loader.dll (bundled for GNU/MinGW builds; optional for MSVC static builds)
  !if /FileExists "${STAGE_DIR}${HOST_SEP}WebView2Loader.dll"
    !insertmacro PrepareReplaceLockedFile "$INSTDIR\WebView2Loader.dll"
    File "${STAGE_DIR}${HOST_SEP}WebView2Loader.dll"
  !endif

  ; Convenience launchers & package metadata (if present in staged directory)
  !if /FileExists "${STAGE_DIR}${HOST_SEP}run-dmrun-client.bat"
    File "${STAGE_DIR}${HOST_SEP}run-dmrun-client.bat"
  !endif
  !if /FileExists "${STAGE_DIR}${HOST_SEP}run-dmrun-client-gi.bat"
    File "${STAGE_DIR}${HOST_SEP}run-dmrun-client-gi.bat"
  !endif
  !if /FileExists "${STAGE_DIR}${HOST_SEP}README.txt"
    File "${STAGE_DIR}${HOST_SEP}README.txt"
  !endif
  !if /FileExists "${STAGE_DIR}${HOST_SEP}manifest.json"
    File "${STAGE_DIR}${HOST_SEP}manifest.json"
  !endif
  !if /FileExists "${STAGE_DIR}${HOST_SEP}SHA256SUMS.txt"
    File "${STAGE_DIR}${HOST_SEP}SHA256SUMS.txt"
  !endif

  ; Optional community/test launcher presets (if provided via -DPRESETS_FILE or staged)
  !ifdef PRESETS_FILE
    !if /FileExists "${PRESETS_FILE}"
      File "/oname=launcher-presets.json" "${PRESETS_FILE}"
    !endif
  !else
    !if /FileExists "${STAGE_DIR}${HOST_SEP}launcher-presets.json"
      File "${STAGE_DIR}${HOST_SEP}launcher-presets.json"
    !endif
  !endif

  ; Application assets & native-shell WebView bundle
  SetOutPath "$INSTDIR\assets"
  File "${STAGE_DIR}${HOST_SEP}assets${HOST_SEP}app-icon.png"
  !if /FileExists "${STAGE_DIR}${HOST_SEP}assets${HOST_SEP}hero-station.png"
    File "${STAGE_DIR}${HOST_SEP}assets${HOST_SEP}hero-station.png"
  !endif

  SetOutPath "$INSTDIR\assets\native-shell"
  File /r "${STAGE_DIR}${HOST_SEP}assets${HOST_SEP}native-shell${HOST_SEP}*"

  ; Restore $OUTDIR to $INSTDIR before creating shortcuts or uninstaller
  SetOutPath "$INSTDIR"

  ; Write uninstaller
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  ; Register Windows Add/Remove Programs (HKCU)
  WriteRegStr HKCU "${UNINST_REG_KEY}" "DisplayName" "$(STR_APP_NAME)"
  WriteRegStr HKCU "${UNINST_REG_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "${UNINST_REG_KEY}" "Publisher" "${APP_PUBLISHER}"
  WriteRegStr HKCU "${UNINST_REG_KEY}" "DisplayIcon" "$INSTDIR\${APP_ICO_NAME},0"
  WriteRegStr HKCU "${UNINST_REG_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_REG_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINST_REG_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegStr HKCU "${UNINST_REG_KEY}" "URLInfoAbout" "${APP_URL}"
  WriteRegDWORD HKCU "${UNINST_REG_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_REG_KEY}" "NoRepair" 1

  ; Verify Microsoft Edge WebView2 Runtime presence (instant skip if already present)
  Call CheckWebView2Runtime
SectionEnd

Section "$(STR_SEC_ENGINE)" SecEngine
  SetShellVarContext current
  SetOverwrite on

  ; Local DMRun server/studio engine binary (when present in staged payload or via -DENGINE_EXE)
  !ifdef ENGINE_EXE
    !if /FileExists "${ENGINE_EXE}"
      SetOutPath "$INSTDIR"
      !insertmacro PrepareReplaceLockedFile "$INSTDIR\dmrun.exe"
      File "/oname=dmrun.exe" "${ENGINE_EXE}"
    !endif
  !else
    !if /FileExists "${STAGE_DIR}${HOST_SEP}dmrun.exe"
      SetOutPath "$INSTDIR"
      !insertmacro PrepareReplaceLockedFile "$INSTDIR\dmrun.exe"
      File "${STAGE_DIR}${HOST_SEP}dmrun.exe"
    !endif
  !endif

  ; Studio web UI bundle (studio\dist\*) so Studio works out of the box
  !ifdef STUDIO_DIST_DIR
    !if /FileExists "${STUDIO_DIST_DIR}${HOST_SEP}index.html"
      SetOutPath "$INSTDIR\studio\dist"
      File /r "${STUDIO_DIST_DIR}${HOST_SEP}*"
    !endif
  !else
    !if /FileExists "${STAGE_DIR}${HOST_SEP}studio${HOST_SEP}dist${HOST_SEP}index.html"
      SetOutPath "$INSTDIR\studio\dist"
      File /r "${STAGE_DIR}${HOST_SEP}studio${HOST_SEP}dist${HOST_SEP}*"
    !endif
  !endif

  ; Minimal Web Client bundle (client\index.html + client\dist\*) for local Live Mapping playtests
  !if /FileExists "${STAGE_DIR}${HOST_SEP}client${HOST_SEP}index.html"
    SetOutPath "$INSTDIR\client"
    File /r "${STAGE_DIR}${HOST_SEP}client${HOST_SEP}*"
  !endif

  ; Bundled starter station workspace (examples\station-starter\*) for out-of-the-box Studio & Live Mapping
  !if /FileExists "${STAGE_DIR}${HOST_SEP}examples${HOST_SEP}station-starter${HOST_SEP}station.dme"
    SetOutPath "$INSTDIR\examples\station-starter"
    File /r "${STAGE_DIR}${HOST_SEP}examples${HOST_SEP}station-starter${HOST_SEP}*"
  !endif

  SetOutPath "$INSTDIR"
SectionEnd

Section "$(STR_SEC_DESKTOP)" SecDesktop
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  CreateShortcut "$DESKTOP\$(STR_SHORTCUT_NAME).lnk" \
    "$INSTDIR\${APP_EXE}" \
    "" \
    "$INSTDIR\${APP_ICO_NAME}" \
    0 \
    SW_SHOWNORMAL \
    "" \
    "$(STR_SHORTCUT_DESC)"
SectionEnd

Section "$(STR_SEC_STARTMENU)" SecStartMenu
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  CreateDirectory "$SMPROGRAMS\$(STR_SHORTCUT_NAME)"
  CreateShortcut "$SMPROGRAMS\$(STR_SHORTCUT_NAME)\$(STR_SHORTCUT_NAME).lnk" \
    "$INSTDIR\${APP_EXE}" \
    "" \
    "$INSTDIR\${APP_ICO_NAME}" \
    0 \
    SW_SHOWNORMAL \
    "" \
    "$(STR_SHORTCUT_DESC)"
  CreateShortcut "$SMPROGRAMS\$(STR_SHORTCUT_NAME)\$(STR_SHORTCUT_GI_NAME).lnk" \
    "$INSTDIR\${APP_EXE}" \
    "--radiance-cascades" \
    "$INSTDIR\${APP_ICO_NAME}" \
    0 \
    SW_SHOWNORMAL \
    "" \
    "$(STR_SHORTCUT_GI_DESC)"
  CreateShortcut "$SMPROGRAMS\$(STR_SHORTCUT_NAME)\$(STR_UNINST_SHORTCUT).lnk" \
    "$INSTDIR\Uninstall.exe" \
    "" \
    "$INSTDIR\${APP_ICO_NAME}" \
    0 \
    SW_SHOWNORMAL \
    "" \
    "$(STR_UNINST_SHORTCUT)"
SectionEnd

Section "$(STR_SEC_ENV)" SecEnv
  Call AddDirToUserPath
  WriteRegStr HKCU "Environment" "DMRUN_CLIENT_HOME" "$INSTDIR"
SectionEnd

Section "$(STR_SEC_PROTO)" SecProto
  ; Register dmrun:// protocol handler (HKCU\Software\Classes\dmrun)
  WriteRegStr HKCU "Software\Classes\dmrun" "" "URL:DMRun Station Protocol"
  WriteRegStr HKCU "Software\Classes\dmrun" "URL Protocol" ""
  WriteRegStr HKCU "Software\Classes\dmrun\DefaultIcon" "" '"$INSTDIR\${APP_ICO_NAME}",0'
  WriteRegStr HKCU "Software\Classes\dmrun\shell\open\command" "" '"$INSTDIR\${APP_EXE}" "%1"'

  ; Register dmruns:// secure protocol handler (HKCU\Software\Classes\dmruns)
  WriteRegStr HKCU "Software\Classes\dmruns" "" "URL:DMRun Secure Station Protocol"
  WriteRegStr HKCU "Software\Classes\dmruns" "URL Protocol" ""
  WriteRegStr HKCU "Software\Classes\dmruns\DefaultIcon" "" '"$INSTDIR\${APP_ICO_NAME}",0'
  WriteRegStr HKCU "Software\Classes\dmruns\shell\open\command" "" '"$INSTDIR\${APP_EXE}" "%1"'
SectionEnd

Section -PostInstall
  ; Compute final installed size in KB (including optional SecEngine) for Add/Remove Programs
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINST_REG_KEY}" "EstimatedSize" "$0"
  !insertmacro BroadcastSystemChanges
SectionEnd

; --- Component descriptions ---
!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecCore} "$(STR_DESC_CORE)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecEngine} "$(STR_DESC_ENGINE)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "$(STR_DESC_DESKTOP)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecStartMenu} "$(STR_DESC_STARTMENU)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecEnv} "$(STR_DESC_ENV)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecProto} "$(STR_DESC_PROTO)"
!insertmacro MUI_FUNCTION_DESCRIPTION_END

; ============================================================================
; Uninstaller Section
; ============================================================================

Section "Uninstall"
  SetShellVarContext current

  ; 1. Remove Desktop & Start Menu shortcuts (clean both EN & ZH localized names)
  Delete "$DESKTOP\${APP_NAME_EN}.lnk"
  Delete "$DESKTOP\${APP_NAME_ZH}.lnk"

  Delete "$SMPROGRAMS\${APP_NAME_EN}\${APP_NAME_EN}.lnk"
  Delete "$SMPROGRAMS\${APP_NAME_EN}\${APP_NAME_EN} (Radiance Cascades GI).lnk"
  Delete "$SMPROGRAMS\${APP_NAME_EN}\Uninstall ${APP_NAME_EN}.lnk"
  RMDir "$SMPROGRAMS\${APP_NAME_EN}"

  Delete "$SMPROGRAMS\${APP_NAME_ZH}\${APP_NAME_ZH}.lnk"
  Delete "$SMPROGRAMS\${APP_NAME_ZH}\${APP_NAME_ZH}（Radiance Cascades 全局光照）.lnk"
  Delete "$SMPROGRAMS\${APP_NAME_ZH}\卸载 ${APP_NAME_ZH}.lnk"
  RMDir "$SMPROGRAMS\${APP_NAME_ZH}"

  ; 2. Remove $INSTDIR from HKCU\Environment\PATH (surgical, preserves all other entries)
  Call un.RemoveDirFromUserPath

  ; 3. Remove HKCU\Environment\DMRUN_CLIENT_HOME if it points to this installation
  ClearErrors
  ReadRegStr $0 HKCU "Environment" "DMRUN_CLIENT_HOME"
  ${If} $0 == "$INSTDIR"
  ${OrIf} $0 == "$INSTDIR\"
    DeleteRegValue HKCU "Environment" "DMRUN_CLIENT_HOME"
  ${EndIf}

  ; 4. Remove dmrun:// & dmruns:// URI protocol handlers if registered to this installation
  ClearErrors
  ReadRegStr $0 HKCU "Software\Classes\dmrun\shell\open\command" ""
  ${If} $0 == '"$INSTDIR\${APP_EXE}" "%1"'
  ${OrIf} $0 == ""
    DeleteRegKey HKCU "Software\Classes\dmrun"
  ${EndIf}

  ClearErrors
  ReadRegStr $0 HKCU "Software\Classes\dmruns\shell\open\command" ""
  ${If} $0 == '"$INSTDIR\${APP_EXE}" "%1"'
  ${OrIf} $0 == ""
    DeleteRegKey HKCU "Software\Classes\dmruns"
  ${EndIf}

  ; 5. Remove Windows Add/Remove Programs registry entry
  DeleteRegKey HKCU "${UNINST_REG_KEY}"

  ; 6. Remove installed files safely (never RMDir /r $INSTDIR blindly)
  RMDir /r "$INSTDIR\assets\native-shell"

  Delete "$INSTDIR\assets\app-icon.png"
  Delete "$INSTDIR\assets\hero-station.png"
  RMDir "$INSTDIR\assets"

  RMDir /r "$INSTDIR\studio\dist"
  RMDir "$INSTDIR\studio"

  RMDir /r "$INSTDIR\client"
  RMDir /r "$INSTDIR\examples\station-starter"
  RMDir "$INSTDIR\examples"

  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\dmrun.exe"
  Delete "$INSTDIR\launcher-presets.json"
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\${APP_ICO_NAME}"
  Delete "$INSTDIR\run-dmrun-client.bat"
  Delete "$INSTDIR\run-dmrun-client-gi.bat"
  Delete "$INSTDIR\README.txt"
  Delete "$INSTDIR\manifest.json"
  Delete "$INSTDIR\SHA256SUMS.txt"
  Delete "$INSTDIR\Uninstall.exe"

  ; Remove install directory only if now empty
  RMDir "$INSTDIR"

  ; 7. Broadcast environment & shell association updates
  !insertmacro BroadcastSystemChanges
SectionEnd
