# Budgie

Local push-to-talk dictation for Windows, written in Rust (the crate is still called `wisperclone-rs`). Hold the hotkey and speak, and cleaned-up text is pasted at the cursor. Speech-to-text (NVIDIA Parakeet TDT 0.6B v2, ONNX Runtime on CUDA) and text cleanup (Qwen3 8B through a bundled Ollama on port 11435) both run on the GPU, offline.

This is the development repo, and this PC (Ryzen 7800X3D, RTX 5090 32 GB) is the development machine. The installed copy runs from `C:\Budgie`.

## Layout

| Path | What it is |
|---|---|
| `src/` | The app (`main.rs`), with `settings.rs` (Settings window), `overlay.rs` (on-screen pill), `asr.rs`, `cleanup.rs`, `hotkey.rs`, `session.rs` |
| `src/bin/` | Test tools: `check-dictation-flow` (end-to-end), `check-cleanup`, `check-settings`, `compare-asr` |
| `packaging/` | Scripts and default settings shipped in the package, and `build-package.ps1` for releases |
| `assets/` | Icons |
| `CLAUDE.md`, `2026-12-16-wisperclone-rs-plan.md` | Release process, and the plan and status of the Rust rewrite |

Build output (`target/`, `dist/`), programs, GPU libraries and models are never committed. Those come with the release package.

## Changes on this machine since 0.2.0

1. **Warm-up at start.** On a cold GPU the first cleanup request took about 5 s, past the time limit, so the raw transcript was pasted. `packaging/start-budgie.ps1` now sends one warm-up request before the app starts.
2. **Cleanup time limit** raised from 4 s to 6 s (`timeout_seconds`).
3. **Quit frees all GPU memory.** Quitting from the tray used to free only the speech model (about 4.5 GB), and Ollama kept the cleanup model (about 6 GB) for 30 more minutes. `packaging/watch-budgie.ps1` stops the bundled Ollama 15 s after the last copy of the app exits. The wait matters, because Budgie applies Settings by starting a new copy of itself.
4. `start-budgie.ps1` doesn't start a second copy of the app if one is already running, and `stop-budgie.ps1` ignores processes that have already exited.

Measured on this PC once warm: speech-to-text takes about 0.1 s and cleanup 0.15 to 0.5 s.

`original/` holds the unchanged 0.2.0 versions of the two scripts first changed here. It's kept for reference, and git history has them too.

## Everyday use

- **Start:** the "Budgie" shortcut (Desktop, Start menu), or it starts at sign-in.
- **Before gaming:** tray → Quit, or the "Budgie - Stop (game mode)" shortcut. This frees about 10 GB of GPU memory.
- **Log:** `%LOCALAPPDATA%\wisperclone-rs\wisperclone-rs.log`
