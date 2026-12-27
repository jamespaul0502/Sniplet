<div align="center">
  <img src="src-tauri/icons/icon.png" alt="Sniplet Logo" width="88" height="88" />
  <h1>Sniplet</h1>
  <p>
    <strong>A lightweight, native-feeling desktop screenshot utility for Windows</strong><br />
    Built with Tauri v2 · Rust · Vue 3 · TypeScript — combining fast capture, interactive annotation, scrolling screenshots, always-on-top pinning, and history management
  </p>

  <p>
    <a href="./README.md">简体中文</a> · <strong>English</strong>
  </p>

  <p>
    <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11%20(x64)-0078D6?style=flat-square&logo=windows&logoColor=white" alt="Windows 10/11" />
    <img src="https://img.shields.io/badge/Tauri-v2-24C8DB?style=flat-square&logo=tauri&logoColor=white" alt="Tauri v2" />
    <img src="https://img.shields.io/badge/Rust-2021-DEA584?style=flat-square&logo=rust&logoColor=black" alt="Rust" />
    <img src="https://img.shields.io/badge/Vue-3.5-4FC08D?style=flat-square&logo=vuedotjs&logoColor=white" alt="Vue 3" />
    <img src="https://img.shields.io/badge/TypeScript-5.7-3178C6?style=flat-square&logo=typescript&logoColor=white" alt="TypeScript" />
    <a href="./LICENSE"><img src="https://img.shields.io/badge/License-MIT-green?style=flat-square" alt="MIT License" /></a>
  </p>
</div>

---

## Overview

**Sniplet** is a modern Windows 10/11 desktop screenshot and annotation app inspired by Snipaste and WeChat Screenshot. Powered by **Rust and native Win32 APIs** for low memory overhead and instant startup, its five-window interface is crafted in an **Apple Liquid Glass** visual style with seamless Light, Dark, and System theme support.

Whether you need quick region captures and annotations, floating always-on-top pins, automatic scrolling screenshots, or batch history management and re-editing, Sniplet keeps the workflow clean and effortless.

---

## UI Preview

### Capture Overlay & Dual-Layer Annotation Toolbar

Free-form region selection, instant window snapping, and 8-handle fine-tuning — paired with 6 interactive tools (Rectangle, Arrow, Brush, Text, Mosaic, Blur) inside an Apple Liquid Glass floating toolbar.

<p align="center">
  <img src="docs/screenshots/overlay-annotate.png" alt="Capture Overlay and Annotation Toolbar" width="100%" />
</p>

### History Board (Light & Dark Themes)

Single-row frosted glass top bar with source filtering, in-place batch copy/delete, and real-time System / Light / Dark theme synchronization across all windows.

| Light Mode | Dark Mode |
| :---: | :---: |
| ![History Board Light Mode](docs/screenshots/history-light.png) | ![History Board Dark Mode](docs/screenshots/history-dark.png) |

### Standalone Preview/Editor & Preferences Center

| Unified Preview & Annotate Window (Zoom & Hand-Pan) | Preferences Center (Hotkeys, Paths & Appearance) |
| :---: | :---: |
| ![Preview and Annotate Window](docs/screenshots/preview-annotate.png) | ![Preferences Center](docs/screenshots/settings.png) |

---

## Key Features

### 1. Fast Capture & Multi-Monitor High-DPI Support
- **Versatile Capture Modes**: Free-form region selection, smart window snapping (`EnumWindows` + `DWMWA_EXTENDED_FRAME_BOUNDS` with instant highlight under the cursor on the very first frame), and full-screen capture.
- **Zero-Flicker Launch**: The overlay stays hidden until canvas rendering completes, avoiding black flashes and DWM fade-out artifacts when hiding the main window.
- **Multi-Monitor & Mixed-DPI Ready**: Native `PerMonitorV2` DPI awareness; every capture mode automatically locks onto the monitor under the cursor, and toolbars/HUDs stay strictly inside the target monitor's visible `work_area`.
- **Precision Adjustment**: Fine-tune any selection with 8 resize handles or drag to reposition the entire region.

### 2. Interactive Annotation Suite
- **6 Essential Tools**: Rectangle, Arrow, Brush, Text, Mosaic, and Blur — each with independent persisted settings.
- **Icon-First Dual-Layer Toolbar**: Opens with a `2px` hollow red rectangle selected by default, automatically flips upward near the bottom screen edge, and provides an 8-color palette plus 3 stroke/brush sizes.
- **3 Brush Tip Shapes for Mosaic & Blur**: Freehand Square, Circle, and Ellipse brush tips with adjustable block size / blur radius; Canvas 2D preview matches Rust backend rasterization pixel-for-pixel.
- **Post-Draw Editing**: Click any existing rectangle, arrow, brush stroke, or text to move, 8-way resize, rotate, or drag endpoints; double-click text to edit in place; full Undo/Redo (`Ctrl+Z` / `Ctrl+Y`).
- **Flexible Export**: Copy straight to the Windows clipboard or save as `PNG`, `JPEG` (configurable quality), or `BMP`.

### 3. Automatic Scrolling Screenshots
- Click **Scroll Capture** directly from the selection toolbar to start background scrolling capture and stitching with zero intrusive popups.
- Automatically activates the target window under the cursor, adapts scroll steps to the selection height, and filters out static sidebars and blinking cursor noise.
- Stops automatically at the bottom of the page — or press `Esc` at any time to stop early and keep everything captured so far. The stitched image is saved to history and opens immediately in the standalone preview & annotation window.

### 4. Frameless Always-on-Top Pins
- Turn any capture or history entry into an independent frameless floating window (`WS_EX_TOPMOST`).
- Drag to move, resize via mouse wheel or corners, adjust opacity, copy/save directly, and close independently without affecting the tray process.

### 5. History Board & Unified Preview/Editor Window
- **Frameless Main Window**: Single-row sticky frosted glass top bar with source filters (Region / Window / Fullscreen / Scroll), graceful narrow-window collapsing, and a quick toggle to auto-hide the main window during capture.
- **Batch Actions & FIFO Retention**: Switch into in-place multi-select mode to batch copy or batch delete captures; oldest entries and files are pruned automatically once the configured limit is reached.
- **Standalone Resizable Preview & Editor**: Clicking any history thumbnail opens a resizable window with a top `Preview | Annotate` segmented control — featuring canvas zoom, hand-pan dragging, `1:1` / Fit-to-Window view, and `←` / `→` navigation.

### 6. Liquid Glass Design & Preferences Center
- **Cohesive 5-Window Design**: History Board, Capture Overlay, Pin Window, Preview/Editor Window, and Custom System Tray Menu all share the Apple Liquid Glass aesthetic with native Windows 11 DWM rounded corners and shadows.
- **Real-Time Theme Sync**: Switch between **System / Light / Dark** modes with instant multi-window synchronization and built-in accessibility fallbacks (`prefers-reduced-motion`, `prefers-reduced-transparency`, `prefers-contrast`).
- **Comprehensive Preferences**:
  - Interactive global hotkey recorder with conflict detection and instant hot-reload (no restart needed);
  - Custom default save directory and history storage directory (with automatic data migration);
  - Launch at Windows startup via `HKCU` registry (no administrator privileges required);
  - Configurable default export format, JPEG quality, quick save without dialog, history retention limit, default pin opacity, and scroll capture timing/frame limits.

---

## Default Shortcuts

> Global hotkeys can be customized or unbound at any time in **Settings → Shortcuts** and take effect immediately.

| Shortcut | Scope | Action |
| :--- | :--- | :--- |
| `F1` | Global | Start capture (Region / Window Snap / Fullscreen / Scrolling) |
| `F2` | Global | Open or focus the History Board main window |
| `Ctrl + Z` / `Ctrl + Y` | Annotation | Undo / Redo annotation changes |
| `Delete` | Annotation | Delete the currently selected annotation |
| `←` / `→` | Preview Window | Navigate to previous / next history item |
| `Esc` | Capture / Scroll / Preview | Cancel selection, finish scrolling capture early, or close window |

---

## Development & Build

### Prerequisites

- **OS**: Windows 10 / 11 (x64)
- **Rust Toolchain**: Rust (Edition 2021) + Visual Studio Build Tools (MSVC x64)
- **Node.js**: Node.js 20+ and `pnpm`

### 1. Frontend Development, Checks & Build

```powershell
# Install frontend dependencies
pnpm --dir frontend install

# Run TypeScript type checking
pnpm --dir frontend typecheck

# Run frontend unit tests (Vitest)
pnpm --dir frontend test

# Build frontend assets (outputs to frontend/dist)
pnpm --dir frontend build
```

### 2. Rust Backend Tests & Release Build

> Make sure `pnpm --dir frontend build` has been run to generate `frontend/dist` before building the Tauri binary.

```powershell
# Run all Rust unit and integration tests
powershell -ExecutionPolicy Bypass -File scripts/cargo-env.ps1 test

# Build Windows Release executable
powershell -ExecutionPolicy Bypass -File scripts/cargo-env.ps1 build --release
```

> Append `--offline` to the Cargo commands above if your local Cargo cache already contains all dependencies.

Run the built executable directly:

```powershell
.\src-tauri\target\release\sniplet.exe
```

### 3. One-Click Windows Installer (NSIS `.exe`)

Use [package.bat](./package.bat) or [scripts/package.ps1](./scripts/package.ps1) to build the frontend, package the Tauri v2 NSIS installer, verify the embedded icon, run smoke checks, and output the installer (`Sniplet_<version>_x64-setup.exe`) to `release/`:

```powershell
# Option 1: Run the root batch script
.\package.bat

# Option 2: Run the PowerShell packaging script (-RunTests runs full test suites; -Online allows network Cargo builds)
powershell -ExecutionPolicy Bypass -File scripts/package.ps1 -RunTests -Online
```

### 4. Binary Smoke Checks

```powershell
# Verify tray creation, global hotkey initialization, and clean shutdown
.\src-tauri\target\release\sniplet.exe --smoke-test-exit --report-file smoke-exit.json

# Verify frameless always-on-top pin window (topmost, move, resize, independent close)
.\src-tauri\target\release\sniplet.exe --smoke-pin-test --report-file smoke-pin.json
```

---

## Tech Stack & Project Structure

- **Backend & Native Shell**: Tauri v2, Rust, Windows Win32 APIs (GDI / DWM / WIC / Clipboard / HotKey / Registry)
- **Frontend & Testing**: Vue 3 (`<script setup lang="ts">`), TypeScript, Vite 6 (5-window multi-page build), Vitest

<details>
<summary>View project directory structure</summary>

```text
Sniplet/
├── frontend/                  # Vue 3 + TypeScript frontend
│   ├── index.html             # Main window: History Board & Settings
│   ├── overlay.html           # Capture selection & annotation overlay
│   ├── pin.html               # Frameless always-on-top pin window
│   ├── preview.html           # Standalone resizable preview & editor window
│   ├── tray-menu.html         # Custom Apple Liquid Glass tray menu window
│   ├── src/
│   │   ├── assets/            # App icon & static assets
│   │   ├── components/        # Core UI (AnnotationCanvas / AnnotationToolbars / SettingsPanel / AppleIcon)
│   │   ├── entries/           # 5-window entrypoints (theme sync & tokens)
│   │   ├── views/             # Views (HistoryView / OverlayView / PinView / PreviewView / TrayMenuView)
│   │   ├── lib/               # Tauri IPC bridge, theme sync, annotation state machine, models
│   │   └── types/             # Shared TypeScript interfaces
│   ├── styles/                # Dual-theme design tokens (apple-tokens.css) & global styles (app.css)
│   └── tests/                 # Vitest frontend unit tests
├── src-tauri/                 # Tauri v2 + Rust backend
│   ├── src/
│   │   ├── lifecycle.rs       # Single-instance guard, system tray & hotkey hot-reload
│   │   ├── settings.rs        # Preferences persistence, shortcut validation & startup registry
│   │   ├── capture.rs         # Screen/window/region capture, WIC encoding, downsampling & clipboard
│   │   ├── annotate.rs        # Rasterization engine (O(1) sliding-window blur) & undo/redo stack
│   │   ├── pin.rs             # Always-on-top pin window lifecycle & opacity
│   │   ├── scroll.rs          # Background scrolling capture & stitching engine
│   │   ├── history.rs         # History storage, directory migration, batch actions & FIFO pruning
│   │   ├── commands.rs        # Async Tauri IPC command handlers
│   │   └── types.rs           # Shared data structures & error types
│   ├── nsis/                  # NSIS install/uninstall hooks & upgrade page customization
│   ├── icons/                 # Application icons
│   └── tests/                 # Rust integration & regression tests
├── scripts/
│   ├── cargo-env.ps1          # Auto-loads MSVC toolchain env and runs Cargo
│   └── package.ps1            # One-click Windows NSIS packaging & verification script
├── docs/
│   └── screenshots/           # README UI preview screenshots
├── package.bat                # Quick packaging wrapper
├── LICENSE                    # MIT License
├── README.md                  # Chinese documentation (default)
└── README.en.md               # English documentation
```

</details>

<details>
<summary>Performance & Engineering Highlights</summary>

- **Non-Blocking Async IPC**: Clipboard, history I/O, image encoding, and window operations are offloaded via `spawn_blocking` so the WebView2 UI thread stays responsive.
- **Smooth History Browsing**: PNG compression runs outside lock scopes, and history thumbnails use concurrency-limited queues with downsampled previews.
- **Fast Rasterization & Memory Hygiene**: Both frontend and backend blur use an `O(1)` sliding-window algorithm; the overlay uses `requestAnimationFrame` throttling, pointer recovery, and canvas cleanup on close.
- **Clean Lifecycle & Installer UX**: Background scroll-capture threads support `Esc` cancellation and reliable join on shutdown; the NSIS installer automatically closes running instances before upgrade, refreshes icon caches, and defaults to in-place upgrade.

</details>

---

## License

This project is open-sourced under the [MIT License](./LICENSE).
