# Starts Budgie: first its own bundled Ollama (private port 11435, bundled model), then the app.
# The Desktop and Startup shortcuts run this with no window. -OllamaOnly starts just Ollama
# (used by the install check); add -NoLoad to skip loading the model (before it is downloaded).
# Safe to run when Budgie is already running.
param([switch]$OllamaOnly, [switch]$NoLoad)
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$url = 'http://127.0.0.1:11435/api/version'

# Setup not finished (downloads interrupted or never run): open the setup window instead.
$marker = Join-Path $root 'runtime\components.txt'
if ((Test-Path (Join-Path $root 'setup-budgie.ps1')) -and -not ((Test-Path $marker) -and ((Get-Content $marker) -contains 'complete'))) {
    Start-Process -FilePath (Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe') `
        -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', ('"{0}"' -f (Join-Path $root 'setup-budgie.ps1'))
    return
}

function Test-Ollama {
    try { Invoke-RestMethod $url -TimeoutSec 1 | Out-Null; return $true } catch { return $false }
}

if (-not (Test-Ollama)) {
    $env:OLLAMA_HOST = '127.0.0.1:11435'
    $env:OLLAMA_MODELS = Join-Path $root 'ollama-models'
    Start-Process -FilePath (Join-Path $root 'ollama\ollama.exe') -ArgumentList 'serve' -WindowStyle Hidden
    # The first start after unzipping can take a minute or more (antivirus scans the new files).
    $deadline = (Get-Date).AddSeconds(120)
    while (-not (Test-Ollama)) {
        if ((Get-Date) -gt $deadline) { throw "Bundled Ollama did not start on port 11435 within 120 s." }
        Start-Sleep -Milliseconds 500
    }
}
if ($OllamaOnly) {
    if ($NoLoad) { "Bundled Ollama is running on port 11435."; return }
    # Load the model now, so the first request (the install test) does not wait for it.
    $body = '{"model":"qwen3:8b","keep_alive":"30m"}'
    Invoke-RestMethod 'http://127.0.0.1:11435/api/generate' -Method Post -Body $body -ContentType 'application/json' -TimeoutSec 300 | Out-Null
    "Bundled Ollama is running on port 11435 with qwen3:8b loaded."
    return
}

# Load and warm up the cleanup model before the app starts. A cold GPU takes about 5 s
# on the first request (the model loads and GPU kernels compile), which is past the cleanup time limit.
try {
    $warm = '{"model":"qwen3:8b","messages":[{"role":"user","content":"Fix punctuation: um so hi there"}],"stream":false,"think":false,"keep_alive":-1}'
    Invoke-RestMethod 'http://127.0.0.1:11435/api/chat' -Method Post -Body $warm -ContentType 'application/json' -TimeoutSec 300 | Out-Null
} catch { }

$exe = Join-Path $root 'wisperclone-rs.exe'
$running = Get-Process wisperclone-rs -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }
if ($running) { return }
$app = Start-Process -FilePath $exe `
    -ArgumentList '--root', ('"{0}"' -f (Join-Path $root 'runtime')) `
    -WorkingDirectory $root -WindowStyle Hidden -PassThru

# When the app quits (tray icon -> Quit), also stop the bundled Ollama to free GPU memory.
Start-Process -FilePath (Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe') `
    -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-WindowStyle', 'Hidden', '-File',
        ('"{0}"' -f (Join-Path $root 'watch-budgie.ps1')), '-AppPid', $app.Id `
    -WindowStyle Hidden
