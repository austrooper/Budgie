# Install Budgie on this computer: instructions for Claude

You are Claude Code, running on a Windows computer where the person wants Budgie installed. Follow the steps in order. Run each check and show its output before moving on. If a check fails, stop and tell the person; do not work around it.

## What Budgie is

Push-to-talk dictation for Windows that runs entirely on this computer. The person holds a hotkey and speaks. Parakeet (speech to text) runs on the NVIDIA graphics card. A bundled Ollama with the `qwen3:8b` model removes filler words, fixes punctuation and matches the tone of the app in use. The text is pasted at the cursor and left on the clipboard. Nothing goes to the internet, and nothing needs downloading: the package carries every program, library and model.

- Hold **Ctrl+Win** to dictate; let go to stop. A quick tap locks hands-free; tap again to stop.
- **Ctrl+Alt+Space** starts hands-free; press again to stop.
- A small pill on screen shows listening and working. A tray icon gives Pause, Settings, History, Log, Restart and Quit.

## Step 0: put the package together

The download is a zip split into parts (`budgie-<version>.zip.001`, `.002`, ...), because GitHub limits each file to 2 GB. If the folder already holds an unzipped `budgie-<version>` folder, skip to Step 1.

Otherwise, in the folder with the parts, `join-parts.ps1` and `SHA256SUMS.txt`:

```powershell
powershell -ExecutionPolicy Bypass -File join-parts.ps1
```

It must print `Checksum OK`. If it reports a mismatch, a part is incomplete: ask the person to download that release again.

Unzip to `C:\Budgie` (a short path with no spaces; the shortcuts hold this path). About 8 GB unzipped, so check there is at least 20 GB free first:

```powershell
Get-PSDrive C | Select-Object Used, Free
Expand-Archive budgie-<version>.zip C:\Budgie-unzip
Move-Item C:\Budgie-unzip\budgie-<version> C:\Budgie
Remove-Item C:\Budgie-unzip
```

Use the real version in place of `<version>`. `Expand-Archive` takes several minutes because the cleanup model is one 5 GB file. If it fails on that file, use `tar -xf budgie-<version>.zip -C C:\Budgie-unzip` instead.

Every command below runs in PowerShell from `C:\Budgie`.

## Step 1: check the hardware

```powershell
cd C:\Budgie
nvidia-smi
```

Needed:

- An NVIDIA GPU. The development machine has 12 GB of graphics memory and uses about 7–10 GB at peak with both models loaded. On 8 GB expect the cleanup model to spill into system memory and run several times slower.
- The header of `nvidia-smi` must show **CUDA Version: 13.0 or higher** (that is the driver's limit; the bundled libraries are CUDA 13). If it is lower, the person must update the NVIDIA driver and reboot.
- If `nvidia-smi` is not found, there is no NVIDIA driver. Stop and tell the person: this package needs an NVIDIA GPU.

## Step 2: check the program starts and finds the microphone

```powershell
.\wisperclone-rs.exe --list-mics
```

It lists the input devices. If Windows SmartScreen or the company's antivirus blocks the program, stop and tell the person: it is an unsigned internal build and needs an exception from IT.

## Step 3: start the bundled cleanup model and run the end-to-end test

```powershell
powershell -ExecutionPolicy Bypass -File start-budgie.ps1 -OllamaOnly
.\check-dictation-flow.exe --root runtime
```

The first line starts Budgie's own Ollama on port 11435 (separate from any Ollama already installed). The test plays recorded speech through the real hotkey logic, recorder, speech model and cleanup model, with a fake microphone and clipboard, so it pastes nothing. It takes about two minutes. The last line must say all cases pass. If anything fails, show the person the full output.

If the test reports the speech model ran on the CPU, or a CUDA or cuDNN error, re-check Step 1.

## Step 4: start Budgie and try it

```powershell
powershell -ExecutionPolicy Bypass -File start-budgie.ps1
Start-Sleep 20
Get-Content "$env:LOCALAPPDATA\wisperclone-rs\wisperclone-rs.log" -Tail 10
```

The log should show the speech model ready on CUDA and "Ready". Ask the person to click into Notepad, hold Ctrl+Win and say a sentence. It should be pasted about a second after they let go.

## Step 5: start with Windows

```powershell
powershell -ExecutionPolicy Bypass -File install-shortcuts.ps1
```

Adds "Budgie" to the Desktop (start by hand) and the Startup folder (start at sign-in). To remove them: `uninstall-shortcuts.ps1`. To stop Budgie and its bundled Ollama: `stop-budgie.ps1`. Quitting from the tray also frees GPU memory: `start-budgie.ps1` runs `watch-budgie.ps1`, which stops the bundled Ollama 15 s after the last copy of the app exits.

## Step 6: things only the person can do

Tell the person, in plain words:

1. **Microphone.** Tray icon → Settings → General → Microphone. "default" uses the Windows default input.
2. **Tray icon.** If it is hidden, turn on **wisperclone-rs** under Windows Settings → Personalisation → Taskbar → Other system tray icons.
3. **Personal context (recommended).** In Settings → Personal, add a few short lines about who they are (role, company, country), their spelling (Australian, British or American English), speaking habits to clean out ("basically", "I mean"), and date style; then the names and jargon they use. The cleanup model reads this on every dictation. The profile starts with two generic lines (`C:\Budgie\runtime\profile.md`).
4. **Other dictation tools.** If Wispr Flow, wisperclone (the Python version) or a similar tool runs, its hotkey will clash. Stop or remove it.
5. **Hotkeys.** If Ctrl+Alt+Space is already used by another app, change it in Settings → General → Hands-free key.

## Where things are

| What | Where |
|---|---|
| Settings, profile, vocabulary | `C:\Budgie\runtime\config.toml`, `profile.md`, `vocabulary.txt`, `vocabulary-mined.txt` |
| Log, history, recovery files for long dictations | `%LOCALAPPDATA%\wisperclone-rs\` |
| Speech model, GPU libraries | `C:\Budgie\runtime\` |
| Bundled Ollama and its model | `C:\Budgie\ollama\`, `C:\Budgie\ollama-models\` |
| Licences of bundled components | `NOTICES.md`, `licenses\` |

## Updating

A new version comes as a new release. Run `stop-budgie.ps1`, keep a copy of the four files in `C:\Budgie\runtime\` listed above, replace `C:\Budgie` with the new version, put the four files back, and start Budgie again.
