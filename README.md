# QuickCap

[![Platform: Windows 10/11](https://img.shields.io/badge/platform-Windows%2010%2F11%20(x64)-0078D4?logo=windows)](https://github.com)
[![Built with Rust](https://img.shields.io/badge/language-Rust%202021-orange?logo=rust)](https://www.rust-lang.org/)
[![License: MIT](https://img.shields.io/badge/license-MIT-10B981.svg)](LICENSE)
[![CI](https://github.com/umairji/quickcap/actions/workflows/release.yml/badge.svg)](https://github.com/umairji/quickcap/actions/workflows/release.yml)

**QuickCap** is a lightweight, native, keyboard-first Windows screenshot, annotation, native OCR, and hardware-accelerated video recording utility written in Rust.

Designed for developers, power users, and gamers who want instant capture workflows without background bloat or heavyweight suites.

---

## Features

### Screenshot Capture
- **Fullscreen Capture** — Captures the active monitor containing the cursor (with multi-monitor virtual desktop stitching).
- **Custom Region (Frozen-Screen Overlay)** — Freezes the display immediately on hotkey press so moving videos, tooltips, hover states, and games can be framed with pixel accuracy.
- **Active Window Capture** — Uses `DwmGetWindowAttribute` (`DWMWA_EXTENDED_FRAME_BOUNDS`) to strip invisible Windows 10/11 drop-shadow margins.
- **Delayed Capture** — Configurable countdown timer (default `3s`) before freezing the screen for capturing dropdowns and right-click menus.
- **Per-Monitor V2 DPI Awareness** — Exact physical pixel alignment across mixed 100% / 125% / 150% / 200% Windows scaling setups.

### Precision Overlay & Built-in Annotations
- **8× Pixel Magnifier Loupe** — Nearest-neighbor zoomed `15×15` pixel patch following the cursor with center crosshair, `(x, y)` coordinates, and live `#RRGGBB` hex readout. Press `C` to copy the hex color straight to the clipboard.
- **Adjustable Selection Box** — Drag in any direction, resize with 8 corner/edge handles, nudge by `1px` with Arrow keys (`Shift + Arrow` for `10px`), confirm with `Enter` or double-click, cancel with `Esc`.
- **Annotation Toolbar** — Arrow, Rectangle, Ellipse, Freehand Pen, Translucent Highlighter, Auto-Incrementing Step Counter (`1`, `2`, `3`…), and true block-averaging **Blur / Pixelate** redaction brush.
- **Undo / Redo** — Full `Ctrl+Z` / `Ctrl+Y` stack baked onto the cropped screenshot at native physical resolution.

### Power-User Post-Capture Utilities
- **Pin to Screen (`P`)** — Float captures as always-on-top, borderless, draggable windows. Scroll wheel zooms (`25%–300%`), `Ctrl + Scroll` adjusts opacity (`30%–100%`), right-click to Copy, Save As, Reset Zoom, or Close (`Esc`).
- **Instant Native OCR (`T` or `Ctrl+Shift+5`)** — Extracts text directly to the clipboard via Windows' built-in `Windows.Media.Ocr` API (zero Tesseract installation required).
- **Floating Toast Notifications** — Non-focus-stealing bottom-right popup (protected with `WDA_EXCLUDEFROMCAPTURE`) featuring a thumbnail preview and one-click **Copy**, **Pin**, **Open**, and **Delete** buttons. Pauses countdown while hovered.

### Hardware-Accelerated Video Recording, GIF & Instant Replay
- **Fullscreen & Region-Locked Recording** — Even-dimension clamped `gdigrab` capture producing `yuv420p` H.264 `.mp4` with `+faststart`.
- **Auto-Probed GPU Encoding** — Automatically tests and prioritizes `h264_nvenc` (NVIDIA) → `h264_amf` (AMD) → `h264_qsv` (Intel), gracefully falling back to `libx264` (`ultrafast`).
- **Audio Capture** — Independent toggles for System Audio loopback and Microphone via FFmpeg DirectShow (`dshow`) device enumeration.
- **Invisible Recording HUD** — Top-center floating pill (Timer, Pause/Resume via lossless `.ts` segments, Mute, Stop, Cancel) plus a click-through 2px border frame around custom regions, both hidden from the output video via `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)`.
- **GIF / WebP Export** — High-quality two-pass `palettegen` conversion to `.gif` and animated `.webp`.
- **Instant Replay (Rolling Buffer)** — Optional rolling 5-second MPEG-TS segment buffer that stitches the last 15–60 seconds into `.mp4` with zero re-encoding.

### System Integration
- **System Tray Resident** — Programmatically generated 32×32 tray icons reflecting live state (Idle Sky Blue / Recording Red / Replay Active Emerald) with a full context menu.
- **Capture History & Settings Window** — Tabbed dark-mode UI for the last 50 captures (with thumbnail grid, type filters, and one-click actions), interactive live hotkey rebinding, capture paths, FFmpeg status, audio devices, and **Start with Windows** registry toggle.
- **Single-Instance Guard** — Named Windows mutex prevents duplicate tray instances.

---

## Default Global Hotkeys

| Hotkey | Action |
| --- | --- |
| `Ctrl+Shift+1` | Capture Fullscreen (active monitor) |
| `Ctrl+Shift+2` | Capture Custom Region (frozen overlay + annotations) |
| `Ctrl+Shift+3` | Start / Stop Fullscreen Video Recording |
| `Ctrl+Shift+4` | Record Custom Region |
| `Ctrl+Shift+5` | Instant OCR Region (extract text to clipboard) |
| `Ctrl+Shift+6` | Capture Active Window (DWM bounds) |
| `Ctrl+Shift+7` | Delayed Region Capture (3s countdown) |
| `Ctrl+Shift+8` | Save Instant Replay (last 30–60s) |

All hotkeys can be rebound live in **Tray → Capture History & Settings → Hotkeys**.

---

## Prerequisites

- **OS:** Windows 10 (1903+) or Windows 11 (`x86_64`)
- **Rust Toolchain:** Stable Rust (Edition 2021) — [rustup.rs](https://rustup.rs/)
- **FFmpeg (optional, for Video / GIF / Replay):** Install FFmpeg and ensure `ffmpeg` is on your `PATH`, or configure a custom executable path in **Settings → Video & Audio**. Screenshot capture, annotations, pinning, and native OCR work without FFmpeg.
- **Windows OCR Language Pack:** Included by default for standard Windows display languages (Settings → Time & Language → Language & Region).

---

## Build & Run

```powershell
# Run in debug mode (shows tracing logs in console)
cargo run

# Run full unit test suite
cargo test --all-targets

# Build optimized standalone release binary (LTO + stripped, no console window)
cargo build --release
```

The standalone executable will be generated at:

```
target\release\quickcap.exe
```

---

## Configuration

QuickCap stores its portable configuration and history under `%APPDATA%\QuickCap\`:

- `config.toml` — Atomic TOML config for hotkeys, save paths, filename templates, image format, encoder preference, audio toggles, Instant Replay, and general options.
- `history.json` — Index of the last 50 captures (configurable up to 200).
- `quickcap.log` — Diagnostic tracing log.

### Filename Template Tokens
Default: `capture_{year}{month}{day}_{hour}{min}{sec}`

Supported tokens: `{year}`, `{month}`, `{day}`, `{hour}`, `{min}`, `{sec}`, `{mode}` (`full`, `region`, `window`, `video`, `replay`, `gif`). Illegal Windows filename characters are sanitized automatically.

---

## Architecture

```text
quickcap/
├── .github/workflows/release.yml   # Windows CI (fmt, clippy, test) & release artifacts
├── assets/icons/                   # App icons (Idle, Recording, Replay, .ico)
└── src/
    ├── main.rs                     # DPI awareness, single-instance mutex, tray bootstrap
    ├── app.rs                      # eframe coordinator, worker thread, event dispatch
    ├── events.rs                   # Typed AppEvent, WorkerCommand, ScreenRect enums
    ├── config.rs                   # AppConfig TOML persistence & filename templates
    ├── hotkeys.rs                  # GlobalHotKeyManager wrapper & key parser
    ├── tray.rs                     # In-memory 32×32 tray icons & muda menu
    ├── win32.rs                    # Safe Win32 wrappers (DPI, DWM, WDA, Registry, Dialogs)
    ├── history.rs                  # JSON history ledger with pruning
    ├── capture/                    # xcap capture, arboard clipboard, Windows.Media.Ocr
    ├── annotation/                 # Annotation primitives, UndoStack, native rasterizer
    ├── video/                      # FFmpeg probing, recorder, GIF/WebP, Instant Replay
    └── ui/                         # Dark theme, overlay, pin windows, toast, HUD, settings
```

---

## License

Licensed under the [MIT License](LICENSE).
