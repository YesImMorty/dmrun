# From a Windows checkout: .\tools\package-windows.ps1 [-Exe C:\build\dmrun.exe] [-OutZip C:\out\dmrun.zip]
[CmdletBinding()]
param(
    [string] $Exe,
    [string] $OutZip = (Join-Path $PSScriptRoot '..\server\target\dmrun-windows.zip'),
    [string[]] $RuntimeDll = @()
)

$ErrorActionPreference = 'Stop'
$root = (Get-Item -LiteralPath $PSScriptRoot).Parent.FullName
$client = Join-Path $root 'client'
$zip = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutZip)
if ([IO.Path]::GetExtension($zip) -ne '.zip' -or [IO.Directory]::Exists($zip)) { throw 'OutZip must name a .zip file' }

if ($Exe) {
    $Exe = (Get-Item -LiteralPath $Exe).FullName
} else {
    # Use cargo on PATH, including standalone Scoop GNU Rust. Cargo reports the
    # executable even with a custom target triple or CARGO_TARGET_DIR.
    Push-Location -LiteralPath (Join-Path $root 'server')
    try {
        cargo.exe build --locked --release --bin dmrun --message-format=json-render-diagnostics |
            ForEach-Object {
                $artifact = $_ | ConvertFrom-Json
                if ($artifact.reason -eq 'compiler-artifact' -and $artifact.target.name -eq 'dmrun' -and $artifact.executable) {
                    $Exe = $artifact.executable
                }
            }
        if ($LASTEXITCODE -ne 0) { throw "cargo build exited $LASTEXITCODE" }
    } finally { Pop-Location }
}
if (!$Exe -or [IO.Path]::GetExtension($Exe) -ne '.exe' -or !(Test-Path -LiteralPath $Exe -PathType Leaf)) {
    throw 'Expected a native Windows dmrun executable'
}

$id = [guid]::NewGuid().ToString('N')
$work = Join-Path ([IO.Path]::GetTempPath()) "dmrun-package-$id"
$package = Join-Path $work 'package'
$web = Join-Path $package 'client'
$vendor = Join-Path $web 'node_modules\chiptune3'
$zipDir = [IO.Path]::GetDirectoryName($zip)
$pending = Join-Path $zipDir "$id.tmp"
try {
    [void][IO.Directory]::CreateDirectory($vendor)
    Copy-Item -LiteralPath $Exe -Destination (Join-Path $package 'dmrun.exe')
    foreach ($dll in $RuntimeDll) {
        if ([IO.Path]::GetExtension($dll) -ne '.dll' -or !(Test-Path -LiteralPath $dll -PathType Leaf)) {
            throw "Expected a runtime DLL file: $dll"
        }
        Copy-Item -LiteralPath $dll -Destination $package
    }

    # Build from the lockfile in a fresh directory, leaving existing dist and node_modules alone.
    foreach ($name in 'src', 'tsconfig.json', 'package.json', 'package-lock.json', 'build-entry.mjs') {
        Copy-Item -LiteralPath (Join-Path $client $name) -Destination $work -Recurse
    }
    Push-Location -LiteralPath $work
    try {
        npm.cmd ci --include=dev --ignore-scripts --no-audit --no-fund
        if ($LASTEXITCODE -ne 0) { throw "npm ci exited $LASTEXITCODE" }
        node.exe node_modules/typescript/bin/tsc -p . --removeComments --outDir (Join-Path $web 'dist')
        if ($LASTEXITCODE -ne 0) { throw "tsc exited $LASTEXITCODE" }
        node.exe build-entry.mjs (Join-Path $web 'dist')
        if ($LASTEXITCODE -ne 0) { throw "Bundling the client entry exited $LASTEXITCODE" }
        foreach ($name in 'libopenmpt.worklet.js', 'LICENSE') {
            Copy-Item -LiteralPath (Join-Path 'node_modules\chiptune3' $name) -Destination $vendor
        }
    } finally { Pop-Location }
    Copy-Item -LiteralPath (Join-Path $client 'index.html') -Destination $web
    foreach ($name in 'brand', 'tracker') {
        Copy-Item -LiteralPath (Join-Path $client $name) -Destination $web -Recurse
    }
    if (!(Test-Path -LiteralPath (Join-Path $web 'dist\entry.js') -PathType Leaf)) { throw 'Missing client entry module' }

    [void][IO.Directory]::CreateDirectory($zipDir)
    Add-Type -AssemblyName System.IO.Compression
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    # .NET Framework can write Windows separators in CreateFromDirectory.
    $archive = [IO.Compression.ZipFile]::Open($pending, [IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($file in (Get-ChildItem -LiteralPath $package -Recurse -File -Force)) {
            $entryName = $file.FullName.Substring($package.Length + 1).Replace('\', '/')
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $file.FullName, $entryName)
        }
    } finally { $archive.Dispose() }
    if ([IO.File]::Exists($zip)) {
        [IO.File]::Replace($pending, $zip, [System.Management.Automation.Language.NullString]::Value)
    } else {
        [IO.File]::Move($pending, $zip)
    }
    Write-Output $zip
} finally {
    if (Test-Path -LiteralPath $pending) { Remove-Item -LiteralPath $pending -Force }
    if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force }
}
