# Budgie (wisperclone-rs)

Rust rebuild of the Python wisperclone dictation app, being renamed Budgie. Plan and status: `2026-12-16-wisperclone-rs-plan.md`.

## Releases

Every new version is released with `packaging/build-package.ps1 -Publish`, never by hand. It builds the exe, assembles the standalone package (program, GPU libraries, speech model, bundled Ollama and cleanup model, `INSTALL-FOR-CLAUDE.md`), zips it, splits it into parts under 2 GB, tags `v<version>` and uploads the GitHub Release. So the download always matches the code.

1. Bump `version` in `Cargo.toml` and commit. The script refuses an uncommitted tree or a version that is already tagged.
2. Run `powershell -ExecutionPolicy Bypass -File packaging/build-package.ps1` and test from the unzipped `dist\budgie-<version>\` (steps 2–4 of `packaging/INSTALL-FOR-CLAUDE.md`).
3. Run it again with `-Publish`.

When the app gains a file it needs at run time, add it to `build-package.ps1` and to `packaging/INSTALL-FOR-CLAUDE.md` in the same change. The build machine needs the Python wisperclone folder beside this one (GPU libraries and speech model), Ollama installed, and `qwen3:8b` pulled.
