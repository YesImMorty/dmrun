# Build and package a self-contained portable Windows x86_64 distribution of dmrun-client.
#
# From a Windows checkout (PowerShell 5.1 or PowerShell 7+):
#   .\tools\package-client-windows.ps1 [-OutDir C:\out\client] [-Profile release|fast-release] `
#       [-Features default|none|webview,audio] [-Target x86_64-pc-windows-gnu|x86_64-pc-windows-msvc] `
#       [-WithEngine | -NoEngine] [-BuildEngine] [-EngineExe path\to\dmrun.exe] `
#       [-StudioDistDir studio\dist] [-NoStudio] [-PresetsFile path\to\launcher-presets.json] `
#       [-BuildInstaller] [-InstallerOutDir dist\installers] `
#       [-PreviousExe path\to\old\dmrun-client.exe] [-PreviousVersion 0.1.2] [-DeltaTool path\to\dmrun-delta.exe] [-DeltaOutDir dist\installers]
#
# Notes:
#   - Windows 11 ships with WebView2 Runtime & WASAPI out of the box (no external SDK installs).
#   - Default features enable hardware-composited DirectComposition WebView2 + WASAPI audio.
#   - On x86_64-pc-windows-gnu (MinGW), automatically locates and bundles official x64/WebView2Loader.dll
#     from Cargo's webview2-com-sys build artifacts alongside dmrun-client.exe.
#   - Bundles client/dist/native-shell/ into assets/native-shell/ and studio/dist/ into studio/dist/ when built.
#   - Bundles a stripped dmrun.exe alongside dmrun-client.exe by default when present (or built via -BuildEngine),
#     and optionally bundles launcher-presets.json when -PresetsFile is supplied.
[CmdletBinding()]
param(
    [string] $OutDir = (Join-Path $PSScriptRoot '..\dist\client-windows'),
    [ValidateSet('release', 'fast-release')]
    [string] $Profile = 'release',
    [string] $Features = 'default',
    [ValidateSet('', 'x86_64-pc-windows-gnu', 'x86_64-pc-windows-msvc')]
    [string] $Target = '',
    [string] $TargetDir = '',
    [string] $Exe = '',
    [string] $WebView2LoaderDll = '',
    [string[]] $RuntimeDll = @(),
    [switch] $WithEngine,
    [switch] $NoEngine,
    [switch] $BuildEngine,
    [string] $EngineExe = '',
    [switch] $NoStrip,
    [switch] $NoStudio,
    [string] $StudioDistDir = '',
    [string] $PresetsFile = '',
    [switch] $BuildInstaller,
    [string] $InstallerOutDir = (Join-Path $PSScriptRoot '..\dist\installers'),
    [string] $Makensis = '',
    [string] $PreviousExe = '',
    [string] $PreviousVersion = '',
    [string] $DeltaTool = '',
    [string] $DeltaOutDir = ''
)

$ErrorActionPreference = 'Stop'

$root = (Get-Item -LiteralPath $PSScriptRoot).Parent.FullName
$clientDir = Join-Path $root 'native-client'
$manifestToml = Join-Path $clientDir 'Cargo.toml'
if (!(Test-Path -LiteralPath $manifestToml -PathType Leaf)) {
    throw "Missing native-client manifest: $manifestToml"
}

$outRoot = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutDir)
$pkgName = 'dmrun-client-windows-x86_64'
$portableDir = Join-Path $outRoot $pkgName
$zipPath = Join-Path $outRoot "$pkgName.zip"

# Parse package version from native-client/Cargo.toml.
$pkgVersion = $null
$inPkg = $false
foreach ($line in (Get-Content -LiteralPath $manifestToml -Encoding UTF8)) {
    $trimmed = $line.Trim()
    if ($trimmed.StartsWith('[')) {
        $inPkg = ($trimmed -eq '[package]')
        continue
    }
    if ($inPkg -and $trimmed -match '^version\s*=\s*"([^"]+)"') {
        $pkgVersion = $Matches[1]
        break
    }
}
if (!$pkgVersion) { throw "Failed to parse version from $manifestToml" }

$useDefaultFeatures = $false
$featureList = @()
$featuresTrim = if ($Features) { $Features.Trim() } else { 'default' }
if ($featuresTrim -ieq 'default' -or $featuresTrim -eq '') {
    $useDefaultFeatures = $true
    $featureList = @('webview', 'audio')
} elseif ($featuresTrim -ieq 'none' -or $featuresTrim -ieq 'off') {
    $useDefaultFeatures = $false
    $featureList = @()
} else {
    $useDefaultFeatures = $false
    foreach ($item in ($featuresTrim -split ',')) {
        $f = $item.Trim()
        if ($f) { $featureList += $f }
    }
}
$resolvedFeatures = ($featureList -join ',')
$webviewEnabled = ($featureList -contains 'webview')

$resolvedTarget = $Target
if (!$resolvedTarget) {
    $rustcHost = (& rustc.exe -vV 2>$null | Select-String '^host:\s*(.+)$')
    if ($rustcHost) {
        $resolvedTarget = $rustcHost.Matches[0].Groups[1].Value.Trim()
    } else {
        $resolvedTarget = 'x86_64-pc-windows-gnu'
    }
}

$effectiveTargetDir = if ($TargetDir) {
    $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($TargetDir)
} elseif ($env:CARGO_TARGET_DIR) {
    $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($env:CARGO_TARGET_DIR)
} else {
    Join-Path $clientDir 'target'
}

if ($Exe) {
    $Exe = (Get-Item -LiteralPath $Exe).FullName
} else {
    $hasClientLock = Test-Path -LiteralPath (Join-Path $clientDir 'Cargo.lock') -PathType Leaf
    $cargoArgs = @('build')
    if ($hasClientLock) {
        $cargoArgs += '--locked'
    }
    $cargoArgs += @(
        '--manifest-path', $manifestToml,
        '--profile', $Profile,
        '--bin', 'dmrun-client',
        '--message-format=json-render-diagnostics'
    )
    if ($Target) {
        $cargoArgs += @('--target', $Target)
    }
    if (!$useDefaultFeatures) {
        $cargoArgs += '--no-default-features'
        if ($resolvedFeatures) {
            $cargoArgs += @('--features', $resolvedFeatures)
        }
    }

    $hadTargetDir = Test-Path Env:CARGO_TARGET_DIR
    $prevTargetDir = $env:CARGO_TARGET_DIR
    try {
        if ($TargetDir) {
            $env:CARGO_TARGET_DIR = $effectiveTargetDir
        }
        & cargo.exe @cargoArgs | ForEach-Object {
            if ($_ -and $_.TrimStart().StartsWith('{')) {
                $artifact = $_ | ConvertFrom-Json
                if ($artifact.reason -eq 'compiler-message' -and $artifact.message -and $artifact.message.rendered) {
                    [Console]::Error.Write($artifact.message.rendered)
                } elseif ($artifact.reason -eq 'compiler-artifact' -and $artifact.target.name -eq 'dmrun-client' -and $artifact.executable) {
                    $Exe = $artifact.executable
                }
            }
        }
        if ($LASTEXITCODE -ne 0) { throw "cargo build exited $LASTEXITCODE" }
    } finally {
        if ($TargetDir) {
            if ($hadTargetDir) {
                $env:CARGO_TARGET_DIR = $prevTargetDir
            } else {
                Remove-Item Env:CARGO_TARGET_DIR -ErrorAction SilentlyContinue
            }
        }
    }
}

if (!$Exe -or [IO.Path]::GetExtension($Exe) -ne '.exe' -or !(Test-Path -LiteralPath $Exe -PathType Leaf)) {
    throw "Expected a native Windows dmrun-client executable, got: $Exe"
}

# Locate official x64 WebView2Loader.dll when webview feature is enabled (required dynamically on GNU/MinGW).
$resolvedLoaderDll = $null
if ($WebView2LoaderDll) {
    if (!(Test-Path -LiteralPath $WebView2LoaderDll -PathType Leaf)) {
        throw "Specified -WebView2LoaderDll not found: $WebView2LoaderDll"
    }
    $resolvedLoaderDll = (Get-Item -LiteralPath $WebView2LoaderDll).FullName
} elseif ($webviewEnabled) {
    $exeDir = Split-Path -Parent $Exe
    $siblingLoader = Join-Path $exeDir 'WebView2Loader.dll'
    if (Test-Path -LiteralPath $siblingLoader -PathType Leaf) {
        $resolvedLoaderDll = $siblingLoader
    } else {
        $searchRoots = @()
        $profileBuildDir = Join-Path $exeDir 'build'
        if (Test-Path -LiteralPath $profileBuildDir -PathType Container) { $searchRoots += $profileBuildDir }
        if (Test-Path -LiteralPath $effectiveTargetDir -PathType Container) { $searchRoots += $effectiveTargetDir }
        $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
        $regSrc = Join-Path $cargoHome 'registry\src'
        if (Test-Path -LiteralPath $regSrc -PathType Container) { $searchRoots += $regSrc }

        foreach ($sr in $searchRoots) {
            $cand = Get-ChildItem -LiteralPath $sr -Recurse -Filter 'WebView2Loader.dll' -ErrorAction SilentlyContinue |
                Where-Object { $_.FullName -match '\\x64\\WebView2Loader\.dll$' } |
                Sort-Object LastWriteTimeUtc -Descending |
                Select-Object -First 1
            if ($cand) {
                $resolvedLoaderDll = $cand.FullName
                break
            }
        }
    }
    if (!$resolvedLoaderDll -and $resolvedTarget -like '*-gnu') {
        throw "webview feature requires x64/WebView2Loader.dll for $resolvedTarget, but none was found under $effectiveTargetDir or CARGO_HOME. Pass -WebView2LoaderDll <path>."
    }
}

$heroPng = Join-Path $clientDir 'assets\hero-station.png'
$iconPng = Join-Path $clientDir 'assets\app-icon.png'
foreach ($asset in @($heroPng, $iconPng)) {
    if (!(Test-Path -LiteralPath $asset -PathType Leaf)) {
        throw "Missing required client asset: $asset"
    }
}

# Optional built Native Shell web bundle (client/dist/native-shell/).
$nativeShellDist = Join-Path $root 'client\dist\native-shell'
$nativeShellFiles = @('index.html', 'app.js', 'style.css')
$hasNativeShell = $true
foreach ($sf in $nativeShellFiles) {
    if (!(Test-Path -LiteralPath (Join-Path $nativeShellDist $sf) -PathType Leaf)) {
        $hasNativeShell = $false
        break
    }
}

# Optional built Web Client bundle (client/index.html + client/dist/entry.js) for local `dmrun.exe` Live Mapping playtests.
$webClientRoot = Join-Path $root 'client'
$webClientIndex = Join-Path $webClientRoot 'index.html'
$webClientEntry = Join-Path $webClientRoot 'dist\entry.js'
$hasWebClient = (Test-Path -LiteralPath $webClientIndex -PathType Leaf) -and (Test-Path -LiteralPath $webClientEntry -PathType Leaf)

# Optional bundled starter station workspace (examples/station-starter/) for out-of-the-box Studio & Live Mapping.
$starterWorkspaceDir = Join-Path $root 'examples\station-starter'
$hasStarterWorkspace = Test-Path -LiteralPath (Join-Path $starterWorkspaceDir 'station.dme') -PathType Leaf

# Optional Studio web UI bundle (studio/dist/).
$resolvedStudioDist = if ($StudioDistDir) {
    $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($StudioDistDir)
} else {
    Join-Path $root 'studio\dist'
}
$hasStudioDist = $false
if (!$NoStudio) {
    if (Test-Path -LiteralPath (Join-Path $resolvedStudioDist 'index.html') -PathType Leaf) {
        $hasStudioDist = $true
    } elseif ($StudioDistDir) {
        throw "Specified -StudioDistDir is missing index.html: $resolvedStudioDist"
    }
}

# Optional launcher-presets.json (validated as JSON before staging).
$resolvedPresetsFile = $null
if ($PresetsFile) {
    $candPresets = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($PresetsFile)
    if (!(Test-Path -LiteralPath $candPresets -PathType Leaf)) {
        throw "Specified -PresetsFile not found: $PresetsFile"
    }
    try {
        Get-Content -LiteralPath $candPresets -Raw -Encoding UTF8 | ConvertFrom-Json | Out-Null
    } catch {
        throw "Specified -PresetsFile is not valid JSON ($candPresets): $_"
    }
    $resolvedPresetsFile = $candPresets
}

# Resolve optional local DMRun engine (dmrun.exe): enabled by default when present or -BuildEngine is passed.
$wantEngine = $true
if ($NoEngine) {
    $wantEngine = $false
} elseif ($PSBoundParameters.ContainsKey('WithEngine')) {
    $wantEngine = $WithEngine.IsPresent
}

$resolvedEngineExe = $null
if ($wantEngine) {
    if ($EngineExe) {
        $candEngine = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($EngineExe)
        if ([IO.Path]::GetExtension($candEngine) -ne '.exe' -or !(Test-Path -LiteralPath $candEngine -PathType Leaf)) {
            throw "Specified -EngineExe must be an existing Windows .exe file: $EngineExe"
        }
        $resolvedEngineExe = $candEngine
    } elseif ($BuildEngine) {
        $serverToml = Join-Path $root 'server\Cargo.toml'
        if (!(Test-Path -LiteralPath $serverToml -PathType Leaf)) {
            throw "Missing server manifest for -BuildEngine: $serverToml"
        }
        $hasRootLock = Test-Path -LiteralPath (Join-Path $root 'Cargo.lock') -PathType Leaf
        $engineCargoArgs = @('build')
        if ($hasRootLock) {
            $engineCargoArgs += '--locked'
        }
        $engineCargoArgs += @(
            '--manifest-path', $serverToml,
            '--profile', $Profile,
            '--bin', 'dmrun',
            '--message-format=json-render-diagnostics'
        )
        if ($Target) {
            $engineCargoArgs += @('--target', $Target)
        }
        $hadTargetDir = Test-Path Env:CARGO_TARGET_DIR
        $prevTargetDir = $env:CARGO_TARGET_DIR
        try {
            if ($TargetDir) {
                $env:CARGO_TARGET_DIR = $effectiveTargetDir
            }
            & cargo.exe @engineCargoArgs | ForEach-Object {
                if ($_ -and $_.TrimStart().StartsWith('{')) {
                    $artifact = $_ | ConvertFrom-Json
                    if ($artifact.reason -eq 'compiler-message' -and $artifact.message -and $artifact.message.rendered) {
                        [Console]::Error.Write($artifact.message.rendered)
                    } elseif ($artifact.reason -eq 'compiler-artifact' -and $artifact.target.name -eq 'dmrun' -and $artifact.executable) {
                        $resolvedEngineExe = $artifact.executable
                    }
                }
            }
            if ($LASTEXITCODE -ne 0) { throw "cargo build dmrun exited $LASTEXITCODE" }
        } finally {
            if ($TargetDir) {
                if ($hadTargetDir) {
                    $env:CARGO_TARGET_DIR = $prevTargetDir
                } else {
                    Remove-Item Env:CARGO_TARGET_DIR -ErrorAction SilentlyContinue
                }
            }
        }
        if (!$resolvedEngineExe -or !(Test-Path -LiteralPath $resolvedEngineExe -PathType Leaf)) {
            throw "cargo build dmrun succeeded but produced no dmrun.exe executable"
        }
    } else {
        $exeParent = Split-Path -Parent $Exe
        $engineCandidates = @((Join-Path $exeParent 'dmrun.exe'))
        if ($Target) {
            $engineCandidates += (Join-Path $effectiveTargetDir "$Target\$Profile\dmrun.exe")
            $engineCandidates += (Join-Path $root "target\$Target\$Profile\dmrun.exe")
            $engineCandidates += (Join-Path $root "target\$Target\release\dmrun.exe")
            $engineCandidates += (Join-Path $root "target\$Target\fast-release\dmrun.exe")
        }
        $engineCandidates += (Join-Path $effectiveTargetDir "$Profile\dmrun.exe")
        $engineCandidates += (Join-Path $root "target\$Profile\dmrun.exe")
        $engineCandidates += (Join-Path $root 'target\release\dmrun.exe')
        $engineCandidates += (Join-Path $root 'target\fast-release\dmrun.exe')
        $engineCandidates += (Join-Path $root "server\target\$Profile\dmrun.exe")
        $engineCandidates += (Join-Path $root 'server\target\release\dmrun.exe')
        foreach ($ec in $engineCandidates) {
            if ($ec -and (Test-Path -LiteralPath $ec -PathType Leaf)) {
                $resolvedEngineExe = (Get-Item -LiteralPath $ec).FullName
                break
            }
        }
        if (!$resolvedEngineExe) {
            Write-Output '[package-client-windows] dmrun.exe not found; skipping engine bundling (pass -EngineExe <path> or -BuildEngine to include)'
        }
    }
}

$utf8NoBom = [Text.UTF8Encoding]::new($false)
$id = [guid]::NewGuid().ToString('N')
$work = Join-Path ([IO.Path]::GetTempPath()) "dmrun-client-pkg-$id"
$stage = Join-Path $work $pkgName
$assetsDir = Join-Path $stage 'assets'
$pendingZip = Join-Path $outRoot "$id.tmp.zip"

try {
    [void][IO.Directory]::CreateDirectory($assetsDir)
    Copy-Item -LiteralPath $Exe -Destination (Join-Path $stage 'dmrun-client.exe')
    Copy-Item -LiteralPath $heroPng -Destination (Join-Path $assetsDir 'hero-station.png')
    Copy-Item -LiteralPath $iconPng -Destination (Join-Path $assetsDir 'app-icon.png')

    # Generate or copy multi-size dmrun-client.ico for shortcuts & NSIS installer.
    $stageIco = Join-Path $stage 'dmrun-client.ico'
    $makeIcoPy = Join-Path $PSScriptRoot 'installers\windows\make_ico.py'
    $prebuiltIco = Join-Path $PSScriptRoot 'installers\windows\dmrun-client.ico'
    $hasIcon = $false
    if (Test-Path -LiteralPath $makeIcoPy -PathType Leaf) {
        foreach ($pyName in @('python3', 'python', 'py')) {
            $pyCmd = Get-Command $pyName -ErrorAction SilentlyContinue
            if ($pyCmd) {
                $pyArgs = @()
                if ($pyName -eq 'py') { $pyArgs += '-3' }
                $pyArgs += @($makeIcoPy, $iconPng, $stageIco)
                & $pyCmd.Source @pyArgs | Out-Null
                if ($LASTEXITCODE -eq 0 -and (Test-Path -LiteralPath $stageIco -PathType Leaf)) {
                    $hasIcon = $true
                    break
                }
            }
        }
    }
    if (!$hasIcon -and (Test-Path -LiteralPath $prebuiltIco -PathType Leaf)) {
        Copy-Item -LiteralPath $prebuiltIco -Destination $stageIco
        $hasIcon = $true
    }

    if ($resolvedLoaderDll) {
        Copy-Item -LiteralPath $resolvedLoaderDll -Destination (Join-Path $stage 'WebView2Loader.dll')
    }

    if ($hasNativeShell) {
        $shellStageDir = Join-Path $assetsDir 'native-shell'
        [void][IO.Directory]::CreateDirectory($shellStageDir)
        Copy-Item -Path (Join-Path $nativeShellDist '*') -Destination $shellStageDir -Recurse -Force
    }

    $stagedWebClient = $false
    $stagedStarterWorkspace = $false
    if ($resolvedEngineExe) {
        $stagedEngine = Join-Path $stage 'dmrun.exe'
        Copy-Item -LiteralPath $resolvedEngineExe -Destination $stagedEngine
        if (!$NoStrip -and $resolvedTarget -like '*-gnu') {
            foreach ($stripTool in @('llvm-strip.exe', 'strip.exe', 'x86_64-w64-mingw32-strip.exe')) {
                $stripCmd = Get-Command $stripTool -ErrorAction SilentlyContinue
                if ($stripCmd) {
                    & $stripCmd.Source '--strip-unneeded' $stagedEngine 2>$null
                    if ($LASTEXITCODE -ne 0) {
                        & $stripCmd.Source $stagedEngine 2>$null
                    }
                    break
                }
            }
        }

        if ($hasWebClient) {
            $clientStageDir = Join-Path $stage 'client'
            $clientDistStageDir = Join-Path $clientStageDir 'dist'
            [void][IO.Directory]::CreateDirectory($clientDistStageDir)
            Copy-Item -LiteralPath $webClientIndex -Destination (Join-Path $clientStageDir 'index.html')
            Copy-Item -LiteralPath $webClientEntry -Destination (Join-Path $clientDistStageDir 'entry.js')
            foreach ($optDist in @('atlas-inflate.js', 'hero-station.webp')) {
                $srcOpt = Join-Path $webClientRoot "dist\$optDist"
                if (Test-Path -LiteralPath $srcOpt -PathType Leaf) {
                    Copy-Item -LiteralPath $srcOpt -Destination (Join-Path $clientDistStageDir $optDist)
                }
            }
            foreach ($optSub in @('brand', 'tracker')) {
                $srcSub = Join-Path $webClientRoot $optSub
                if (Test-Path -LiteralPath $srcSub -PathType Container) {
                    $dstSub = Join-Path $clientStageDir $optSub
                    [void][IO.Directory]::CreateDirectory($dstSub)
                    Copy-Item -Path (Join-Path $srcSub '*') -Destination $dstSub -Recurse -Force
                }
            }
            $stagedWebClient = $true
        }

        if ($hasStarterWorkspace) {
            $starterStageDir = Join-Path $stage 'examples\station-starter'
            [void][IO.Directory]::CreateDirectory($starterStageDir)
            foreach ($item in (Get-ChildItem -LiteralPath $starterWorkspaceDir -Force)) {
                if ($item.PSIsContainer -and ($item.Name -ieq 'data' -or $item.Name -ieq '.dmrun-cache')) {
                    continue
                }
                if (!$item.PSIsContainer -and $item.Extension -imatch '^\.(dmb|rsc|log|int|lk|sav)$') {
                    continue
                }
                Copy-Item -LiteralPath $item.FullName -Destination (Join-Path $starterStageDir $item.Name) -Recurse -Force
            }
            $stagedStarterWorkspace = $true
        }
    }

    if ($hasStudioDist) {
        $studioStageDir = Join-Path $stage 'studio\dist'
        [void][IO.Directory]::CreateDirectory($studioStageDir)
        Copy-Item -Path (Join-Path $resolvedStudioDist '*') -Destination $studioStageDir -Recurse -Force
    }

    if ($resolvedPresetsFile) {
        Copy-Item -LiteralPath $resolvedPresetsFile -Destination (Join-Path $stage 'launcher-presets.json')
    }

    foreach ($dll in $RuntimeDll) {
        if ([IO.Path]::GetExtension($dll) -ne '.dll' -or !(Test-Path -LiteralPath $dll -PathType Leaf)) {
            throw "Expected a runtime DLL file: $dll"
        }
        Copy-Item -LiteralPath $dll -Destination $stage
    }

    # Main Windows launcher supporting Classic mode, Radiance Cascades GI shortcut, and direct args.
    $launcherBat = @(
        '@echo off',
        'setlocal EnableExtensions',
        'set "SCRIPT_DIR=%~dp0"',
        'set "EXE=%SCRIPT_DIR%dmrun-client.exe"',
        'if not exist "%EXE%" (',
        '    echo [ERROR] dmrun-client.exe not found in "%SCRIPT_DIR%".',
        '    exit /b 1',
        ')',
        '',
        'if /I "%~1"=="--launcher-help" goto :usage',
        '',
        'set "CLIENT_ARGS="',
        ':parse_args',
        'if "%~1"=="" goto :run_client',
        'if /I "%~1"=="--classic" (',
        '    shift',
        '    goto :parse_args',
        ')',
        'if /I "%~1"=="--gi" (',
        '    set "CLIENT_ARGS=%CLIENT_ARGS% --radiance-cascades"',
        '    shift',
        '    goto :parse_args',
        ')',
        'set "CLIENT_ARGS=%CLIENT_ARGS% %1"',
        'shift',
        'goto :parse_args',
        '',
        ':run_client',
        '"%EXE%"%CLIENT_ARGS%',
        'exit /b %ERRORLEVEL%',
        '',
        ':usage',
        'echo DMRun Native Desktop Client Launcher (Windows)',
        'echo.',
        'echo   run-dmrun-client.bat                        Start Classic GPU client (DX12 + WebView2)',
        'echo   run-dmrun-client.bat --gi [URL]             Start with 2D Radiance Cascades GI',
        'echo   run-dmrun-client.bat --classic [URL]        Start Classic renderer and connect to URL',
        'echo   run-dmrun-client.bat https://server.host/   Connect directly to a DMRun server',
        'echo   run-dmrun-client-gi.bat [URL]               One-click Radiance Cascades GI shortcut',
        'exit /b 0'
    ) -join "`r`n"
    [IO.File]::WriteAllText((Join-Path $stage 'run-dmrun-client.bat'), ($launcherBat + "`r`n"), $utf8NoBom)

    # Dedicated one-click Radiance Cascades GI shortcut for Windows Explorer double-click.
    $launcherGiBat = @(
        '@echo off',
        'setlocal EnableExtensions',
        'call "%~dp0run-dmrun-client.bat" --gi %*',
        'exit /b %ERRORLEVEL%'
    ) -join "`r`n"
    [IO.File]::WriteAllText((Join-Path $stage 'run-dmrun-client-gi.bat'), ($launcherGiBat + "`r`n"), $utf8NoBom)

    $readmeTxt = @(
        "DMRun Client v$pkgVersion (Windows x86_64)",
        '=========================================================',
        '',
        '[中文快速上手]',
        '1. 双击运行:',
        '   - dmrun-client.exe         直接启动 DMRun 客户端（DX12 + WebView2 + WASAPI）',
        '   - run-dmrun-client.bat     经典模式启动脚本',
        '   - run-dmrun-client-gi.bat  开启 2D Radiance Cascades 实时全局光照（运行中按 F8 切换）',
        '',
        '2. 本地引擎与工坊（如随包提供）:',
        '   - dmrun.exe + studio/dist/ 随包放在同目录，可在客户端「本地与服主 / 工坊」中直接使用。',
        '',
        '3. 命令行直连服务器:',
        '   .\run-dmrun-client.bat https://your-dmrun-server.example.com/',
        '   .\run-dmrun-client.bat --gi http://127.0.0.1:8380/',
        '   .\dmrun-client.exe --version',
        '',
        '4. 完整性校验 (PowerShell):',
        '   Get-Content SHA256SUMS.txt | ForEach-Object {',
        '       $parts = $_ -split "\s+", 2',
        '       $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $parts[1]).Hash.ToLowerInvariant()',
        '       if ($actual -ne $parts[0]) { throw "SHA256 mismatch: $($parts[1])" }',
        '   }; "ALL OK"',
        '',
        '[English Quick Start]',
        '- Launch client:            dmrun-client.exe (or run-dmrun-client.bat [URL])',
        '- Radiance Cascades GI:     run-dmrun-client-gi.bat [URL]  (or press F8 in-game)',
        '- Local Engine & Studio:    dmrun.exe + studio/dist/ (when bundled) work out of the box.',
        '- Direct CLI:               dmrun-client.exe --help',
        '- Keep WebView2Loader.dll in the same directory as dmrun-client.exe.',
        '- WebView2 Runtime & WASAPI ship with Windows 11.',
        '',
        'Build metadata: see manifest.json'
    ) -join "`r`n"
    [IO.File]::WriteAllText((Join-Path $stage 'README.txt'), ($readmeTxt + "`r`n"), $utf8NoBom)

    $gitCommit = 'unknown'
    $gitShort = 'unknown'
    $gitDirty = $false
    try {
        $rev = (& git.exe -C $root rev-parse HEAD 2>$null)
        if ($LASTEXITCODE -eq 0 -and $rev) { $gitCommit = $rev.Trim() }
        $shortRev = (& git.exe -C $root rev-parse --short HEAD 2>$null)
        if ($LASTEXITCODE -eq 0 -and $shortRev) { $gitShort = $shortRev.Trim() }
        $statusOut = (& git.exe -C $root status --porcelain --untracked-files=no 2>$null)
        if ($LASTEXITCODE -eq 0 -and $statusOut) { $gitDirty = $true }
    } catch {}

    $rustcVersion = 'unknown'
    try {
        $rv = (& rustc.exe --version 2>$null)
        if ($LASTEXITCODE -eq 0 -and $rv) { $rustcVersion = $rv.Trim() }
    } catch {}

    $manifestFiles = @()
    $binarySize = 0
    $engineSize = 0
    $stagedFiles = Get-ChildItem -LiteralPath $stage -Recurse -File -Force |
        Sort-Object { $_.FullName.Substring($stage.Length + 1).Replace('\', '/') }
    foreach ($file in $stagedFiles) {
        $rel = $file.FullName.Substring($stage.Length + 1).Replace('\', '/')
        if ($rel -eq 'manifest.json' -or $rel -eq 'SHA256SUMS.txt') { continue }
        $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $file.FullName).Hash.ToLowerInvariant()
        if ($rel -eq 'dmrun-client.exe') { $binarySize = [int64]$file.Length }
        if ($rel -eq 'dmrun.exe') { $engineSize = [int64]$file.Length }
        $manifestFiles += [ordered]@{
            path = $rel
            size_bytes = [int64]$file.Length
            sha256 = $hash
        }
    }

    $manifestObj = [ordered]@{
        schema_version = 2
        package = 'dmrun-client'
        version = $pkgVersion
        platform = 'windows'
        arch = 'x86_64'
        target = $resolvedTarget
        git_commit = $gitCommit
        git_short = $gitShort
        git_dirty = $gitDirty
        built_at_utc = [DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ')
        profile = $Profile
        features = @($featureList)
        webview2_loader_bundled = [bool]$resolvedLoaderDll
        native_shell_bundled = $hasNativeShell
        engine_bundled = [bool]$resolvedEngineExe
        engine_size_bytes = $engineSize
        web_client_bundled = $stagedWebClient
        starter_workspace_bundled = $stagedStarterWorkspace
        studio_dist_bundled = $hasStudioDist
        presets_bundled = [bool]$resolvedPresetsFile
        icon_bundled = $hasIcon
        rustc_version = $rustcVersion
        binary_path = 'dmrun-client.exe'
        binary_size_bytes = $binarySize
        files = @($manifestFiles)
    }
    $manifestJson = ($manifestObj | ConvertTo-Json -Depth 5) + "`n"
    [IO.File]::WriteAllText((Join-Path $stage 'manifest.json'), $manifestJson, $utf8NoBom)

    # Generate SHA256SUMS.txt covering every packaged file including manifest.json.
    $sumLines = @()
    $allFiles = Get-ChildItem -LiteralPath $stage -Recurse -File -Force |
        Sort-Object { $_.FullName.Substring($stage.Length + 1).Replace('\', '/') }
    foreach ($file in $allFiles) {
        $rel = $file.FullName.Substring($stage.Length + 1).Replace('\', '/')
        if ($rel -eq 'SHA256SUMS.txt') { continue }
        $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $file.FullName).Hash.ToLowerInvariant()
        $sumLines += "$hash  $rel"
    }
    [IO.File]::WriteAllText((Join-Path $stage 'SHA256SUMS.txt'), (($sumLines -join "`n") + "`n"), $utf8NoBom)

    [void][IO.Directory]::CreateDirectory($outRoot)

    # Refresh portable directory cleanly.
    if (Test-Path -LiteralPath $portableDir) {
        Remove-Item -LiteralPath $portableDir -Recurse -Force
    }
    Copy-Item -LiteralPath $stage -Destination $portableDir -Recurse

    # Atomically create ZIP archive with POSIX forward-slash entry names.
    Add-Type -AssemblyName System.IO.Compression
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::Open($pendingZip, [IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($file in (Get-ChildItem -LiteralPath $stage -Recurse -File -Force | Sort-Object FullName)) {
            $entryName = $file.FullName.Substring($stage.Length + 1).Replace('\', '/')
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $file.FullName, $entryName)
        }
    } finally { $archive.Dispose() }

    if ([IO.File]::Exists($zipPath)) {
        [IO.File]::Replace($pendingZip, $zipPath, [System.Management.Automation.Language.NullString]::Value)
    } else {
        [IO.File]::Move($pendingZip, $zipPath)
    }

    $zipInfo = Get-Item -LiteralPath $zipPath
    $zipSha = (Get-FileHash -Algorithm SHA256 -LiteralPath $zipPath).Hash.ToLowerInvariant()
    Write-Output "[package-client-windows] portable_dir=$portableDir"
    Write-Output "[package-client-windows] webview2_loader=$(if ($resolvedLoaderDll) { $resolvedLoaderDll } else { '<static/none>' }) native_shell=$hasNativeShell engine=$(if ($resolvedEngineExe) { "$engineSize B" } else { 'false' }) web_client=$stagedWebClient starter=$stagedStarterWorkspace studio_dist=$hasStudioDist presets=$([bool]$resolvedPresetsFile) icon=$hasIcon"
    Write-Output "[package-client-windows] zip=$zipPath ($($zipInfo.Length) bytes, sha256=$zipSha)"

    if ($BuildInstaller) {
        $installerScript = Join-Path $PSScriptRoot 'build-installer-windows.ps1'
        if (!(Test-Path -LiteralPath $installerScript -PathType Leaf)) {
            throw "Missing Windows installer build script: $installerScript"
        }
        $instParams = @{
            SkipPackage = $true
            StageDir    = $portableDir
            OutDir      = $InstallerOutDir
        }
        if ($Makensis) { $instParams['Makensis'] = $Makensis }
        & $installerScript @instParams
        if ($LASTEXITCODE -and $LASTEXITCODE -ne 0) {
            throw "build-installer-windows.ps1 failed with exit code $LASTEXITCODE"
        }
    }

    # Optional incremental binary delta generation (`dmrpatch-v1`) against a previous release exe.
    $resolvedPrevExe = if ($PreviousExe) { $PreviousExe } elseif ($env:DMRUN_PREV_EXE) { $env:DMRUN_PREV_EXE } else { '' }
    if ($resolvedPrevExe) {
        $prevExeFull = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($resolvedPrevExe)
        if (!(Test-Path -LiteralPath $prevExeFull -PathType Leaf)) {
            throw "Specified -PreviousExe / DMRUN_PREV_EXE not found: $resolvedPrevExe"
        }
        $resolvedPrevVer = if ($PreviousVersion) { $PreviousVersion.Trim() } elseif ($env:DMRUN_PREV_VERSION) { $env:DMRUN_PREV_VERSION.Trim() } else { '' }
        if (!$resolvedPrevVer) {
            $prevManifest = Join-Path (Split-Path -Parent $prevExeFull) 'manifest.json'
            if (Test-Path -LiteralPath $prevManifest -PathType Leaf) {
                try {
                    $pm = Get-Content -LiteralPath $prevManifest -Raw -Encoding UTF8 | ConvertFrom-Json
                    if ($pm.version) { $resolvedPrevVer = ([string]$pm.version).Trim() }
                } catch {}
            }
        }
        if (!$resolvedPrevVer) {
            throw 'Delta generation requires -PreviousVersion (or DMRUN_PREV_VERSION, or sibling manifest.json next to -PreviousExe)'
        }
        $resolvedPrevVer = $resolvedPrevVer.TrimStart('v', 'V')

        $resolvedDeltaTool = $null
        if ($DeltaTool) {
            if (!(Test-Path -LiteralPath $DeltaTool -PathType Leaf)) {
                throw "Specified -DeltaTool not found: $DeltaTool"
            }
            $resolvedDeltaTool = (Get-Item -LiteralPath $DeltaTool).FullName
        } else {
            $hasClientLock = Test-Path -LiteralPath (Join-Path $clientDir 'Cargo.lock') -PathType Leaf
            $deltaCargoArgs = @('build')
            if ($hasClientLock) {
                $deltaCargoArgs += '--locked'
            }
            $deltaCargoArgs += @(
                '--manifest-path', $manifestToml,
                '--no-default-features',
                '--profile', 'fast-release',
                '--bin', 'dmrun-delta',
                '--message-format=json-render-diagnostics'
            )
            if ($Target) { $deltaCargoArgs += @('--target', $Target) }
            $hadTd = Test-Path Env:CARGO_TARGET_DIR
            $prevTd = $env:CARGO_TARGET_DIR
            try {
                if ($TargetDir) { $env:CARGO_TARGET_DIR = $effectiveTargetDir }
                & cargo.exe @deltaCargoArgs | ForEach-Object {
                    if ($_ -and $_.TrimStart().StartsWith('{')) {
                        $art = $_ | ConvertFrom-Json
                        if ($art.reason -eq 'compiler-message' -and $art.message -and $art.message.rendered) {
                            [Console]::Error.Write($art.message.rendered)
                        } elseif ($art.reason -eq 'compiler-artifact' -and $art.target.name -eq 'dmrun-delta' -and $art.executable) {
                            $resolvedDeltaTool = $art.executable
                        }
                    }
                }
                if ($LASTEXITCODE -ne 0) { throw "cargo build dmrun-delta exited $LASTEXITCODE" }
            } finally {
                if ($TargetDir) {
                    if ($hadTd) { $env:CARGO_TARGET_DIR = $prevTd } else { Remove-Item Env:CARGO_TARGET_DIR -ErrorAction SilentlyContinue }
                }
            }
        }
        if (!$resolvedDeltaTool -or !(Test-Path -LiteralPath $resolvedDeltaTool -PathType Leaf)) {
            throw 'Failed to locate or build dmrun-delta executable'
        }

        $deltaTargetDir = if ($DeltaOutDir) {
            $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($DeltaOutDir)
        } elseif ($BuildInstaller) {
            $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($InstallerOutDir)
        } else {
            $outRoot
        }
        [void][IO.Directory]::CreateDirectory($deltaTargetDir)

        $newExeStaged = Join-Path $portableDir 'dmrun-client.exe'
        $patchName = "dmrun-client-windows-x86_64-$resolvedPrevVer-to-$pkgVersion.dmrpatch"
        $patchPath = Join-Path $deltaTargetDir $patchName
        $patchMetaPath = "$patchPath.json"

        $deltaJsonRaw = (& $resolvedDeltaTool 'create' $prevExeFull $newExeStaged $patchPath) -join "`n"
        if ($LASTEXITCODE -ne 0) { throw "dmrun-delta create failed with exit code $LASTEXITCODE" }
        $deltaMeta = $deltaJsonRaw | ConvertFrom-Json
        $sidecar = [ordered]@{
            platform     = 'windows'
            arch         = 'x86_64'
            from_version = $resolvedPrevVer
            to_version   = $pkgVersion
            from_sha256  = $deltaMeta.from_sha256
            to_sha256    = $deltaMeta.to_sha256
            patch_sha256 = $deltaMeta.patch_sha256
            size         = [int64]$deltaMeta.size
            filename     = $patchName
            format       = $deltaMeta.format
            codec        = $deltaMeta.codec
            savings_pct  = $deltaMeta.savings_pct
        }
        [IO.File]::WriteAllText($patchMetaPath, (($sidecar | ConvertTo-Json -Depth 4) + "`n"), $utf8NoBom)
        Write-Output "[package-client-windows] delta=$patchPath ($($deltaMeta.size) bytes, -$($deltaMeta.savings_pct)%, sha256=$($deltaMeta.patch_sha256))"
        Write-Output "[package-client-windows] delta_meta=$patchMetaPath"
    }
} finally {
    if (Test-Path -LiteralPath $pendingZip) { Remove-Item -LiteralPath $pendingZip -Force }
    if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force }
}
