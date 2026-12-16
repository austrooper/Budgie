# Starts Budgie: first its own bundled Ollama (private port 11435, bundled model), then the app.
# The Desktop and Startup shortcuts run this with no window. -OllamaOnly starts just Ollama
# (used by the install check). Safe to run when Budgie is already running.
param([switch]$OllamaOnly)
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$url = 'http://127.0.0.1:11435/api/version'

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
    # Load the model now, so the first request (the install test) does not wait for it.
    $body = '{"model":"qwen3:8b","keep_alive":"30m"}'
    Invoke-RestMethod 'http://127.0.0.1:11435/api/generate' -Method Post -Body $body -ContentType 'application/json' -TimeoutSec 300 | Out-Null
    "Bundled Ollama is running on port 11435 with qwen3:8b loaded."
    return
}

Start-Process -FilePath (Join-Path $root 'wisperclone-rs.exe') `
    -ArgumentList '--root', ('"{0}"' -f (Join-Path $root 'runtime')) `
    -WorkingDirectory $root -WindowStyle Hidden
