# LATCH

A keyboard-first Windows command launcher built in Rust with a custom egui interface and native Windows integration.

**Application version:** 0.0.0.2

## 0.0.0.2 — Interface redesign

- Replaced stock Win32 EDIT, LISTBOX, BUTTON, and STATIC controls with a custom-drawn egui interface.
- Added a compact dark interface with custom spacing, hierarchy, selected-result treatment, and keyboard hints.
- Added application glyph tiles and secondary path labels.
- Added live multi-term search with prefix and substring ranking.
- Deduplicated the application catalogue by normalized display name.
- Added a dedicated global-hotkey message thread.
- Tries Ctrl+Alt+Space, Ctrl+Shift+Space, then Alt+Shift+Space and reports the registered shortcut or Windows error.
- Retained Start Menu/Desktop discovery, Windows Shell launching, refresh, and keyboard navigation.

## Keyboard controls

- Global shortcut: the first available registered shortcut shown in the footer.
- Up / Down: navigate results.
- Enter: launch selected application.
- Escape: clear the current query; Escape again hides the launcher.
- Ctrl+Q: quit.

## Application discovery scope

LATCH scans the following folders recursively:

- %APPDATA%\Microsoft\Windows\Start Menu\Programs
- %PROGRAMDATA%\Microsoft\Windows\Start Menu\Programs
- %USERPROFILE%\Desktop
- %PUBLIC%\Desktop

It indexes .lnk, .exe, and .url entries. Duplicate display names are collapsed, preferring the current user's Start Menu entry. This release does not yet enumerate the complete MSIX/UWP package inventory.

## Build

The project is built on GitHub Actions using the x64 Windows MSVC target. A local MSVC installation or Windows SDK is not required on the development laptop.

Pushes to main and manual workflow dispatches create a Windows executable artifact named latch-windows-x64. Artifacts are retained for three days.

## Versioning

Cargo package versions use Semantic Versioning's three-component format, so Cargo.toml uses 0.0.2 while the user-facing application version is 0.0.0.2.
