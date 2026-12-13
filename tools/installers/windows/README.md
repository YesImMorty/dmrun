# DMRun Client Windows One-Click Installer

Builds `dist/installers/DMRun-Client-Setup-x86_64.exe` using NSIS 3.x (Unicode, MUI2, LZMA solid compression).

## Features Installed (Per-User, Zero UAC)

1. **Application Payload** (`%LOCALAPPDATA%\DMRunClient` default, optional custom install dir):
   - `dmrun-client.exe`, `WebView2Loader.dll`, `dmrun-client.ico`
   - `assets/app-icon.png`, `assets/hero-station.png`, `assets/native-shell/{index.html,app.js,style.css}`
   - `run-dmrun-client.bat`, `run-dmrun-client-gi.bat`, `README.txt`, `manifest.json`, `SHA256SUMS.txt`
   - `Uninstall.exe`
2. **Shortcuts**:
   - Desktop: `%USERPROFILE%\Desktop\DMRun Client.lnk`
   - Start Menu: `DMRun Client\DMRun Client.lnk`, `DMRun Client (Radiance Cascades GI).lnk`, `Uninstall DMRun Client.lnk`
3. **Environment Variables**:
   - Appends install directory to `HKCU\Environment\PATH` (idempotent, preserves `REG_EXPAND_SZ`, safe for `PATH > 1024` chars, cleanly removed on uninstall)
   - Sets `HKCU\Environment\DMRUN_CLIENT_HOME`
   - Broadcasts `WM_SETTINGCHANGE` (`"Environment"`) and `SHChangeNotify(SHCNE_ASSOCCHANGED)`
4. **URI Protocol Handlers**:
   - `HKCU\Software\Classes\dmrun` -> `"<INSTDIR>\dmrun-client.exe" "%1"`
   - `HKCU\Software\Classes\dmruns` -> `"<INSTDIR>\dmrun-client.exe" "%1"`
5. **Add/Remove Programs & WebView2 Check**:
   - Registers `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\DMRunClient`
   - Checks Microsoft Edge WebView2 Evergreen Runtime registry keys; skips immediately when installed (default on Windows 11), or offers the official Microsoft Evergreen Bootstrapper when missing.

## Build Commands

### On Windows (PowerShell 5.1 / 7+)

```powershell
# Full build (portable payload + .ico + NSIS installer)
.\tools\build-installer-windows.ps1

# Or via package-client-windows.ps1 directly
.\tools\package-client-windows.ps1 -Profile release -BuildInstaller

# Compile from an existing staged Windows payload directory
.\tools\build-installer-windows.ps1 -SkipPackage -StageDir .\dist\client-windows\dmrun-client-windows-x86_64
```

### On Linux / NixOS (Cross-Compile Installer from Staged Windows Payload)

```sh
tools/build-installer-windows.sh --stage-dir dist/client-windows/dmrun-client-windows-x86_64
# Or from a staged zip archive:
tools/build-installer-windows.sh --zip dist/client-windows/dmrun-client-windows-x86_64.zip
```

## Silent Install & Uninstall

```powershell
# Silent install to default %LOCALAPPDATA%\DMRunClient
.\DMRun-Client-Setup-x86_64.exe /S

# Silent install to custom directory (/D= must be last and unquoted per NSIS spec)
.\DMRun-Client-Setup-x86_64.exe /S /D=C:\Custom\DMRunClient

# Silent uninstall (removes files, shortcuts, PATH entry, env var, URI handlers, ARP key)
& "$env:LOCALAPPDATA\DMRunClient\Uninstall.exe" /S
```
