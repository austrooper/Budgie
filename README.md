<p align="center"><img src="docs/images/budgie-logo-512.png" width="140" alt="Budgie logo"></p>

<h1 align="center">Budgie</h1>

<p align="center"><b>Push-to-talk dictation for Windows that runs entirely on your own graphics card.</b><br>
Hold a key, speak, let go, and clean, punctuated text appears wherever your cursor is.</p>

<p align="center"><a href="https://github.com/austrooper/Budgie/releases/latest"><b>Download the installer</b></a></p>

<p align="center"><img src="docs/images/budgie-demo.gif" alt="The Budgie pill going from Ready to Listening, Transcribing, Cleaning up and Pasted"></p>

## Why Budgie

- **Private by design.** Speech recognition and text cleanup both run on your own NVIDIA GPU. After the one-off install download, nothing you say leaves your computer.
- **Fast.** On an RTX-class card, speech to text takes about 0.1 s and cleanup 0.15 to 0.5 s, so text is pasted about a second after you let go.
- **Writes like you would type.** A local language model removes "um" and "you know", fixes punctuation and casing, turns spoken lists into real bullet points, and keeps your names and jargon spelt the way you spell them.
- **Matches the app you're in.** Emails come out as warm, complete paragraphs, chat stays short and casual, terminals and code editors keep commands exactly as spoken, and instructions to AI assistants come out as clear prompts.
- **Handles long dictation.** Press a second hotkey to talk hands-free for minutes at a time. Budgie transcribes in pieces while you speak and keeps a recovery file in case anything goes wrong.
- **Shows its work.** A small on-screen pill shows your words live as you speak (the voice ticker), then what it's doing and what it pasted.

## Install

1. Download **`BudgieSetup-<version>.exe`** from the [latest release](https://github.com/austrooper/Budgie/releases/latest) and run it. No admin rights are needed: it installs for your Windows account only.
2. At the end, a window downloads the GPU libraries and the two AI models, about 11 GB in total. Each comes from its original source (PyPI, GitHub, Hugging Face and the Ollama library), pinned to an exact version and checked by SHA-256. If the download is interrupted, run **Budgie - Finish setup** from the Start menu and it carries on where it stopped.
3. Hold **Ctrl+Win** and speak.

The installer adds Budgie to the Start menu, can start it when you sign in, and adds a **Budgie - Stop (game mode)** shortcut. To pin either to the taskbar, find it in the Start menu, right-click it and choose **Pin to taskbar**.

> **"Windows protected your PC"?** The installer isn't code-signed yet, so Windows SmartScreen may warn you the first time. Choose **More info**, then **Run anyway**. Code signing is on the way.

### What you need

| | |
|---|---|
| Windows | Windows 11, 64-bit (Windows 10 should work but is untested) |
| Graphics card | NVIDIA, with about 8 GB or more of graphics memory (Budgie uses 7 to 10 GB with both models loaded) |
| Driver | One that supports CUDA 13 or later. `nvidia-smi` shows this in its header. |
| Disk | About 16 GB free |

## Using Budgie

| Do this | To |
|---|---|
| Hold **Ctrl+Win**, speak, let go | Dictate. The text is pasted at the cursor and left on the clipboard. |
| Tap **Ctrl+Win** quickly | Lock hands-free. Tap again to stop. |
| **Ctrl+Alt+Space** | Start a long hands-free dictation. Press again to stop. |
| Tray icon | Pause, Settings, History, Log, Restart and Quit |
| **Budgie - Stop (game mode)** | Stop Budgie and free its graphics memory (about 10 GB) before gaming. Quitting from the tray does the same. |

### Make it yours

Open **Settings** from the tray icon:

- **General:** microphone, hotkeys (Settings warns you if two hotkeys clash and suggests a free one), sounds and the pill.
- **Personal:** a few lines about you that the cleanup model reads on every dictation, such as your role, your spelling (Australian, British or American English) and words you tend to overuse. Add the names, products and jargon you use, and Budgie keeps them spelt correctly. A line like `get hub => GitHub` fixes a word the speech model keeps mishearing.
- **Apps** and **Tones:** which tone each app gets (email, document, chat, technical or AI prompt), by program name or window title, and what each tone sounds like.

If another dictation tool such as Wispr Flow is running, its hotkey will clash with Budgie's. Close it or change one of the hotkeys.

## How it works

```
 microphone ──► Parakeet TDT 0.6B v2 ──► qwen3:8b via Ollama ──► paste at cursor
                speech to text            cleanup and formatting
                (ONNX Runtime, CUDA)      (private port 11435)
```

- **Speech to text:** NVIDIA's [Parakeet TDT 0.6B v2](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v2), run through ONNX Runtime on CUDA, with a log-mel front end and TDT decoder written in Rust.
- **Cleanup:** [Qwen3 8B](https://ollama.com/library/qwen3) on Budgie's own copy of [Ollama](https://ollama.com). It runs on a private port and keeps its model in Budgie's folder, so it never interferes with an Ollama you already have. Deterministic passes before and after the model handle slang, paragraphs, spelling and known mishearings. If the model takes longer than 6 s, Budgie pastes the raw transcript rather than keep you waiting.
- **The app:** Rust, using the Windows APIs directly for the keyboard hook, clipboard and paste, `cpal` for the microphone, and `egui` for Settings.

Your settings are in `runtime\` in the install folder. The log, history and recovery files are in `%LOCALAPPDATA%\wisperclone-rs\`. (The program is still called `wisperclone-rs.exe` inside; it's a Rust rebuild of an earlier Python app.)

## Build from source

You need [Rust](https://rustup.rs) (MSVC toolchain) and [Inno Setup 6](https://jrsoftware.org/isinfo.php) (`winget install JRSoftware.InnoSetup`).

```powershell
cargo build --release
powershell -ExecutionPolicy Bypass -File packaging\build-installer.ps1
```

That writes `dist\BudgieSetup-<version>.exe`. Everything the installer downloads is pinned in [`packaging/components.json`](packaging/components.json). The test tools in `src/bin/` (`check-dictation-flow`, `check-cleanup`, `check-settings`, `compare-asr`) exercise the pipeline end to end.

## Privacy

Budgie connects to the internet only during setup, to download the GPU libraries and models listed in [`packaging/components.json`](packaging/components.json) from their original sources. After that it talks only to its own copy of Ollama on your computer (127.0.0.1). It sends no telemetry, has no accounts and will not transfer any information to other networked systems unless you specifically ask it to. Your dictation history stays in `%LOCALAPPDATA%\wisperclone-rs\` and you can turn it off in Settings.

## Code signing policy

Code signing for Budgie releases is being set up with SignPath Foundation. Once approved: free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- Committers and reviewers: [austrooper](https://github.com/austrooper)
- Approvers: [austrooper](https://github.com/austrooper)

Every release is built from this repository by GitHub Actions ([`.github/workflows/release.yml`](.github/workflows/release.yml)), and each signing request is approved by hand.

## Licence and credits

Budgie is released under the [MIT licence](LICENSE).

It stands on the shoulders of NVIDIA's Parakeet (CC-BY-4.0), Alibaba's Qwen3 (Apache 2.0), Ollama (MIT), ONNX Runtime (MIT) and NVIDIA's CUDA and cuDNN libraries. None of these are included in this repository or the installer. They're downloaded from their own sources at install time, under their own licences. See [`packaging/NOTICES.md`](packaging/NOTICES.md).
