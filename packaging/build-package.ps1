# Builds the standalone Budgie install package, and with -Publish puts it on a GitHub Release.
# Every new version of Budgie is released through this script, so the download always matches the code.
#
#   powershell -ExecutionPolicy Bypass -File packaging\build-package.ps1            build dist\budgie-<version>\ and the zip parts
#   powershell -ExecutionPolicy Bypass -File packaging\build-package.ps1 -Publish   ...then tag v<version> and upload the Release
#
# The package carries the program, the ONNX Runtime and CUDA/cuDNN libraries and a trimmed Ollama. The two
# models (Parakeet speech model, qwen3:8b cleanup model) are NOT packaged: INSTALL-FOR-CLAUDE.md has Claude
# download them on the other computer, pinned to exact versions and checked by SHA-256. -IncludeModels puts
# them back in for an offline package.
# Sources on this build machine (override with the parameters):
#   GPU libraries and speech model   the Python wisperclone folder (its .venv and models\)
#   Ollama program                   %LOCALAPPDATA%\Programs\Ollama
#   Cleanup model                    %USERPROFILE%\.ollama\models
# The zip is split into parts under 2 GB, because GitHub refuses larger release files.

param(
    [string]$PythonRoot = (Join-Path $PSScriptRoot '..\..\wisperclone'),
    [string]$OllamaDir = (Join-Path $env:LOCALAPPDATA 'Programs\Ollama'),
    [string]$OllamaModels = (Join-Path $env:USERPROFILE '.ollama\models'),
    [string]$Model = 'qwen3:8b',
    # Licence files for the bundled libraries, when the source has no pip *.dist-info folders (e.g. C:\Budgie\licenses).
    [string]$LicensesDir = '',
    [switch]$IncludeModels,
    [long]$PartBytes = 1900MB,
    [switch]$SkipBuild,
    [switch]$Publish
)
$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$PythonRoot = (Resolve-Path $PythonRoot).Path
$version = (Select-String -Path (Join-Path $repo 'Cargo.toml') -Pattern '^version\s*=\s*"(.+)"').Matches[0].Groups[1].Value
$name = "budgie-$version"
$dist = Join-Path $repo 'dist'
$stage = Join-Path $dist $name
"Budgie $version"

if ($Publish) {
    $dirty = git -C $repo status --porcelain
    if ($dirty) { throw "Commit your changes before publishing; the Release must match a commit.`n$dirty" }
    $remote = git -C $repo remote get-url origin
    # "release not found" arrives on stderr, which strict mode would turn into a fatal error.
    $ErrorActionPreference = 'Continue'
    gh release view "v$version" --repo $remote *> $null
    $exists = $LASTEXITCODE -eq 0
    $ErrorActionPreference = 'Stop'
    if ($exists) { throw "Release v$version already exists: bump the version in Cargo.toml first." }
    # A tag without a release (an earlier run stopped after tagging) is reused only if it is this commit.
    if ((git -C $repo tag --list "v$version") -and ((git -C $repo rev-list -n 1 "v$version") -ne (git -C $repo rev-parse HEAD))) {
        throw "Tag v$version exists on another commit: bump the version in Cargo.toml first."
    }
}

# 1. Program --------------------------------------------------------------------------------------
if (-not $SkipBuild) {
    Push-Location $repo
    try { cargo +stable-x86_64-pc-windows-msvc build --release --bins; if ($LASTEXITCODE) { throw 'cargo build failed' } }
    finally { Pop-Location }
}

if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force $stage | Out-Null
$rel = Join-Path $repo 'target\release'
Copy-Item (Join-Path $rel 'wisperclone-rs.exe'), (Join-Path $rel 'check-dictation-flow.exe') $stage
Copy-Item (Join-Path $repo 'assets\budgie.ico') $stage
foreach ($f in 'START-HERE.txt', 'start-budgie.ps1', 'stop-budgie.ps1', 'watch-budgie.ps1', 'install-shortcuts.ps1', 'uninstall-shortcuts.ps1', 'INSTALL-FOR-CLAUDE.md', 'NOTICES.md') {
    Copy-Item (Join-Path $PSScriptRoot $f) $stage
}

# 2. Runtime folder (the layout wisperclone-rs.exe --root expects; see src/runtime.rs) ---------------
$rt = Join-Path $stage 'runtime'
$sp = Join-Path $PythonRoot '.venv\Lib\site-packages'
$rtsp = Join-Path $rt '.venv\Lib\site-packages'
New-Item -ItemType Directory -Force (Join-Path $rtsp 'nvidia\cu13\bin'), (Join-Path $rtsp 'nvidia\cudnn'), (Join-Path $rtsp 'onnxruntime\capi') | Out-Null
Copy-Item -Recurse (Join-Path $sp 'nvidia\cu13\bin\x86_64') (Join-Path $rtsp 'nvidia\cu13\bin')
Copy-Item -Recurse (Join-Path $sp 'nvidia\cudnn\bin') (Join-Path $rtsp 'nvidia\cudnn')
Copy-Item (Join-Path $sp 'onnxruntime\capi\*.dll') (Join-Path $rtsp 'onnxruntime\capi')
New-Item -ItemType Directory -Force (Join-Path $rt 'models'), (Join-Path $rt 'tests') | Out-Null
if ($IncludeModels) { Copy-Item -Recurse (Join-Path $PythonRoot 'models\parakeet-tdt-0.6b-v2') (Join-Path $rt 'models') }
Copy-Item -Recurse (Join-Path $PythonRoot 'tests\samples') (Join-Path $rt 'tests')
Remove-Item -ErrorAction SilentlyContinue (Join-Path $rt 'tests\samples\long-5min.wav')
Copy-Item (Join-Path $PSScriptRoot 'runtime\*') $rt
foreach ($dll in 'onnxruntime.dll', 'onnxruntime_providers_cuda.dll', 'onnxruntime_providers_shared.dll') {
    if (-not (Test-Path (Join-Path $rtsp "onnxruntime\capi\$dll"))) { throw "Missing $dll in $sp" }
}
if ($IncludeModels -and -not (Test-Path (Join-Path $rt 'models\parakeet-tdt-0.6b-v2\encoder-model.onnx'))) { throw 'Parakeet model missing' }
$lic = Join-Path $stage 'licenses'
New-Item -ItemType Directory -Force $lic | Out-Null
Get-ChildItem $sp -Directory -Filter '*.dist-info' | Where-Object { $_.Name -match '^(nvidia_|onnxruntime_gpu)' } | ForEach-Object {
    $l = Get-ChildItem $_.FullName -Recurse -File | Where-Object { $_.Name -match '^LICEN[CS]E' } | Select-Object -First 1
    if ($l) { Copy-Item $l.FullName (Join-Path $lic (($_.Name -replace '\.dist-info$', '') + '-LICENSE.txt')) }
}
if ($LicensesDir) { Copy-Item (Join-Path $LicensesDir '*') $lic -Force }

# 3. Ollama, trimmed to NVIDIA CUDA 13, Vulkan and CPU (drops AMD ROCm and CUDA 12: 2.3 GB) ---------
$ol = Join-Path $stage 'ollama'
New-Item -ItemType Directory -Force (Join-Path $ol 'lib') | Out-Null
Copy-Item (Join-Path $OllamaDir 'ollama.exe') $ol
Copy-Item -Recurse (Join-Path $OllamaDir 'lib\ollama') (Join-Path $ol 'lib')
foreach ($drop in 'rocm_v7_1', 'rocm', 'cuda_v12') {
    $p = Join-Path $ol "lib\ollama\$drop"
    if (Test-Path $p) { Remove-Item -Recurse -Force $p }
}

# 4. The cleanup model: its manifest and the blobs it names ----------------------------------------
if ($IncludeModels) {
$repoName, $tag = $Model -split ':'
$manRel = "manifests\registry.ollama.ai\library\$repoName\$tag"
$man = Join-Path $OllamaModels $manRel
if (-not (Test-Path $man)) { throw "Model $Model not found at $man. Run: ollama pull $Model" }
$om = Join-Path $stage 'ollama-models'
New-Item -ItemType Directory -Force (Split-Path (Join-Path $om $manRel)), (Join-Path $om 'blobs') | Out-Null
Copy-Item $man (Join-Path $om $manRel)
$m = Get-Content $man -Raw | ConvertFrom-Json
$licLayer = $m.layers | Where-Object { $_.mediaType -like '*license' } | Select-Object -First 1
if ($licLayer) { Copy-Item (Join-Path $OllamaModels ('blobs\' + ($licLayer.digest -replace ':', '-'))) (Join-Path $lic "$repoName-LICENSE.txt") }
foreach ($d in @($m.config.digest) + @($m.layers.digest)) {
    $blob = $d -replace ':', '-'
    Copy-Item (Join-Path $OllamaModels "blobs\$blob") (Join-Path $om 'blobs')
}
}

$size = (Get-ChildItem -Recurse -File $stage | Measure-Object Length -Sum).Sum
"Staged {0} files, {1:N1} GB: {2}" -f (Get-ChildItem -Recurse -File $stage).Count, ($size / 1GB), $stage

# 5. Zip (tar writes Zip64, needed for the 5 GB model file), split into parts, checksums ------------
$zip = Join-Path $dist "$name.zip"
Get-ChildItem $dist -Filter "$name.zip*" | Remove-Item -Force
Push-Location $dist
try { & (Join-Path $env:SystemRoot "System32\tar.exe") --format zip -c -f "$name.zip" $name; if ($LASTEXITCODE) { throw 'tar failed' } } finally { Pop-Location }
$buf = New-Object byte[] (64MB)
$in = [IO.File]::OpenRead($zip)
$parts = @()
try {
    $i = 0
    while ($in.Position -lt $in.Length) {
        $i++
        $partPath = '{0}.{1:D3}' -f $zip, $i
        $out = [IO.File]::Create($partPath)
        try {
            $left = $PartBytes
            while ($left -gt 0 -and ($n = $in.Read($buf, 0, [Math]::Min($buf.Length, $left))) -gt 0) { $out.Write($buf, 0, $n); $left -= $n }
        } finally { $out.Close() }
        $parts += $partPath
    }
} finally { $in.Close() }
Copy-Item (Join-Path $PSScriptRoot 'join-parts.ps1'), (Join-Path $PSScriptRoot 'INSTALL-FOR-CLAUDE.md'), (Join-Path $PSScriptRoot 'START-HERE.txt') $dist
$sums = Join-Path $dist 'SHA256SUMS.txt'
@($zip) + $parts | ForEach-Object { '{0}  {1}' -f (Get-FileHash $_ -Algorithm SHA256).Hash.ToLower(), (Split-Path $_ -Leaf) } | Set-Content $sums -Encoding ascii
"Zip: {0} ({1:N1} GB) in {2} parts" -f $zip, ((Get-Item $zip).Length / 1GB), $parts.Count

# 6. Publish ------------------------------------------------------------------------------------
if ($Publish) {
    $notes = @"
Budgie ${version}: local push-to-talk dictation for Windows 11 with an NVIDIA GPU (driver with CUDA 13 or later).

The package has the program, scripts, settings, GPU libraries and a trimmed Ollama. The two models are not included: the install downloads them, pinned to exact versions and checked by SHA-256.
- Speech model: Parakeet TDT 0.6B v2 (ONNX), Hugging Face ``istupakov/parakeet-tdt-0.6b-v2-onnx``, about 2.5 GB
- Cleanup model: ``qwen3:8b`` from the Ollama library, about 5.2 GB

**To install on a new computer**
1. Download every ``$name.zip.0xx`` part, ``join-parts.ps1``, ``SHA256SUMS.txt``, ``INSTALL-FOR-CLAUDE.md`` and ``START-HERE.txt`` into one folder, for example ``Downloads\budgie``.
2. Open Claude Code in that folder and paste this prompt:

> Install Budgie on this computer. Read INSTALL-FOR-CLAUDE.md in this folder and follow every step in order. Show me the output of each check, stop and tell me if a check fails, and ask me before anything not covered by the file.

Allow about 20 GB free on C: and an internet connection for the model downloads (about 8 GB). The install sets Budgie to start at sign-in and adds Start menu and Desktop shortcuts for Budgie and for "Budgie - Stop (game mode)". Pin them to the taskbar from the Start menu (right-click, Pin to taskbar).
"@
    # Notes go through a file: Windows PowerShell 5.1 breaks quotes inside arguments to native programs.
    $notesFile = Join-Path $dist 'release-notes.md'
    Set-Content $notesFile $notes -Encoding utf8
    if (-not (git -C $repo tag --list "v$version")) {
        git -C $repo tag "v$version"
        git -C $repo push origin "v$version"
    }
    $assets = $parts + @((Join-Path $dist 'join-parts.ps1'), (Join-Path $dist 'INSTALL-FOR-CLAUDE.md'), (Join-Path $dist 'START-HERE.txt'), $sums)
    gh release create "v$version" @assets --repo $remote --title "Budgie $version" --notes-file $notesFile
    if ($LASTEXITCODE) { throw 'gh release create failed. The tag is pushed; fix the cause and rerun with -Publish (the tag is reused).' }
    "Published Release v$version"
}
