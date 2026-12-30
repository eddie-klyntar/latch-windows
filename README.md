# LATCH

A lightweight, keyboard-first Windows command palette built in Rust.

**Application version:** 0.0.0.7

## 0.0.0.7 — Typography and visual polish

- Fixed GDI text painting: every text draw uses transparent background mode, eliminating the white rectangles behind the placeholder and close glyph.
- Uses Segoe UI Variable with ClearType font quality.
- Added a restrained opaque graphite palette, clearer text contrast, a quieter close affordance, and a focused/inactive search outline.
- Requests native Windows 11 rounded window corners through DWM; no blur, mica, acrylic, or translucent backdrop.
- Retains the low-memory Win32/GDI renderer with no egui, eframe, Glow, browser runtime, or GPU UI framework.
- Keeps the 3 MB-class native rendering architecture as the performance target; actual working set must be measured on the user's machine.
- Switching apps or taking screenshots does not minimize LATCH. Escape/global hotkey minimize it; launching an app minimizes intentionally.

## Design references

The interaction is intentionally closer to PowerToys Run and other compact launchers than to a full IDE. Zed (Rust/GPUI) and Lapce (Rust/Floem + wgpu) are visual references for restrained typography, spacing, icons, and selection states, not renderer dependencies.

## Keyboard

- Global shortcut: first available of Ctrl+Alt+Space, Ctrl+Shift+Space, Alt+Shift+Space.
- Type: search applications.
- Backspace: edit query.
- Up/Down: navigate.
- Enter: launch selected application.
- Escape: minimize LATCH.
- Ctrl+Q / close control / Alt+F4: exit.

## Build

GitHub Actions builds the x64 Windows executable using the Windows MSVC runner. A local MSVC installation or Windows SDK is not required.
Artifacts are named `latch-windows-x64` and retained for three days.
