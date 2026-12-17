# Changelog

All notable changes to **CCV — Capture Card Viewer** are documented here.

The format is loosely based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [1.0.0] — 2026-12-17

CCV is now written in Rust. It looks and works the same, keeps your settings (`~/.ccv.json` or the portable `ccv.json`), and installed, portable and single-file copies update to it from the app as usual.

### Changed
- Rewritten from Python/Tkinter to Rust with an egui window. The app itself shrinks from a bundled Python runtime to a single small `ccv.exe` next to ffmpeg, so it starts faster and uses less memory; the single-file `ccv.exe` unpacks its ffmpeg once to `%LOCALAPPDATA%\ccv` and opens instantly after that. Its packed ffmpeg is compressed, so the download is smaller.
- The volume slider now matches what you hear: the embedded preview plays at full level and the slider sets its Windows mixer level, instead of multiplying both and sounding quieter than the percentage shown.
- Stopping a recording finalizes the file in the background, so the window never freezes while the clip is saved.
- Logs and the rolling preview frame live in `%TEMP%\ccv` instead of the install folder.
- GPU detection uses `Get-CimInstance` because `wmic` is missing from current Windows 11 installs, so NVENC advice works there again.
- Command line: running `ccv` with no command opens the window; `console`, `preview`, `screenshot`, `record`, `setup`, `settings`, `devices`, `diagnose`, `shortcut` and `--version` print to the terminal they were started from. `install` and `build` are gone (there is no Python to set up any more).
- Release workflow: builds with cargo instead of PyInstaller, and uses the Node 24 versions of the GitHub Actions it depends on.

### Removed
- Reordering sidebar sections with the ↑/↓ arrows. Sections still collapse and remember it.
- The Python sources (`ccv.py`, `requirements.txt`).

## [0.8.0] — 2026-10-21

### Added
- In-app updates (OTA) from GitHub Releases. CCV checks for a new version on startup (at most every 12 hours, toggle **Check on startup** in the **System** panel) and shows a toast plus an **Install vX.Y.Z** link; nothing is downloaded or installed until you click it and confirm. The download is verified against the release's `SHA256SUMS.txt` before anything is replaced, and CCV closes and reopens itself on the new version. Refuses to update while a recording is in progress.
- Installer (`ccv-setup.exe`, Inno Setup): per-user install into `%LOCALAPPDATA%\Programs\CCV` with Start-menu entry, optional desktop icon and a regular uninstaller. No admin rights / UAC prompt needed, so updates can run silently.
- Portable zip (`ccv-portable.zip`): the fast-starting folder build plus a `ccv.portable` marker, which makes CCV store its settings in `ccv.json` next to `ccv.exe` instead of in the user profile (pendrive-friendly). On first run it copies over any existing `~/.ccv.json`.
- `SHA256SUMS.txt` attached to every release, and `ccv --version` on the command line.
- Main action card at the top of the sidebar: a status pill (Idle / Connecting / Live / REC mm:ss), the selected capture device, a large **Start preview** button and labeled **Screenshot** / **Record** buttons, so the open → select → play → capture flow reads without hovering tooltips.
- Empty-state screen in the video area ("Connect your console") with a one-line hint and its own **Start preview** button, replacing the old grey placeholder sentence.
- Toolbar icons use the native Windows icon font (Segoe Fluent Icons on Windows 11, Segoe MDL2 Assets on Windows 10), with a Unicode fallback when neither font is installed.
- Small app logo next to the name in the sidebar header (`assets/logo-28.png`), and a larger one in the empty video area (`assets/logo-96.png`).
- Simple mode: the sidebar shows only the basics (video and audio device, quality, volume) plus a short list of shortcuts. Everything else (preview and audio tweaks, screenshot and recording options, output folders, appearance, system and updates) lives under an **Advanced settings** toggle that remembers its state.
- When advanced settings are hidden and diagnostics find a problem, a small warning chip next to the toggle shows how many issues there are and jumps straight to the diagnostics when clicked.
- Accent color picker (**Advanced settings > Appearance**): violet, blue, cyan, green, orange or pink, applied live to both themes. A thin accent gradient strip at the top of the sidebar ties it together.

### Changed
- Releases now ship four assets: `ccv-setup.exe`, `ccv-portable.zip`, the single-file `ccv.exe` (unchanged, still portable) and `SHA256SUMS.txt`. Asset names carry no version so `releases/latest/download/<name>` links stay stable.
- A release can now be cut from the Actions tab without pushing a tag: running the **Release** workflow on `main` with **publish** checked tags the commit as `v<APP_VERSION>` and publishes it (it refuses if that tag already exists). Pushing a `v*` tag still works as before.
- The release workflow also runs (build only, no publish) on pull requests that touch packaging, fails a tag whose name doesn't match `APP_VERSION`, pins PyInstaller to 6.x and logs the bundled ffmpeg version and archive hash.
- Visual overhaul: new graphite palette with a single violet accent for both themes, flatter buttons, accent-filled checkboxes and slider, slim arrowless scrollbar and themed combobox drop-downs.
- Dark theme is now the default for new installs; existing users keep the theme saved in `~/.ccv.json`.
- Sidebar sections now look like a settings list: thin divider, sentence-case title, and the reorder arrows only appear while hovering the section header.
- Window controls (minimize / fullscreen / maximize / close) sit in a title row with the app name; mute, focus mode, panel side, language and theme moved to a compact toolbar under the action card.
- Toasts, the volume overlay, tooltips and diagnostic cards were restyled: dark overlays with a colored side strip, a drawn volume bar instead of block characters, and `ⓘ` help icons instead of boxed `?` buttons.
- Stop preview turns the main button neutral and recording turns the Record button solid red, so red is reserved for "you are recording". The REC dot in the status pill blinks while recording.
- Moving the volume slider now changes the volume immediately while the preview is running, instead of only on the next start.
- Toasts use friendlier, translated wording ("Got it!", "Clip saved") instead of hard-coded Spanish strings.

### Fixed
- The app icon (`icon.png`, `icon.ico`) now has a transparent background instead of a light grey square, so it looks right on the taskbar, desktop and dark backgrounds.
- Switching theme from the GUI no longer stops halfway: the theme handler passed `bg=` to a ttk frame, which raised an error before the panel headers were recolored and before the choice was saved.

### Removed
- Developer-only documents from the repository (`DEVELOPMENT.md`, `GOAL.MD`, `assets/README.md`). The repo now only carries what is needed to run and release CCV; agent / build notes moved into `.claude/CLAUDE.md`.

## [0.7.1] — 2026-05-03

### Fixed
- Window resize by dragging the border is no longer laggy. During the drag, the embedded ffplay HWND is now moved with `SetWindowPos(SWP_NOREDRAW)` (the same fast-path used by the sidebar slide animation) instead of forcing a `MoveWindow(repaint=True)` + `WM_SIZE` per `<Configure>` event. Mouse-up triggers one final repainted sync so the final frame is sharp at the new size.
- Release workflow YAML no longer fails to parse. The previous fix added a comment that contained the literal `${{ }}` token sequence, which GitHub Actions evaluates as an empty templating expression and refuses to schedule. Comment rephrased to describe the same behavior without that token.
- Release workflow no longer crashes when the CHANGELOG section for the tag contains backticks. The notes are now written to `release-notes.md` and passed via `--notes-file` instead of being interpolated into a bash string (which caused tokens like `\`PrintScreen\`` to be evaluated by the shell).

## [0.7.0] — 2026-05-03

### Added
- `PrintScreen` keyboard shortcut: triggers a screenshot when the CCV window is focused (no-op when preview is not running). Tooltip on the 📷 button mentions the shortcut.
- New **Output folders** sidebar panel (`sec.folders`) — single, dedicated place to set the destination directories for screenshots and recordings.
- GitHub Actions workflow ([`.github/workflows/release.yml`](.github/workflows/release.yml)): builds `ccv.exe` on `windows-latest` and publishes a GitHub Release with the `.exe` attached on every `v*` tag push (also runs manually via workflow_dispatch). Manual hand-built releases are no longer the supported path.
- [DEVELOPMENT.md](DEVELOPMENT.md) — architecture, stack, dev setup, build process, code conventions, troubleshooting. CLAUDE.md is trimmed to agent-specific rules and points at DEVELOPMENT.md for context.
- README rewritten as a user-facing pitch: "play and record your console inside Windows" framing, comparison vs OBS / vendor apps, FAQ section, sponsor CTA. Repo About description updated to match.
- CLAUDE.md rule: commit messages must explain the *why*, not just the what.

### Changed
- Path inputs for `screenshot_dir` and `video_dir` moved out of the **Captura** / **Grabación** panels into the new **Carpetas de salida** panel — one place to manage output locations, no duplicated UI.

## [0.6.0] — 2026-05-03

### Added
- App icon (`assets/icon.ico`, multi-resolution 16/32/48/64/256) generated from `assets/icon.png` and embedded into `ccv.exe` by PyInstaller.
- README: keyboard / mouse shortcuts reference (F11, F12, Esc, video gestures, Ctrl+click button shortcuts).
- `.github/FUNDING.yml` pointing to GitHub Sponsors (`manucruzleiva`); repo's Sponsor button is enabled.
- Project renamed: `Switch Capture` → **CCV (Capture Card Viewer)**.
- Window/taskbar icon support via `assets/icon.ico` + `assets/icon.png`. Sets `AppUserModelID` so Windows groups the app under its own taskbar icon instead of inheriting Python's.
- Persistent layout: panel order, collapsed/expanded states, window geometry survive across sessions.
- Help text (`?` buttons) is now an i18n hover tooltip instead of a popup. Spanish + English variants ship.
- `--onedir` build mode for instant startup (vs. default `--onefile` which extracts to `%TEMP%`).
- Bundled `ffmpeg.exe`/`ffplay.exe` from `bin/` are baked into the .exe via `--add-binary`, plus `assets/` via `--add-data`.
- Auto-migration: `~/.switch_capture.json` → `~/.ccv.json` on first launch.

### Changed
- `?` help button replaced with hover tooltip (no more popup interruption).
- `_StreamTee.remove_recorder` now closes recorder stdin directly (EOF immediate) instead of waiting for the queue to drain — stop-record latency drops from up to 15s to <3s.
- Recorder tags output as `bt709` TV-range to match preview color reproduction.
- Stop-record button gives immediate visual feedback (disabled state) so the user doesn't double-click.
- Sidebar slide animation rewritten with Win32 `SWP_NOREDRAW` fast-path: ffplay's HWND glides without per-frame repaint.
- Top-bar buttons unified under one style/dimension; window controls and quick toggles grouped.
- `?` help tooltip + window/section text is fully translatable; format-matrix strings re-render on language switch.
- Light theme panel headers no longer default to the dark navy "card top" look.

### Removed
- Sidebar show/hide button. Use focus mode (double-click on video, `Esc`, or ⤢) to toggle the layout.
- In-app changelog popup. The version label in the System panel now opens this file on GitHub.
- README: `pip install` / `python ccv.py` / build instructions. README now assumes the user runs the bundled `ccv.exe`.

### Fixed
- Native window chrome no longer flashes on startup (window is `withdraw`'d during build, revealed once ready).
- DirectShow device enumeration runs in a background thread → first-paint of the GUI is instant.
- Panel headers re-color reliably on theme toggle (`apply_palette` reads from `P[...]` directly).
- Sidebar position toggle (`⇆`) now actually swaps left/right (previous bug: `_target` was being reassigned during build).

## [0.5.0] — 2026-05-03

### Added
- Mute toggle: middle-click on the video, or 🔊/🔇 button in the top bar.
- Volume control via mouse wheel over the video, with floating overlay.
- Custom title-bar window controls (close / maximize / fullscreen / minimize).
- Primary actions (Preview, Screenshot, Record) moved to the top bar.
- Keyboard shortcuts: `F11` fullscreen, `F12` minimize, `Esc` exit fullscreen.

### Changed
- Low-latency tuning: `-fflags nobuffer`, `-flags low_delay`, `-flush_packets`.
- Diagnostics, config save, and embed resize all debounced for fluid UI.

### Fixed
- Window no longer drifts when collapsing/expanding panels after maximizing.
- Click on panel headers no longer kicks off an accidental drag (`return "break"`).
- Drag has a 5px threshold to avoid jitter.

## [0.4.0] — 2026-05-03

### Added
- Live dark/light theme toggle (no window restart).
- Native OS chrome removed; custom controls + drag from anywhere in the window.
- Ctrl+Click on Capture/Record opens the corresponding folder in Explorer.
- Hover tooltips on all buttons.
- Tooltip on combos shows the underlying cfg variable name.
- Live status and Diagnostics panel merged into the System section.

### Fixed
- App icon now visible in the taskbar (`WS_EX_APPWINDOW` style bit).

## [0.3.0] — 2026-05-02

### Added
- Collapsible panels (▼/▶) and reorderable (↑/↓).
- Right-side sidebar collapsible (▶/◀).
- Embedded preview inside the main window (no more secondary window).
- Buttons with emoji + tooltips.
- Actionable fix buttons in the Diagnostics panel.

### Changed
- Embed sync follows window resize events.

## [0.2.0] — 2026-05-02

### Added
- Diagnostics panel with live warnings (unsupported resolution, no NVENC GPU, etc.).
- Interactive Resolution+FPS matrix (click a green cell to apply).
- GPU detection + codec advisor in the Recording panel.
- Screenshots taken from the preview buffer (no device touch, instant).
- Recording in parallel to the preview.

### Fixed
- Capture ffplay's `stderr` to surface real errors in a message box.
- Stream changed from NUT to Matroska + audio re-encoded to PCM (fixes 'Invalid argument' in the muxer).

## [0.1.0] — 2026-05-02

### Added
- Initial client with compact tkinter GUI.
- Preview with audio, PNG screenshots (clipboard + file), video+audio recording.
- ffmpeg auto-installer and Desktop shortcut.
- CLI subcommands: `preview`, `screenshot`, `record`, `install`, `build`, `devices`.

[1.0.0]: https://github.com/manucruzleiva/ccv/releases/tag/v1.0.0
[0.8.0]: https://github.com/manucruzleiva/ccv/releases/tag/v0.8.0
[0.7.1]: https://github.com/manucruzleiva/ccv/releases/tag/v0.7.1
[0.7.0]: https://github.com/manucruzleiva/ccv/releases/tag/v0.7.0
[0.6.0]: https://github.com/manucruzleiva/ccv/releases/tag/v0.6.0
[0.5.0]: https://github.com/manucruzleiva/ccv/releases/tag/v0.5.0
[0.4.0]: https://github.com/manucruzleiva/ccv/releases/tag/v0.4.0
[0.3.0]: https://github.com/manucruzleiva/ccv/releases/tag/v0.3.0
[0.2.0]: https://github.com/manucruzleiva/ccv/releases/tag/v0.2.0
[0.1.0]: https://github.com/manucruzleiva/ccv/releases/tag/v0.1.0
