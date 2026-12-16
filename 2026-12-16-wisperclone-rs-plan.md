# Plan: wisperclone-rs, Rust rebuild of wisperclone

Spec: the Python app at `../wisperclone` (read only). Python stays the reference until Rust reaches parity.

## Phase 1: speech recognition CLI
- [x] Rust toolchain (GNU target, WinLibs MinGW; no admin, no MSVC)
- [x] NeMo-matching log-mel front end (`src/mel.rs`)
- [x] Parakeet TDT on `ort` 2.0.0-rc.14, encoder on CUDA with nc1d padding, decoder/joint on CPU, greedy TDT (`src/asr.rs`)
- [x] Compare against Python on `tests/samples`: 10 of 10 transcripts match, front-end max diff 1e-5 (2e-4 on the 5-minute file)
- [x] Speed check (2026-12-16): Rust and Python level when run back to back (5-min file 30.5 vs 29.8 s, 26.9 vs 23.7 s; short clips within about 0.4 s either way). The earlier 27.0 vs 17.6 s gap was GPU conditions, not Rust. Decoder is 0.5-1.3 s of the 5-min total, so no decoder rewrite. `WC_PROFILE=1` prints the front end / encoder / decoder split
- [x] Encoder takes about 3 s on 11-14 s clips when the GPU is shared: cause found and fixed in Phase 3 (memory arena shrinkage)

## Phase 2: dictation core
- [x] Microphone capture via cpal (WASAPI), device by name from config, downmix and resample to 16 kHz (`src/audio.rs`)
- [x] Hold key (Ctrl+Win) via low-level keyboard hook, tap to lock hands-free (`src/hotkey.rs`, `src/win32.rs`)
- [x] Hands-free key (default Ctrl+Alt+Space; overlapping key choices refused). Ported from Python 531f5d6
- [x] Session type the test drives, events dispatched in key order (`src/session.rs`; Python 531f5d6)
- [x] Long dictations in pieces while speaking, paragraph joining, recovery file; helper started with the recording (`src/longform.rs`)
- [x] Silence pastes nothing (peak under 0.005 skips the model; Python 531f5d6)
- [x] Clipboard (plain + HTML for rich-paste styles) and Ctrl+V with scan codes (`src/win32.rs`, `src/richtext.rs`)
- [x] End-to-end flow test `check-dictation-flow`: 11 of 11 pass (2026-12-16)
- [x] Real microphone check (`--mic-check`) and hook start-up on this PC
- [ ] Live dictation with real key presses into real apps (needs the user; Python app must be stopped, or run Rust with `--combo`/`--toggle` set to other keys)
- [ ] History file (Python writes `logs/history.jsonl`; Rust's goes under `%LOCALAPPDATA%\wisperclone-rs`)
- [ ] Phase 2 gaps knowingly left: tray pause menu (Phase 4), chimes (Phase 4), restart/watchdog (Phase 5)

## Phase 3: cleanup
- [x] Decision (2026-12-16): Ollama `qwen3:8b` first, for parity with Python and because the model is already installed. Embedded llama.cpp stays an option for packaging (Phase 5)
- [x] Ollama cleaner: same prompt texts (extracted verbatim into `src/prompts/`), JSON schema output, tone per app, prompt detection, "the speaker" correction (`src/cleanup.rs`)
- [x] Deterministic passes: slang, paragraphs, length check, spelling and known mishearings (`src/cleanup.rs`, `src/personal.rs`)
- [x] Personal context: profile, vocabulary, glossary and term-file matching as rapidfuzz `fuzz.ratio` (`src/personal.rs`)
- [x] Speech recognition and cleanup take turns on the GPU (Python 531f5d6)
- [x] A piece whose cleanup times out shows the error (warn pill), raw text kept (Python 531f5d6)
- [x] `check-cleanup`: 81 of 81 requests identical to Python, 81 of 81 final texts, 15 of 15 strings on all five rule passes. Found and fixed: Windows line endings in profile.md
- [x] Live model: 18 of 18 samples cleaned in 0.37-0.98 s on a warm model. On the first run after a model reload, 5 requests hit the 4 s limit and fell back to raw text
- [x] Flow test with cleanup: 11 of 11 pass
- [x] Crowded-GPU slowdown fixed (2026-12-16). Cause: ONNX Runtime's GPU memory arena kept its high-water mark, and with Ollama, the Python app and Windows on the same 12 GB card, up to 6.1 GB of the encoder's memory spilled to system RAM (measured with the `GPU Process Memory` counters, `tools/gpu-memory-run.ps1`). Fix: `memory.enable_memory_arena_shrinkage = gpu:0` on encoder runs (`WC_NO_SHRINK=1` turns it off for comparison). Flow test wait after stop 0.8-1.7 s (was 3.5-6.6 s), long dictation 2.4 s (was 6.9 s), spill 76 MB (was 6.1 GB); transcripts still 10 of 10 identical
- [ ] Offer the same one-line fix to the Python app (its `asr.py` runs the encoder the same way); not applied here, the Python folder is read-only to this work
- [ ] History file and warm-up retries surfaced on the pill (Phase 4)

## Phase 4: interface
- [x] Tray icon and menu (status, Pause, Settings, History, Log, Restart, Quit), parrot icons embedded, light-taskbar icon, shown on the Windows 11 taskbar on first run (`src/tray.rs`)
- [x] Pill overlay: same layout, colours, waveform, timings and stuck-pill safety nets as Python; per-pixel-alpha layered window, never takes focus (`src/overlay.rs`)
- [x] Chimes synthesised in code (`src/sounds.rs`)
- [x] History (JSON lines plus readable view) and log file under `%LOCALAPPDATA%\wisperclone-rs` (Python's own history is not touched)
- [x] `--demo-ui`: steps the tray and pill through every state; `WC_PILL_PNG_DIR` saves each pill frame. Checked: 10 of 10 frames, and a screen grab of the pill on the real desktop
- [x] Restart (fresh copy waits for the single-instance lock) and Quit (removes the tray icon)
- [x] Settings window (`--settings`, own process, egui): tabs General, Cleanup, Output, Apps, Tones, Personal with Python's fields, hints and validation; comments in config.toml kept; "Save and restart" exits 3 and the app restarts (`src/settings.rs`)
- [x] `check-settings`: Save on copies matches Python's settings window: 5 of 6 files byte-identical, config.toml after edits holds identical settings (one new app rule sits above the [titles] comment instead of below it). Found and fixed: rounding 5.25 to 5.3 instead of Python's 5.2
- [x] Each tab checked from the window's own picture (`WC_SETTINGS_TAB`, `WC_SETTINGS_SHOT`, drawn off screen). Fixed: Apps and Personal editing rows were pushed off the bottom
- [ ] Settings edit the same config.toml, profile.md and vocabulary.txt as the Python app (one set of settings for both). Decide whether Rust should keep its own copy once it replaces Python
- [ ] Exe is 25.5 MB with the settings UI; strip symbols in Phase 5
- [ ] Live check with real keys: tray, pill, chimes, paste into real apps (needs the user)

## Speed and identity (2026-12-16)
- [x] Memory: hand GPU working memory back only after clips over 30 s (shrinking after every clip cost 0.05-0.2 s). Same rule added to the Python app (wisperclone 0997526): its peak GPU memory 9.9 GB -> 5.4-7.2 GB
- [x] Cleanup time measured: reading the 1,700-token instructions is cached (34 ms); writing the answer is nearly all of it (40-60 tokens at about 75 per second = 0.5-0.8 s)
- [ ] Halve the wait: try a smaller cleanup model (qwen3:4b, not installed) side by side with qwen3:8b on the samples; needs the user's OK to download
- [x] Budgie icons in the colours of the user's photo: tray icon is the full-colour budgie plus a status dot; app icon for the settings window (`tools/make-budgie-icons.py`)
- [ ] Rename to Budgie across both repositories (tray title, data folder, single-instance lock, window titles, repo names under the COE convention)

## Phase 5: packaging and rollout
- [x] Standalone package (2026-12-17): `packaging/build-package.ps1` stages the exe, ONNX Runtime + CUDA/cuDNN DLLs (in the `runtime\.venv` layout `src/runtime.rs` expects, no code change), the Parakeet model, a trimmed Ollama (CUDA 13, Vulkan, CPU) and qwen3:8b on private port 11435, plus launcher, shortcuts, licences and `INSTALL-FOR-CLAUDE.md`. 10.1 GB staged, 8.8 GB zip in 5 parts under 2 GB. Tested from the joined, unzipped package: checksum OK, flow test 11 of 11, app starts on CUDA with the bundled model
- [x] Every release goes through `build-package.ps1 -Publish` (tags `v<version>`, uploads the GitHub Release); it refuses a dirty tree or an existing tag (see CLAUDE.md)
- [ ] DLLs beside the exe instead of the `runtime\.venv` layout (cosmetic; needs a `src/runtime.rs` change)
- [x] Model download on first run: not needed, the package carries the models
- [ ] Code signing
- [ ] Installer / single-folder distribution for the COE
