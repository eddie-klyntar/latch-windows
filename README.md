# LATCH

A lightweight Windows command palette built in Rust.

**Application version:** 0.0.0.8

## 0.0.0.8 — Iced / TinySkia interface

- Replaced hand-painted GDI typography and custom hit-testing with an actual widget/layout system.
- Uses Iced 0.14 with the TinySkia software renderer and the crisp text feature.
- WGPU is explicitly disabled; no GPU rendering backend is compiled.
- Uses Segoe UI, balanced spacing, a single search surface, compact result rows and native shell icons.
- Removed the oversized footer, app-count label, status banner and decorative UI.
- Retains background Start Menu/Desktop/Windows Apps discovery, ranked multi-term search, icon extraction on demand and ShellExecute launching.
- Retains the global hotkey fallback sequence: Ctrl+Alt+Space, Ctrl+Shift+Space, Alt+Shift+Space.
- Uses a normal-level taskbar window; switching applications does not automatically minimize it.
- Escape or the global shortcut minimizes/restores the palette. Enter launches the selected result. Ctrl+Q and Alt+F4 close the app.

## Renderer

Iced is configured with `default-features = false` and explicitly enables `tiny-skia`, `crisp`, `smol`, `image-without-codecs`, and `advanced`. The `wgpu` feature is not enabled.

This is a software-rendered UI. It should provide better text and widget quality than the hand-drawn GDI prototype, but its real working-set size must be measured on Windows.

## Build

GitHub Actions builds the x64 Windows executable with the MSVC target. No local MSVC or Windows SDK installation is required.

Artifacts are uploaded as `latch-windows-x64` and retained for three days.
