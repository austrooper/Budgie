# Downloads everything Budgie needs that is not in the installer: the GPU libraries (NVIDIA CUDA 13,
# cuDNN 9, ONNX Runtime, from PyPI), Ollama (from its GitHub release) and the two models (Parakeet from
# Hugging Face, qwen3:8b from the Ollama library). Every download is pinned in components.json and
# checked by SHA-256. The installer runs this at the end; it is safe to run again (Start menu,
# "Budgie - Finish setup"): anything already in place and correct is skipped, and broken downloads resume.
#
#   powershell -ExecutionPolicy Bypass -File setup-budgie.ps1 [-NoPause] [-SkipGpuCheck]
param([switch]$NoPause, [switch]$SkipGpuCheck)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$root = $PSScriptRoot
$c = Get-Content (Join-Path $root 'components.json') -Raw | ConvertFrom-Json
$cache = Join-Path $root 'downloads'
$sp = Join-Path $root 'runtime\.venv\Lib\site-packages'
$lic = Join-Path $root 'licenses'
$marker = Join-Path $root 'runtime\components.txt'
$curl = Join-Path $env:SystemRoot 'System32\curl.exe'
$tar = Join-Path $env:SystemRoot 'System32\tar.exe'
try { $Host.UI.RawUI.WindowTitle = 'Budgie setup' } catch { }

function Say($text, $colour = 'Gray') { Write-Host $text -ForegroundColor $colour }
function Done-Before($key) { (Test-Path $marker) -and ((Get-Content $marker) -contains $key) }
function Mark-Done($key) { Add-Content $marker $key -Encoding ascii }
function Hash($path) { (Get-FileHash $path -Algorithm SHA256).Hash.ToLower() }

# Downloads $url to $path (resuming a partial file) and checks size and SHA-256. Three tries.
function Get-Checked($url, $path, [long]$bytes, $sha) {
    if ((Test-Path $path) -and (Get-Item $path).Length -eq $bytes -and (Hash $path) -eq $sha) { return }
    for ($try = 1; $try -le 3; $try++) {
        if ((Test-Path $path) -and (Get-Item $path).Length -gt $bytes) { Remove-Item $path }
        & $curl -L --fail --retry 5 --retry-delay 3 -C - -# -o $path $url
        if ((Test-Path $path) -and (Get-Item $path).Length -eq $bytes) {
            if ((Hash $path) -eq $sha) { return }
            Say "  Checksum mismatch, downloading again." Yellow
            Remove-Item $path
        }
    }
    throw "Could not download $url (size or SHA-256 did not match after 3 tries)."
}

function Finish($ok) {
    if ($NoPause) { }
    elseif ($ok) { Say ''; Say 'This window closes in 10 seconds.'; Start-Sleep 10 }
    else { Say ''; Read-Host 'Press Enter to close' | Out-Null }
    if ($ok) { exit 0 } else { exit 1 }
}

try {
    Say 'Budgie setup: downloading the GPU libraries, Ollama and the two models.' Cyan
    Say 'This is about 11 GB and runs once. Already-downloaded parts are kept if it is interrupted.'
    Say ''

    # 1. Checks ----------------------------------------------------------------------------------
    if (-not $SkipGpuCheck) {
        $smi = Get-Command nvidia-smi -ErrorAction SilentlyContinue
        if (-not $smi) { throw 'No NVIDIA driver found (nvidia-smi is missing). Budgie needs an NVIDIA graphics card.' }
        $head = (& $smi.Source) -join "`n"
        if ($head -match 'CUDA (?:UMD )?Version:\s*(\d+)\.(\d+)') {
            if ([int]$Matches[1] -lt 13) { throw "The NVIDIA driver supports CUDA $($Matches[1]).$($Matches[2]); Budgie needs 13.0 or later. Update the driver (nvidia.com/drivers), restart, and run 'Budgie - Finish setup' from the Start menu." }
        }
        $gpu = (& $smi.Source '--query-gpu=name,memory.total' '--format=csv,noheader') | Select-Object -First 1
        Say "Graphics card: $gpu" Green
    }
    $free = (Get-PSDrive ((Resolve-Path $root).Path.Substring(0, 1))).Free
    if ($free -lt 16GB) { throw ('Not enough free disk space: {0:N0} GB free, about 16 GB needed.' -f ($free / 1GB)) }
    New-Item -ItemType Directory -Force $cache, $sp, $lic | Out-Null

    # 2. GPU libraries: only the DLLs (and licence) from each wheel, in the layout src/runtime.rs expects -
    $i = 0
    foreach ($w in $c.wheels) {
        $i++
        $key = "wheel $($w.sha256)"
        if (Done-Before $key) { Say "[$i/$($c.wheels.Count)] $($w.name): already installed"; continue }
        Say ("[{0}/{1}] {2} ({3:N0} MB)" -f $i, $c.wheels.Count, $w.name, ($w.bytes / 1MB)) Cyan
        $file = Join-Path $cache ([IO.Path]::GetFileName($w.url))
        Get-Checked $w.url $file $w.bytes $w.sha256
        $tmp = Join-Path $cache 'unpack'
        if (Test-Path $tmp) { Remove-Item -Recurse -Force $tmp }
        New-Item -ItemType Directory $tmp | Out-Null
        & $tar -xf $file -C $tmp
        if ($LASTEXITCODE) { throw "Could not unpack $file" }
        $dlls = Get-ChildItem $tmp -Recurse -File -Filter '*.dll'
        foreach ($d in $dlls) {
            $dest = Join-Path $sp $d.FullName.Substring($tmp.Length + 1)
            New-Item -ItemType Directory -Force (Split-Path $dest) | Out-Null
            Move-Item -Force $d.FullName $dest
        }
        $l = Get-ChildItem $tmp -Recurse -File | Where-Object { $_.Name -match '^LICEN[CS]E' } |
            Sort-Object { $_.FullName.Length } | Select-Object -First 1
        if ($l) { Copy-Item $l.FullName (Join-Path $lic (($w.name -replace ' ', '-') + '-LICENSE.txt')) -Force }
        Remove-Item -Recurse -Force $tmp
        Remove-Item $file
        Say "  $($dlls.Count) libraries installed" Green
        Mark-Done $key
    }

    # 3. Ollama, trimmed to NVIDIA CUDA 13, Vulkan and CPU -------------------------------------------
    $o = $c.ollama
    $key = "ollama $($o.sha256)"
    if ((Done-Before $key) -and (Test-Path (Join-Path $root 'ollama\ollama.exe'))) { Say "$($o.name): already installed" }
    else {
        Say ("{0} ({1:N0} MB)" -f $o.name, ($o.bytes / 1MB)) Cyan
        $file = Join-Path $cache 'ollama-windows-amd64.zip'
        Get-Checked $o.url $file $o.bytes $o.sha256
        $dest = Join-Path $root 'ollama'
        if (Test-Path $dest) { Remove-Item -Recurse -Force $dest }
        New-Item -ItemType Directory $dest | Out-Null
        & $tar -xf $file -C $dest
        if ($LASTEXITCODE) { throw "Could not unpack $file" }
        foreach ($drop in $o.drop) {
            $p = Join-Path $dest "lib\ollama\$drop"
            if (Test-Path $p) { Remove-Item -Recurse -Force $p }
        }
        if (-not (Test-Path (Join-Path $dest 'ollama.exe'))) { throw 'ollama.exe is missing from the Ollama download.' }
        Remove-Item $file
        Say '  Ollama installed' Green
        Mark-Done $key
    }

    # 4. Speech model ------------------------------------------------------------------------------
    $pk = $c.parakeet
    Say $pk.name Cyan
    $dir = Join-Path $root $pk.dir
    New-Item -ItemType Directory -Force $dir | Out-Null
    foreach ($f in $pk.files) {
        $path = Join-Path $dir $f.file
        if ((Test-Path $path) -and (Get-Item $path).Length -eq $f.bytes -and (Hash $path) -eq $f.sha256) { Say "  $($f.file): already downloaded"; continue }
        Say ("  {0} ({1:N0} MB)" -f $f.file, ($f.bytes / 1MB))
        # Hugging Face revisions can disappear when a repository is rewritten: try each pinned one.
        $got = $false
        foreach ($rev in $pk.revisions) {
            try { Get-Checked ($pk.base.Replace('{rev}', $rev) + $f.file) $path $f.bytes $f.sha256; $got = $true; break }
            catch { if (Test-Path $path) { Remove-Item $path } }
        }
        if (-not $got) { throw "Could not download $($f.file) of the speech model from Hugging Face with the pinned checksum. Please report this at github.com/austrooper/Budgie/issues." }
    }
    Say '  Speech model OK' Green

    # 5. Cleanup model, pulled into Budgie's own model store by a temporary Ollama on a free port ------
    $cm = $c.cleanup_model
    $models = Join-Path $root 'ollama-models'
    $repoName, $tag = $cm.name -split ':'
    $man = Join-Path $models "manifests\registry.ollama.ai\library\$repoName\$tag"
    $blob = Join-Path $models ('blobs\' + ($cm.model_layer -replace ':', '-'))
    function Test-Cleanup {
        if (-not (Test-Path $man) -or -not (Test-Path $blob) -or (Get-Item $blob).Length -ne $cm.bytes) { return $false }
        $m = Get-Content $man -Raw | ConvertFrom-Json
        return ($m.layers | Where-Object mediaType -like '*image.model').digest -eq $cm.model_layer
    }
    Say ("Cleanup model {0} ({1:N0} MB)" -f $cm.name, ($cm.bytes / 1MB)) Cyan
    if (Test-Cleanup) { Say '  already downloaded' }
    else {
        $l = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0); $l.Start(); $port = $l.LocalEndpoint.Port; $l.Stop()
        $env:OLLAMA_HOST = "127.0.0.1:$port"
        $env:OLLAMA_MODELS = $models
        $ollama = Join-Path $root 'ollama\ollama.exe'
        $srv = Start-Process -FilePath $ollama -ArgumentList 'serve' -WindowStyle Hidden -PassThru
        try {
            $deadline = (Get-Date).AddSeconds(120)
            while ($true) {
                try { Invoke-RestMethod "http://127.0.0.1:$port/api/version" -TimeoutSec 1 | Out-Null; break } catch { }
                if ((Get-Date) -gt $deadline) { throw 'Ollama did not start within 120 s.' }
                Start-Sleep -Milliseconds 500
            }
            & $ollama pull $cm.name
            if ($LASTEXITCODE) { throw "ollama pull $($cm.name) failed. Check the internet connection and run 'Budgie - Finish setup' again." }
        } finally {
            Stop-Process -Id $srv.Id -Force -ErrorAction SilentlyContinue
        }
        if (-not (Test-Cleanup)) {
            throw "The Ollama library's $($cm.name) is not the version Budgie was tuned on (expected model layer $($cm.model_layer)). Please report this at github.com/austrooper/Budgie/issues."
        }
    }
    Say '  Cleanup model OK' Green

    # 6. Quick check: the program runs and sees a microphone ------------------------------------------
    Remove-Item -Recurse -Force $cache -ErrorAction SilentlyContinue
    Say ''
    Say 'Microphones Budgie can see:' Cyan
    & (Join-Path $root 'wisperclone-rs.exe') --list-mics
    Mark-Done 'complete'
    Say ''
    Say 'Budgie is ready. Hold Ctrl+Win and speak; let go to paste.' Green
    Finish $true
} catch {
    Say ''
    Say "Setup stopped: $($_.Exception.Message)" Red
    Say "Nothing is lost: run 'Budgie - Finish setup' from the Start menu to carry on from here." Yellow
    Finish $false
}
