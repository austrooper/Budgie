# Budgie

Matthew's setup for **Budgie**, a local push-to-talk dictation app for Windows: hold **Ctrl+Win**, speak, and cleaned-up text is pasted at the cursor. Speech-to-text (NVIDIA Parakeet TDT 0.6B v2) and text cleanup (Qwen3 8B through a bundled Ollama on port 11435) both run on the GPU, offline.

This repo holds **only the scripts and settings** for this PC (RTX 5090, 32 GB). The Budgie package itself (`budgie-0.2.0.zip`, about 9.4 GB: the programs, the NVIDIA libraries and the models) isn't in this repo and must come from the Budgie release.

## Contents

| Path | What it is |
|---|---|
| `start-budgie.ps1` | Starts the bundled Ollama, warms up the cleanup model, then starts Budgie and its quit watcher |
| `watch-budgie.ps1` | *Added.* When Budgie quits (tray → Quit), stops the bundled Ollama to free GPU memory |
| `stop-budgie.ps1` | Stops Budgie and its bundled Ollama (game mode) |
| `install-shortcuts.ps1` / `uninstall-shortcuts.ps1` | Desktop and Startup shortcuts |
| `runtime/config.toml` | Settings: hotkeys, mic, cleanup model, per-app tone |
| `runtime/profile.md`, `runtime/vocabulary*.txt` | Personal context and spelling list read by the cleanup model |
| `original/` | The unchanged 0.2.0 versions of the two files changed here |

## Changes from Budgie 0.2.0

1. **Warm-up at start.** On a cold GPU the first cleanup request took about 5 s, longer than the time limit, so Budgie pasted the raw transcript. `start-budgie.ps1` now sends one warm-up request before the app starts.
2. **Cleanup time limit** raised from 4 s to 6 s (`timeout_seconds` in `config.toml`).
3. **Quit frees all GPU memory.** Before, tray → Quit freed only the speech model (about 4.5 GB), and Ollama held the cleanup model (about 6 GB) for 30 more minutes. `watch-budgie.ps1` fixes that.
4. `start-budgie.ps1` doesn't start a second copy of the app if one is already running.

Measured on this PC once warm: speech-to-text takes about 0.1 s and cleanup 0.15 to 0.5 s. About 10 GB of graphics memory is in use while Budgie runs.

## Install on this PC

1. Unzip the Budgie release to `C:\Budgie` and follow its `INSTALL-FOR-CLAUDE.md`.
2. Copy this repo's files over the top: the root scripts into `C:\Budgie\`, and `runtime\*` into `C:\Budgie\runtime\`.
3. Run `install-shortcuts.ps1`.

## Everyday use

- **Start:** the "Budgie" shortcut (Desktop, Start menu, taskbar), or it starts at sign-in.
- **Before gaming:** tray → Quit, or the "Budgie - Stop (game mode)" shortcut. This frees about 10 GB of GPU memory.
- **Log:** `%LOCALAPPDATA%\wisperclone-rs\wisperclone-rs.log`

## Possible next step

Try `qwen3:14b` (about 9 GB) as the cleanup model for better formatting. Pull it into `C:\Budgie\ollama-models`, set `model` in `config.toml`, and check its speed with `check-dictation-flow.exe --root runtime` before switching. Note that `start-budgie.ps1` names `qwen3:8b` in its warm-up request.
