# LATCH

A lightweight, keyboard-first Windows command palette built in Rust.

**Application version:** 0.0.0.5

## 0.0.0.5 — Native Win32/GDI rewrite

- Removed eframe, egui, Glow, and the GPU rendering context.
- Replaced the UI with a custom opaque Win32/GDI surface and a borderless edit field.
- Compact search-first layout with up to six short results.
- Native Segoe UI text, restrained row selection, and no large banners, cards, or path labels.
- Keeps the normal taskbar entry and minimizes when another application takes focus.
- Can be restored from the taskbar or the registered global hotkey.
- Escape minimizes; the in-palette close affordance, Ctrl+Q, and Alt+F4 exit.
- Keeps Wintheon Start Menu, Desktop, and Windows Apps discovery.
- Filters documents and archives; retains launchable shortcuts, executables and app aliases.
- Extracts real shell icons only for visible results on a worker thread.
- Uses a bounded icon cache that is cleared when the search changes.

## Keyboard

- Global shortcut: registered combination indicated in the UI.
- Up / Down: navigate.
- Enter: launch.
- Escape: minimize.
- Ctrl+Q / Alt+F4 / close affordance: exit.

## Build

GitHub Actions builds the x64 Windows executable with the MSVC target. No local MSVC, Visual Studio, or Windows SDK installation is required.

Artifacts are named `latch-windows-x64` and retained for three days.
