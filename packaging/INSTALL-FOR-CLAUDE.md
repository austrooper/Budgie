# Install Budgie on this computer: instructions for Claude

You are Claude Code, running on a Windows computer where the person wants Budgie installed. Follow the steps in order. Run each check and show its output before moving on. If a check fails, stop and tell the person; do not work around it. Ask the person before any change this file does not describe.

## What Budgie is

Push-to-talk dictation for Windows that runs entirely on this computer. The person holds a hotkey and speaks. Parakeet (speech to text) runs on the NVIDIA graphics card. A bundled Ollama with the `qwen3:8b` model removes filler words, fixes punctuation and matches the tone of the app in use. The text is pasted at the cursor and left on the clipboard. Once installed, nothing goes to the internet.

- Hold **Ctrl+Win** to dictate; let go to stop. A quick tap locks hands-free; tap again to stop.
- **Ctrl+Alt+Space** starts hands-free; press again to stop.
- A small pill on screen shows listening and working, and while the person talks it shows their words live (the voice ticker). A tray icon gives Pause, Settings, History, Log, Restart and Quit.

The package carries the program, the scripts, the settings, the GPU libraries (ONNX Runtime, CUDA 13, cuDNN 9) and a trimmed Ollama. **The two models are not in the package.** Step 2 downloads them from their original sources, pinned to exact versions, and checks every file by SHA-256. This needs an internet connection and about 8 GB of downloads.

## Step 0: put the package together

The download is a zip split into parts (`budgie-<version>.zip.001`, `.002`, ...), because GitHub limits each file to 2 GB. If the folder already holds an unzipped `budgie-<version>` folder, skip to "Unzip".

In the folder with the parts, `join-parts.ps1` and `SHA256SUMS.txt`:

```powershell
powershell -ExecutionPolicy Bypass -File join-parts.ps1
```

It must print `Checksum OK`. If it reports a mismatch, a part is incomplete: ask the person to download that part again.

**Unzip** to `C:\Budgie` (a short path with no spaces; the shortcuts hold this path). If `C:\Budgie` already exists, stop and ask the person: it may be an older install whose settings they want to keep (see "Updating"). The models need about 8 GB more, so check there is at least 20 GB free first:

```powershell
Get-PSDrive C | Select-Object Used, Free
tar -xf budgie-<version>.zip -C C:\
Rename-Item C:\budgie-<version> Budgie
```

Use the real version in place of `<version>`. Every command below runs in PowerShell from `C:\Budgie`.

## Step 1: check the hardware

```powershell
cd C:\Budgie
nvidia-smi
```

Needed:

- An NVIDIA GPU. Budgie uses about 7–10 GB of graphics memory with both models loaded. On 8 GB, expect the cleanup model to spill into system memory and run several times slower.
- The header of `nvidia-smi` must show a CUDA version (it may say **CUDA Version** or **CUDA UMD Version**) of **13.0 or higher**. That's the driver's limit, and the bundled libraries are CUDA 13. If it is lower, the person must update the NVIDIA driver and reboot.
- If `nvidia-smi` is not found, there is no NVIDIA driver. Stop and tell the person that this package needs an NVIDIA GPU.

## Step 2: download the two models

### 2a. Speech model: Parakeet TDT 0.6B v2 (ONNX)

- Source: Hugging Face repository `istupakov/parakeet-tdt-0.6b-v2-onnx`, revision `109a6cdeeff6c99d6d0e487ae24cffdef58c3d84`
- Licence: CC-BY-4.0 (NVIDIA). Attribution: NVIDIA, Parakeet TDT 0.6B v2.
- Goes in: `C:\Budgie\runtime\models\parakeet-tdt-0.6b-v2\`

| File | Bytes | SHA-256 |
|---|---|---|
| `config.json` | 131 | `7bca5613d27a6afbd685bc7fed04a216e75370c5e62db1d14dbd97bbdc8b29cd` |
| `vocab.txt` | 9384 | `ec182b70dd42113aff6c5372c75cac58c952443eb22322f57bbd7f53977d497d` |
| `decoder_joint-model.onnx` | 35792059 | `cbb52a07bd70ab5b67f8439d4b3cd8704b18467b4430bcacb5adabe154b8d191` |
| `encoder-model.onnx` | 41770866 | `3987bcd28175d829d12888a996a84e8f62a0e374d9ffd640662c1515adc679d3` |
| `encoder-model.onnx.data` | 2435420160 | `4dab7362d4874d85965045b1e41b2d61dd2cc0fb25671a7f6b3dc47bf120cc41` |

```powershell
$dir = 'C:\Budgie\runtime\models\parakeet-tdt-0.6b-v2'
New-Item -ItemType Directory -Force $dir | Out-Null
$rev = '109a6cdeeff6c99d6d0e487ae24cffdef58c3d84'
$files = [ordered]@{
  'config.json'              = '7bca5613d27a6afbd685bc7fed04a216e75370c5e62db1d14dbd97bbdc8b29cd'
  'vocab.txt'                = 'ec182b70dd42113aff6c5372c75cac58c952443eb22322f57bbd7f53977d497d'
  'decoder_joint-model.onnx' = 'cbb52a07bd70ab5b67f8439d4b3cd8704b18467b4430bcacb5adabe154b8d191'
  'encoder-model.onnx'       = '3987bcd28175d829d12888a996a84e8f62a0e374d9ffd640662c1515adc679d3'
  'encoder-model.onnx.data'  = '4dab7362d4874d85965045b1e41b2d61dd2cc0fb25671a7f6b3dc47bf120cc41'
}
foreach ($f in $files.Keys) {
  curl.exe -L --fail --retry 3 -C - -o "$dir\$f" "https://huggingface.co/istupakov/parakeet-tdt-0.6b-v2-onnx/resolve/$rev/$f"
  $h = (Get-FileHash "$dir\$f" -Algorithm SHA256).Hash.ToLower()
  if ($h -eq $files[$f]) { "OK  $f" } else { "BAD $f ($h)" }
}
```

Every line must say `OK`. A `BAD` line means that download is incomplete or wrong. Delete that one file and run the block again (`-C -` resumes partial downloads). If the revision has gone from Hugging Face, stop and tell the person. Don't substitute another revision or another repository.

### 2b. Cleanup model: qwen3:8b

- Source: the Ollama library, `qwen3:8b` (Q4_K_M, about 5.2 GB). Licence: Apache 2.0 (Alibaba Qwen team).
- Pinned weights: the manifest's model layer must be `sha256:a3de86cd1c132c822487ededd47a324c50491393e6565cd14bafa40d0b8e686f` (5225374496 bytes).
- Goes in: `C:\Budgie\ollama-models\` (Budgie's own model store, not the user's `~\.ollama`). It is pulled with the bundled Ollama on Budgie's private port 11435.

```powershell
powershell -ExecutionPolicy Bypass -File start-budgie.ps1 -OllamaOnly -NoLoad
$env:OLLAMA_HOST = '127.0.0.1:11435'
.\ollama\ollama.exe pull qwen3:8b
$m = Get-Content 'C:\Budgie\ollama-models\manifests\registry.ollama.ai\library\qwen3\8b' -Raw | ConvertFrom-Json
($m.layers | Where-Object mediaType -like '*image.model').digest
```

The last line must print `sha256:a3de86cd1c132c822487ededd47a324c50491393e6565cd14bafa40d0b8e686f`. If it prints another digest, the Ollama library has changed `qwen3:8b`. Stop and tell the person, who can decide whether to test the new weights. Budgie's cleanup prompt was tuned on the pinned ones.

## Step 3: check the program starts and finds the microphone

```powershell
.\wisperclone-rs.exe --list-mics
```

It lists the input devices. If Windows SmartScreen or antivirus blocks the program, stop and tell the person: it is an unsigned build and needs an exception.

## Step 4: load the cleanup model and run the end-to-end test

```powershell
powershell -ExecutionPolicy Bypass -File start-budgie.ps1 -OllamaOnly
.\check-dictation-flow.exe --root runtime
```

The first line loads `qwen3:8b` into Budgie's own Ollama on port 11435, separate from any other Ollama install. The test plays recorded speech through the real hotkey logic, recorder, speech model, voice ticker and cleanup model. It uses a fake microphone and clipboard, so it pastes nothing. It takes about two minutes, and the last line must say `ALL PASS`. If anything fails, show the person the full output.

On a cold GPU the very first cleanup can take longer than the time limit. If only the first cases fail with an Ollama timeout, run the test once more before treating it as a failure. If the test reports the speech model ran on the CPU, or a CUDA or cuDNN error, re-check Step 1.

## Step 5: start Budgie and try it

```powershell
powershell -ExecutionPolicy Bypass -File start-budgie.ps1
Start-Sleep 20
Get-Content "$env:LOCALAPPDATA\wisperclone-rs\wisperclone-rs.log" -Tail 10
```

The log should show "Parakeet ready" and "Ready". Ask the person to click into Notepad, hold Ctrl+Win and say a sentence. Their words should appear in the pill as they speak, and the text should be pasted about a second after they let go.

## Step 6: shortcuts and start at sign-in

```powershell
powershell -ExecutionPolicy Bypass -File install-shortcuts.ps1
Get-ChildItem ([Environment]::GetFolderPath('Startup')), ([Environment]::GetFolderPath('Programs')), ([Environment]::GetFolderPath('Desktop')) -Filter 'Budgie*.lnk' | Select-Object FullName
```

It must list five shortcuts:

| Shortcut | Where | What it does |
|---|---|---|
| **Budgie** | Startup folder | Starts Budgie automatically at every sign-in (auto start) |
| **Budgie** | Start menu and Desktop | Starts Budgie by hand, for example after game mode |
| **Budgie - Stop (game mode)** | Start menu and Desktop | Stops Budgie and frees its graphics memory (about 10 GB) before gaming |

Quitting from the tray also frees the graphics memory: `start-budgie.ps1` runs `watch-budgie.ps1`, which stops the bundled Ollama 15 s after the last copy of the app exits. To remove all the shortcuts, run `uninstall-shortcuts.ps1`.

Windows doesn't let a script pin to the taskbar, so the taskbar pin is in Step 7 for the person to do.

## Step 7: things only the person can do

Tell the person, in plain words:

1. **Taskbar (optional).** Press Start, type **Budgie**, right-click **Budgie** and choose **Pin to taskbar**. Do the same for **Budgie - Stop (game mode)** to have one-click game mode.
2. **Microphone.** Tray icon → Settings → General → Microphone. "default" uses the Windows default input.
3. **Tray icon.** If it's hidden, turn on **wisperclone-rs** under Windows Settings → Personalisation → Taskbar → Other system tray icons.
4. **Personal context (recommended).** In Settings → Personal, add a few short lines about who they are (role, company, country), their spelling (Australian, British or American English), speaking habits to clean out ("basically", "I mean"), and date style. Then add the names and jargon they use. The cleanup model reads this on every dictation.
5. **Other dictation tools.** If Wispr Flow, wisperclone (the Python version) or a similar tool runs, its hotkey will clash. Stop or remove it.
6. **Hotkeys.** To change them, use Settings → General. If the hands-free key overlaps the hotkey, Settings says so under the field and offers a free one. For example, Ctrl+Alt as the hotkey needs a hands-free key other than Ctrl+Alt+Space.

## Where things are

| What | Where |
|---|---|
| Settings, profile, vocabulary | `C:\Budgie\runtime\config.toml`, `profile.md`, `vocabulary.txt`, `vocabulary-mined.txt` |
| Log, history, recovery files for long dictations | `%LOCALAPPDATA%\wisperclone-rs\` |
| Speech model, GPU libraries | `C:\Budgie\runtime\` |
| Bundled Ollama and its model | `C:\Budgie\ollama\`, `C:\Budgie\ollama-models\` |
| Licences of bundled components | `NOTICES.md`, `licenses\` |

## Updating

A new version comes as a new release. Run `stop-budgie.ps1`, then keep a copy of the four files in `C:\Budgie\runtime\` listed above, plus `C:\Budgie\runtime\models\` and `C:\Budgie\ollama-models\` so the models need no new download. Replace `C:\Budgie` with the new version, put those back, and start Budgie again.
