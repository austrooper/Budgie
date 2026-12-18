# Budgie (crate: wisperclone-rs)

Local push-to-talk dictation for Windows in Rust. Public repo, MIT. History of the rewrite: `docs/rust-rewrite-plan.md`.

## Releases

Every new version is released with `packaging/build-installer.ps1 -Publish` (or the release workflow), never by hand. It builds the exe, stages it with the scripts and default settings, builds `dist\BudgieSetup-<version>.exe` with Inno Setup (`packaging/budgie.iss`), tags `v<version>` and uploads the GitHub Release.

1. Bump `version` in `Cargo.toml` and commit. The script refuses an uncommitted tree or a version that is already released.
2. Run `powershell -ExecutionPolicy Bypass -File packaging/build-installer.ps1` and test the installer (install into a spare folder with `/DIR=`; note it replaces the Start menu shortcuts).
3. Run it again with `-Publish`.

The installer never carries models or GPU libraries. `packaging/setup-budgie.ps1` downloads them at install time from the pins in `packaging/components.json` (URL, size, SHA-256). To move to a new version of any of them, update the pin there and test a fresh install. When the app gains a file it needs at run time, add it to `build-installer.ps1` (staging) in the same change.
