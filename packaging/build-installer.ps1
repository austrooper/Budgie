# Builds the one-file Budgie installer, dist\BudgieSetup-<version>.exe, and with -Publish puts it on a
# GitHub Release. Every new version of Budgie is released through this script (or the release workflow
# in .github\workflows, which runs it), so the download always matches the code.
#
#   powershell -ExecutionPolicy Bypass -File packaging\build-installer.ps1            build the installer
#   powershell -ExecutionPolicy Bypass -File packaging\build-installer.ps1 -Publish   ...then tag v<version> and upload it
#
# The installer carries only the program, scripts and default settings (a few MB). At the end of the
# install it runs setup-budgie.ps1, which downloads the GPU libraries, Ollama and both models from their
# own sources, pinned in components.json and checked by SHA-256. Needs Rust and Inno Setup 6.
param(
    [switch]$SkipBuild,
    [switch]$Publish,
    [string]$Iscc = ''
)
$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$version = (Select-String -Path (Join-Path $repo 'Cargo.toml') -Pattern '^version\s*=\s*"(.+)"').Matches[0].Groups[1].Value
$dist = Join-Path $repo 'dist'
$stage = Join-Path $dist 'installer-stage'
"Budgie $version"

if ($Publish) {
    $dirty = git -C $repo status --porcelain
    if ($dirty) { throw "Commit your changes before publishing; the Release must match a commit.`n$dirty" }
    $ErrorActionPreference = 'Continue'
    gh release view "v$version" *> $null
    $exists = $LASTEXITCODE -eq 0
    $ErrorActionPreference = 'Stop'
    if ($exists) { throw "Release v$version already exists: bump the version in Cargo.toml first." }
    if ((git -C $repo tag --list "v$version") -and ((git -C $repo rev-list -n 1 "v$version") -ne (git -C $repo rev-parse HEAD))) {
        throw "Tag v$version exists on another commit: bump the version in Cargo.toml first."
    }
}

# 1. Program ---------------------------------------------------------------------------------------
if (-not $SkipBuild) {
    Push-Location $repo
    try { cargo build --release --bin wisperclone-rs; if ($LASTEXITCODE) { throw 'cargo build failed' } }
    finally { Pop-Location }
}

# 2. Stage the files the installer carries ------------------------------------------------------------
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force (Join-Path $stage 'runtime') | Out-Null
Copy-Item (Join-Path $repo 'target\release\wisperclone-rs.exe') $stage
Copy-Item (Join-Path $repo 'assets\budgie.ico') $stage
Copy-Item (Join-Path $repo 'LICENSE') (Join-Path $stage 'LICENSE.txt')
foreach ($f in 'setup-budgie.ps1', 'components.json', 'start-budgie.ps1', 'stop-budgie.ps1', 'watch-budgie.ps1', 'NOTICES.md') {
    Copy-Item (Join-Path $PSScriptRoot $f) $stage
}
Copy-Item (Join-Path $PSScriptRoot 'runtime\*') (Join-Path $stage 'runtime')

# 3. Installer -------------------------------------------------------------------------------------
if (-not $Iscc) {
    $Iscc = @(
        (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe'),
        (Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe'),
        (Join-Path $env:ProgramFiles 'Inno Setup 6\ISCC.exe')
    ) | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $Iscc) { throw 'Inno Setup 6 not found. Install it: winget install JRSoftware.InnoSetup' }
}
& $Iscc /Q "/DAppVersion=$version" "/DStage=$stage" "/DOutDir=$dist" (Join-Path $PSScriptRoot 'budgie.iss')
if ($LASTEXITCODE) { throw 'Inno Setup failed' }
$exe = Join-Path $dist "BudgieSetup-$version.exe"
$sum = '{0}  {1}' -f (Get-FileHash $exe -Algorithm SHA256).Hash.ToLower(), (Split-Path $exe -Leaf)
Set-Content (Join-Path $dist "BudgieSetup-$version.exe.sha256") $sum -Encoding ascii
"Installer: {0} ({1:N1} MB)" -f $exe, ((Get-Item $exe).Length / 1MB)
$sum

# 4. Publish ---------------------------------------------------------------------------------------
if ($Publish) {
    $notes = @"
Budgie ${version}: local push-to-talk dictation for Windows 10 and 11 with an NVIDIA graphics card.

**Install:** download ``BudgieSetup-$version.exe`` and run it. It installs for your Windows account (no admin rights needed), then downloads the GPU libraries and the two AI models, about 11 GB in total. Each one comes from its own source, pinned to an exact version and checked by SHA-256. After that, Budgie runs entirely offline.

Needs an NVIDIA GPU with about 8 GB or more of graphics memory, a driver that supports CUDA 13, and about 16 GB of free disk space.

SHA-256: ``$($sum.Split(' ')[0])``
"@
    $notesFile = Join-Path $dist 'release-notes.md'
    Set-Content $notesFile $notes -Encoding utf8
    if (-not (git -C $repo tag --list "v$version")) {
        git -C $repo tag "v$version"
        git -C $repo push origin "v$version"
    }
    gh release create "v$version" $exe (Join-Path $dist "BudgieSetup-$version.exe.sha256") --title "Budgie $version" --notes-file $notesFile
    if ($LASTEXITCODE) { throw 'gh release create failed. The tag is pushed; fix the cause and rerun with -Publish (the tag is reused).' }
    "Published Release v$version"
}
