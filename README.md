# LATCH

A lightweight, keyboard-first Windows command palette built in Rust.

**Application version:** 0.0.0.6

## 0.0.0.6 — Search field and window behaviour correction

- Removed the native child EDIT control that could render as a white rectangle.
- The query, placeholder, and caret are now drawn directly with GDI.
- Keyboard input is handled by the palette window, with Backspace, Enter, Escape, Up/Down, and Ctrl+Q.
- Losing activation no longer minimizes or hides LATCH. Switching apps, taking screenshots, and opening Snipping Tool leave it open behind the foreground app.
- The taskbar button remains available. Restore from the taskbar or the global shortcut.
- Escape explicitly minimizes the palette; the global shortcut toggles it; launching a selected app minimizes it intentionally.
- Retains the low-memory Win32/GDI architecture with no egui, eframe, Glow, or GPU context.
- Retains background Start Menu/Desktop/Windows Apps indexing and on-demand shell icon extraction.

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
