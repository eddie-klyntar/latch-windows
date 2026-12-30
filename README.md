# LATCH

A compact, keyboard-first Windows command palette built in Rust.

**Application version:** 0.0.0.3

## 0.0.0.3 — Command palette redesign

- Replaced the oversized application catalogue with a compact, floating command palette.
- Frameless, always-on-top window positioned near the top-centre of the primary display.
- Idle mode contains only the search field.
- The palette expands only after the user starts typing.
- Results use actual Windows shell application icons; no generated initials or placeholder letters.
- Short, ranked result rows with no noisy full filesystem paths, large section headers, or action-button toolbar.
- Keyboard-first navigation: Up/Down, Enter to launch, Escape to close.
- Global hotkey tries Ctrl+Alt+Space, Ctrl+Shift+Space, then Alt+Shift+Space.
- Application discovery, shortcut resolution, Windows Apps discovery, and icon extraction use the Wintheon Windows discovery library.
- Discovery and icon extraction run on a background thread so the search UI remains responsive.

## Keyboard controls

- Global shortcut: the registered key combination displayed in the search field.
- Up / Down: navigate results.
- Enter: launch selected application.
- Escape: hide the palette.
- Ctrl+Q: quit.

## Build

The project is built on GitHub Actions with the x64 Windows MSVC target. A local MSVC installation or Windows SDK is not required.

Pushes to main and manual workflow dispatches create the Windows executable artifact named latch-windows-x64. Artifacts are retained for three days.

## Versioning

Cargo package versions use three-component Semantic Versioning, so Cargo.toml uses 0.0.3 while the user-facing application version is 0.0.0.3.
