# Build the Windows x86_64 One-Click NSIS Installer (DMRun-Client-Setup-x86_64.exe).
#
# Usage (PowerShell 5.1 or 7+):
#   # Full pipeline (build portable payload + generate .ico + compile NSIS installer):
#   .\tools\build-installer-windows.ps1
#
#   # Reuse an already-staged Windows payload directory:
#   .\tools\build-installer-windows.ps1 -SkipPackage -StageDir .\dist\client-windows\dmrun-client-windows-x86_64
#
#   # Fast incremental build reusing persistent Cargo target dir:
#   .\tools\build-installer-windows.ps1 -Profile release -TargetDir C:\Temp\dmrun-win-build\target
#
# Output:
#   dist\installers\DMRun-Client-Setup-x86_64.exe
#   dist\installers\DMRun-Client-Setup-x86_64.exe.sha256
[CmdletBinding()]
param(
    [string] $StageDir = '',
    [switch] $SkipPackage,
    [string] $OutDir = (Join-Path $PSScriptRoot '..\dist\installers'),
    [string] $OutName = 'DMRun-Client-Setup-x86_64.exe',
    [ValidateSet('release', 'fast-release')]
    [string] $Profile = 'release',
    [string] $Features = 'default',
    [ValidateSet('', 'x86_64-pc-windows-gnu', 'x86_64-pc-windows-msvc')]
    [string] $Target = '',
    [string] $TargetDir = '',
    [string] $Exe = '',
    [string] $WebView2LoaderDll = '',
    [switch] $WithEngine,
    [switch] $NoEngine,
    [switch] $BuildEngine,
    [string] $EngineExe = '',
    [switch] $NoStrip,
    [switch] $NoStudio,
    [string] $StudioDistDir = '',
    [string] $PresetsFile = '',
    [string] $Makensis = ''
)

$ErrorActionPreference = 'Stop'

$root = (Get-Item -LiteralPath $PSScriptRoot).Parent.FullName
$installerDir = Join-Path $PSScriptRoot 'installers\windows'
$nsiScript = Join-Path $installerDir 'dmrun-client.nsi'
$makeIcoPy = Join-Path $installerDir 'make_ico.py'
$repoIco = Join-Path $installerDir 'dmrun-client.ico'
$appIconPng = Join-Path $root 'native-client\assets\app-icon.png'
$manifestToml = Join-Path $root 'native-client\Cargo.toml'

if (!(Test-Path -LiteralPath $nsiScript -PathType Leaf)) {
    throw "Missing NSIS script: $nsiScript"
}

# Parse version from native-client/Cargo.toml (or staged manifest.json later)
function Get-ClientVersion([string] $CargoToml, [string] $StagePath) {
    if ($StagePath) {
        $mJson = Join-Path $StagePath 'manifest.json'
        if (Test-Path -LiteralPath $mJson -PathType Leaf) {
            try {
                $obj = Get-Content -LiteralPath $mJson -Raw -Encoding UTF8 | ConvertFrom-Json
                if ($obj.version) { return [string]$obj.version }
            } catch {}
        }
    }
    if (Test-Path -LiteralPath $CargoToml -PathType Leaf) {
        $inPkg = $false
        foreach ($line in (Get-Content -LiteralPath $CargoToml -Encoding UTF8)) {
            $t = $line.Trim()
            if ($t.StartsWith('[')) { $inPkg = ($t -eq '[package]'); continue }
            if ($inPkg -and $t -match '^version\s*=\s*"([^"]+)"') { return $Matches[1] }
        }
    }
    return '0.1.0'
}

function ConvertTo-FourPartVersion([string] $Semver) {
    $core = ($Semver -split '[-+]')[0]
    $nums = @($core -split '\.' | ForEach-Object {
        $n = 0
        if ([int]::TryParse($_, [ref]$n)) { $n } else { 0 }
    })
    while ($nums.Count -lt 4) { $nums += 0 }
    return ($nums[0..3] -join '.')
}

function Resolve-Makensis([string] $Explicit) {
    if ($Explicit) {
        if (!(Test-Path -LiteralPath $Explicit -PathType Leaf)) {
            throw "Specified -Makensis not found: $Explicit"
        }
        return (Get-Item -LiteralPath $Explicit).FullName
    }
    $cmd = Get-Command 'makensis.exe' -ErrorAction SilentlyContinue
    if (!$cmd) { $cmd = Get-Command 'makensis' -ErrorAction SilentlyContinue }
    if ($cmd) { return $cmd.Source }

    $candidates = @(
        (Join-Path $env:USERPROFILE 'scoop\shims\makensis.exe'),
        (Join-Path $env:USERPROFILE 'scoop\apps\nsis\current\makensis.exe'),
        'C:\Program Files (x86)\NSIS\makensis.exe',
        'C:\Program Files\NSIS\makensis.exe'
    )
    foreach ($c in $candidates) {
        if ($c -and (Test-Path -LiteralPath $c -PathType Leaf)) {
            return $c
        }
    }
    throw "makensis.exe not found. Install NSIS via Scoop (`scoop install nsis`) or https://nsis.sourceforge.io/ and retry."
}

function New-IconFromPng([string] $SrcPng, [string] $DstIco) {
    # Prefer zero-dependency Python generator for crisp DIB32 (16..128) + PNG (256) ICO.
    if (Test-Path -LiteralPath $makeIcoPy -PathType Leaf) {
        foreach ($pyName in @('python3', 'python', 'py')) {
            $pyCmd = Get-Command $pyName -ErrorAction SilentlyContinue
            if ($pyCmd) {
                $pyArgs = @()
                if ($pyName -eq 'py') { $pyArgs += '-3' }
                $pyArgs += @($makeIcoPy, $SrcPng, $DstIco)
                & $pyCmd.Source @pyArgs
                if ($LASTEXITCODE -eq 0 -and (Test-Path -LiteralPath $DstIco -PathType Leaf)) {
                    return
                }
            }
        }
    }

    # Pure .NET System.Drawing PNG-in-ICO fallback (zero external dependencies on Windows).
    Add-Type -AssemblyName System.Drawing
    $sizes = @(16, 32, 48, 64, 128, 256)
    $srcBmp = [System.Drawing.Bitmap]::new($SrcPng)
    try {
        $pngFrames = @()
        foreach ($sz in $sizes) {
            $dstBmp = [System.Drawing.Bitmap]::new($sz, $sz, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
            try {
                $g = [System.Drawing.Graphics]::FromImage($dstBmp)
                try {
                    $g.CompositingQuality = [System.Drawing.Drawing2D.CompositingQuality]::HighQuality
                    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
                    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
                    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
                    $g.DrawImage($srcBmp, 0, 0, $sz, $sz)
                } finally { $g.Dispose() }
                $ms = [IO.MemoryStream]::new()
                try {
                    $dstBmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
                    $pngFrames += ,@($sz, $ms.ToArray())
                } finally { $ms.Dispose() }
            } finally { $dstBmp.Dispose() }
        }
    } finally { $srcBmp.Dispose() }

    $outStream = [IO.MemoryStream]::new()
    $bw = [IO.BinaryWriter]::new($outStream)
    try {
        $bw.Write([UInt16]0)
        $bw.Write([UInt16]1)
        $bw.Write([UInt16]$pngFrames.Count)
        $offset = 6 + $pngFrames.Count * 16
        foreach ($f in $pngFrames) {
            $sz = [int]$f[0]
            $bytes = [byte[]]$f[1]
            $dim = if ($sz -eq 256) { [byte]0 } else { [byte]$sz }
            $bw.Write($dim)
            $bw.Write($dim)
            $bw.Write([byte]0)
            $bw.Write([byte]0)
            $bw.Write([UInt16]1)
            $bw.Write([UInt16]32)
            $bw.Write([UInt32]$bytes.Length)
            $bw.Write([UInt32]$offset)
            $offset += $bytes.Length
        }
        foreach ($f in $pngFrames) {
            $bw.Write([byte[]]$f[1])
        }
        [void][IO.Directory]::CreateDirectory((Split-Path -Parent $DstIco))
        [IO.File]::WriteAllBytes($DstIco, $outStream.ToArray())
    } finally {
        $bw.Dispose()
        $outStream.Dispose()
    }
}

# 1. Resolve or build staged payload directory
$defaultStageDir = Join-Path $root 'dist\client-windows\dmrun-client-windows-x86_64'
if ($StageDir) {
    $resolvedStage = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($StageDir)
} elseif ($SkipPackage) {
    $resolvedStage = $defaultStageDir
} else {
    $pkgScript = Join-Path $PSScriptRoot 'package-client-windows.ps1'
    $pkgParams = @{
        OutDir   = (Join-Path $root 'dist\client-windows')
        Profile  = $Profile
        Features = $Features
    }
    if ($Target) { $pkgParams['Target'] = $Target }
    if ($TargetDir) { $pkgParams['TargetDir'] = $TargetDir }
    if ($Exe) { $pkgParams['Exe'] = $Exe }
    if ($WebView2LoaderDll) { $pkgParams['WebView2LoaderDll'] = $WebView2LoaderDll }
    if ($PSBoundParameters.ContainsKey('WithEngine')) { $pkgParams['WithEngine'] = $WithEngine.IsPresent }
    if ($NoEngine) { $pkgParams['NoEngine'] = $true }
    if ($BuildEngine) { $pkgParams['BuildEngine'] = $true }
    if ($EngineExe) { $pkgParams['EngineExe'] = $EngineExe }
    if ($NoStrip) { $pkgParams['NoStrip'] = $true }
    if ($NoStudio) { $pkgParams['NoStudio'] = $true }
    if ($StudioDistDir) { $pkgParams['StudioDistDir'] = $StudioDistDir }
    if ($PresetsFile) { $pkgParams['PresetsFile'] = $PresetsFile }

    Write-Output "[build-installer-windows] Packaging portable payload first..."
    & $pkgScript @pkgParams
    if ($LASTEXITCODE -and $LASTEXITCODE -ne 0) {
        throw "package-client-windows.ps1 failed with exit code $LASTEXITCODE"
    }
    $resolvedStage = $defaultStageDir
}

if (!(Test-Path -LiteralPath $resolvedStage -PathType Container)) {
    throw "Staged Windows payload directory not found: $resolvedStage"
}

# Validate required payload files
$requiredRel = @(
    'dmrun-client.exe',
    'assets\app-icon.png',
    'assets\native-shell\index.html',
    'assets\native-shell\app.js',
    'assets\native-shell\style.css'
)
foreach ($rel in $requiredRel) {
    $p = Join-Path $resolvedStage $rel
    if (!(Test-Path -LiteralPath $p -PathType Leaf)) {
        throw "Missing required payload file in stage dir: $p"
    }
}

# 2. Ensure crisp multi-resolution dmrun-client.ico exists
$stageIco = Join-Path $resolvedStage 'dmrun-client.ico'
$srcPngForIco = Join-Path $resolvedStage 'assets\app-icon.png'
if (!(Test-Path -LiteralPath $srcPngForIco -PathType Leaf)) {
    $srcPngForIco = $appIconPng
}
if (!(Test-Path -LiteralPath $stageIco -PathType Leaf)) {
    if (Test-Path -LiteralPath $srcPngForIco -PathType Leaf) {
        Write-Output "[build-installer-windows] Generating multi-size dmrun-client.ico from $srcPngForIco"
        New-IconFromPng -SrcPng $srcPngForIco -DstIco $stageIco
    } elseif (Test-Path -LiteralPath $repoIco -PathType Leaf) {
        Copy-Item -LiteralPath $repoIco -Destination $stageIco
    } else {
        throw "Unable to generate or locate dmrun-client.ico"
    }
}

# 3. Compile NSIS installer
$makensisExe = Resolve-Makensis -Explicit $Makensis
$appVersion = Get-ClientVersion -CargoToml $manifestToml -StagePath $resolvedStage
$appVersionVi = ConvertTo-FourPartVersion -Semver $appVersion

$outRoot = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutDir)
[void][IO.Directory]::CreateDirectory($outRoot)
$outFile = Join-Path $outRoot $OutName
$pendingOut = Join-Path $outRoot ("." + [guid]::NewGuid().ToString('N') + ".tmp.exe")

# Pass native Windows backslash paths and HOST_SEP=\ to makensis.exe.
$stageNsi = $resolvedStage.TrimEnd('\')
$icoNsi = $stageIco
$outNsi = $pendingOut

$extraNsiArgs = @()
if ($EngineExe -and ($SkipPackage -or $StageDir)) {
    $resolvedEngineOverride = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($EngineExe)
    if (!(Test-Path -LiteralPath $resolvedEngineOverride -PathType Leaf)) {
        throw "Specified -EngineExe not found: $EngineExe"
    }
    $extraNsiArgs += "-DENGINE_EXE=$resolvedEngineOverride"
}
if ($StudioDistDir -and ($SkipPackage -or $StageDir)) {
    $resolvedStudioOverride = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($StudioDistDir).TrimEnd('\')
    if (!(Test-Path -LiteralPath (Join-Path $resolvedStudioOverride 'index.html') -PathType Leaf)) {
        throw "Specified -StudioDistDir is missing index.html: $resolvedStudioOverride"
    }
    $extraNsiArgs += "-DSTUDIO_DIST_DIR=$resolvedStudioOverride"
} elseif (!$NoStudio -and ($SkipPackage -or $StageDir) -and !(Test-Path -LiteralPath (Join-Path $resolvedStage 'studio\dist\index.html') -PathType Leaf)) {
    $repoStudioDist = Join-Path $root 'studio\dist'
    if (Test-Path -LiteralPath (Join-Path $repoStudioDist 'index.html') -PathType Leaf) {
        $extraNsiArgs += "-DSTUDIO_DIST_DIR=$repoStudioDist"
    }
}
if ($PresetsFile -and ($SkipPackage -or $StageDir)) {
    $resolvedPresetsOverride = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($PresetsFile)
    if (!(Test-Path -LiteralPath $resolvedPresetsOverride -PathType Leaf)) {
        throw "Specified -PresetsFile not found: $PresetsFile"
    }
    Get-Content -LiteralPath $resolvedPresetsOverride -Raw -Encoding UTF8 | ConvertFrom-Json | Out-Null
    $extraNsiArgs += "-DPRESETS_FILE=$resolvedPresetsOverride"
}

$hasEngineBundled = ($EngineExe -and ($SkipPackage -or $StageDir)) -or (Test-Path -LiteralPath (Join-Path $resolvedStage 'dmrun.exe') -PathType Leaf)
$hasWebClientBundled = (Test-Path -LiteralPath (Join-Path $resolvedStage 'client\index.html') -PathType Leaf) -and (Test-Path -LiteralPath (Join-Path $resolvedStage 'client\dist\entry.js') -PathType Leaf)
$hasStarterBundled = Test-Path -LiteralPath (Join-Path $resolvedStage 'examples\station-starter\station.dme') -PathType Leaf
$hasStudioBundled = ($extraNsiArgs -like '-DSTUDIO_DIST_DIR=*').Count -gt 0 -or (Test-Path -LiteralPath (Join-Path $resolvedStage 'studio\dist\index.html') -PathType Leaf)
$hasPresetsBundled = ($PresetsFile -and ($SkipPackage -or $StageDir)) -or (Test-Path -LiteralPath (Join-Path $resolvedStage 'launcher-presets.json') -PathType Leaf)

try {
    Write-Output "[build-installer-windows] Compiling NSIS installer via $makensisExe (v$appVersion, engine=$hasEngineBundled, web_client=$hasWebClientBundled, starter=$hasStarterBundled, studio=$hasStudioBundled, presets=$hasPresetsBundled)..."
    $makensisArgs = @(
        '-INPUTCHARSET', 'UTF8',
        '-V3',
        '-WX',
        '-DHOST_SEP=\',
        "-DAPP_VERSION=$appVersion",
        "-DAPP_VERSION_VI=$appVersionVi",
        "-DSTAGE_DIR=$stageNsi",
        "-DICON_FILE=$icoNsi",
        "-DOUT_FILE=$outNsi"
    ) + $extraNsiArgs + @($nsiScript)
    & $makensisExe @makensisArgs
    if ($LASTEXITCODE -ne 0) {
        throw "makensis failed with exit code $LASTEXITCODE"
    }

    if ([IO.File]::Exists($outFile)) {
        [IO.File]::Replace($pendingOut, $outFile, [System.Management.Automation.Language.NullString]::Value)
    } else {
        [IO.File]::Move($pendingOut, $outFile)
    }

    $info = Get-Item -LiteralPath $outFile
    $sha = (Get-FileHash -Algorithm SHA256 -LiteralPath $outFile).Hash.ToLowerInvariant()
    $utf8NoBom = [Text.UTF8Encoding]::new($false)
    [IO.File]::WriteAllText("$outFile.sha256", "$sha  $OutName`n", $utf8NoBom)

    Write-Output "[build-installer-windows] installer=$outFile ($($info.Length) bytes, sha256=$sha)"
} finally {
    if (Test-Path -LiteralPath $pendingOut) {
        Remove-Item -LiteralPath $pendingOut -Force -ErrorAction SilentlyContinue
    }
}
