# CLAUDE.md — guidance for AI agents working on CCV

This file is read automatically by Claude Code (and similar coding agents) when they enter the repo. Anything here is treated as a binding instruction for how to work on the project.

The repo only ships what is needed to run and release CCV, so the developer notes that used to live in `DEVELOPMENT.md` are condensed under **Project context** at the end of this file. For the user-facing intro, see [README.md](../README.md).

## Hard rules

### 1. Always update the changelog

Whenever you add a feature, fix a bug, change behavior, or refactor anything user-visible, you **must** update [CHANGELOG.md](../CHANGELOG.md) **in the same commit** as the code change. No exceptions.

- Use [Keep a Changelog](https://keepachangelog.com) sections: `Added` / `Changed` / `Deprecated` / `Removed` / `Fixed` / `Security`.
- Each bullet should be one sentence describing the user-visible effect (or the under-the-hood change if no UX impact). Don't paste commit hashes.
- If there's no entry for the current version yet, create a new heading at the top following SemVer.

### 2. Bump the version on every release

The `version` in [Cargo.toml](../Cargo.toml) is the app version (`APP_VERSION` in `src/paths.rs` reads it). Bump it according to SemVer (see **SemVer** below) and refresh `Cargo.lock` (`cargo build`). When you bump it, also add the matching `## [X.Y.Z] — YYYY-MM-DD` heading in `CHANGELOG.md` and the link reference at the bottom of that file.

### 3. Releases are built by CI, not by hand

Pushing a tag matching `v*` triggers [`.github/workflows/release.yml`](../.github/workflows/release.yml), which builds `ccv.exe` on a Windows runner and publishes a GitHub Release with the `.exe` attached. Don't build release assets by hand and `gh release create` them unless CI is broken — divergence between hand-built and CI-built binaries is a maintenance trap.

### 4. The version label in the GUI links to the GitHub CHANGELOG

Don't reintroduce an in-app changelog popup. Clicking the version label in the **System** panel opens `APP_CHANGELOG_URL` (`https://github.com/manucruzleiva/ccv/blob/main/CHANGELOG.md`) in the user's default browser. The single source of truth for release notes is the file in the repo.

### 5. Author identity for commits inside this repo

The repo-local `git config` is set to:
```
user.name  = manucruzleiva
user.email = 153244278+manucruzleiva@users.noreply.github.com
```
Don't change these and don't commit with a global identity that exposes a real email.

### 6. Commit messages must be clear and explain the *why*

Every commit message has a one-line subject (~70 chars max, imperative mood, no trailing period) followed by a body that describes the change in enough detail that a future reader doesn't have to read the diff to understand it.

- **Subject** — what the commit does, in one line. Don't dump file names; describe the user/dev-visible effect. Examples: `Reduce stop-record latency from 15s to <3s`, `Drop the in-app changelog popup`. Avoid generic openers like `Update X` or `Fix bug`.
- **Body** — wrap at ~72 chars. If the change spans more than one concern, use a bullet per concern. State the *why* and any non-obvious tradeoff, not just the *what*. The diff already shows what; the message has to add context the diff can't carry: motivation, prior incident, alternatives rejected, follow-up TODOs.
- **Don't paste commit hashes, issue links, or `Co-Authored-By` lines unless the user asked.** Don't write summaries that just recapitulate file names — those are visible in `git log --stat`.
- **Bad:** `Update README and add workflow`. **Good:** `Add CI release pipeline + rewrite README for end users` followed by a short body that says why the docs were split and what the workflow does.

A commit message is the only piece of context that travels with the commit forever. Treat it like documentation, not a confirmation receipt.

## Don'ts (style)

- Don't add native message boxes for non-blocking info — prefer toasts or the status line. (Native dialogs are fine for confirmations: egui popups over the video would sit under ffplay's embedded window.)
- Don't hard-code colors in widgets; take them from the `Pal` built by `palette()` in `gui.rs` so theme and accent changes apply everywhere.
- After mutating `cfg` in the GUI call `App::changed()` (debounced save + diagnostics refresh); never call `Config::save()` from a widget handler.

### Keep the repo lean

Only files needed to run, build or release CCV belong in the repo (plus `README.md`, `LICENSE` and `CHANGELOG.md`, which the app and the release workflow use). Don't add design notes, planning docs or other developer documents at the top level; put agent / developer guidance in this file.

## Project context

- **Language:** CCV was a single-file Python/Tk app until v0.8.x; Manu decided on 2026-12-17 to rewrite it in Rust, shipped as v1.0.0. The Python version lives only in git history.
- **Layout:** `src/` is the app: `main.rs` (CLI + entry), `gui.rs` (egui window), `pipeline.rs` (ffmpeg/ffplay/recorder + stream tee), `capture.rs` (screenshots, clipboard), `diagnostics.rs`, `config.rs`, `ffmpeg.rs` (tool lookup + output parsing), `update.rs` (OTA), `audio.rs` (Windows audio session volume), `win.rs` (HWND embedding), `i18n.rs` (es/en strings), `paths.rs`. `assets/` holds the icons (`icon.png` is the RGBA source; `icon.ico`, `logo-28.png`, `logo-96.png` are derived from it). `installer/ccv.iss` is the Inno Setup script. `bin/` (gitignored) holds `ffmpeg.exe` / `ffplay.exe`.
- **Stack:** Rust (stable), eframe/egui (glow), ffmpeg via DirectShow, `windows`/`windows-sys` for Win32 + Core Audio, `rfd` for folder pickers and confirm dialogs. HTTP for updates goes through Windows' `curl.exe` so the exe carries no TLS stack.
- **Pipeline:** one master ffmpeg captures the card and writes matroska to stdout; `pipeline::Tee` copies it to ffplay (preview, embedded with `SetParent`) and, when recording, to a second ffmpeg that encodes. Recording never restarts the preview.
- **Run from source:** put the ffmpeg binaries in `bin/` or on `PATH`, then `cargo run` (window) or `cargo run -- <command>`. Commands: `console`, `preview`, `screenshot`, `record`, `setup`, `settings`, `devices`, `diagnose`, `shortcut`, `--version`. `cargo test` runs the unit tests; CI runs `cargo clippy -- -D warnings`.
- **Checking the window from Linux:** the egui window renders in the cloud container under `xvfb-run` once `libxkbcommon-x11-0` and mesa are installed; embedding, Segoe fonts and audio sessions need Windows.
- **Config:** `~/.ccv.json`, or `ccv.json` next to the exe when a `ccv.portable` marker sits beside it (the portable zip ships one).
- **Releasing:** bump the version in `Cargo.toml`, add the CHANGELOG section + link, merge, then either push a `vX.Y.Z` tag or run the **Release** workflow on `main` with `publish: true` (workflow_dispatch; it creates the tag itself, which is the route to use from a cloud session that can't push tags). CI refuses a tag that doesn't match that version (or one that already exists) and publishes `ccv-setup.exe`, `ccv-portable.zip`, `ccv.exe` and `SHA256SUMS.txt`.
- **OTA invariants:** the in-app updater picks an asset by install mode (`paths::detect_install_mode()`: `Installed` (unins000.exe beside the exe) → `ccv-setup.exe`, `PortableDir` (bin/ beside the exe) → `ccv-portable.zip`, `PortableExe` → `ccv.exe`, which packs ffmpeg inside via the `bundled-ffmpeg` feature) and refuses any download not matching `SHA256SUMS.txt`. Never rename these assets, never drop the checksums, and never change the installer `AppId`, or every installed copy stops updating.

### SemVer

- **MAJOR** — breaking change to the config schema, CLI, or supported platforms.
- **MINOR** — new feature or non-trivial behavior change.
- **PATCH** — bug fix, perf tweak, or doc-only change.
