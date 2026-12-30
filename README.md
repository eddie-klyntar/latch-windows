# LATCH

A lightweight Windows command palette built in Rust.

**Application version:** 0.0.0.11

## 0.0.0.11 — Window-edge and idle-loop refinement

- Narrows the launcher to 680 logical pixels, closer to compact Windows command palettes.
- Reduces search-field and result-row spacing.
- Displays five results at a time; Up/Down moves the visible result window through every match.
- Removes the unnecessary visible scrollbar while keeping keyboard navigation through the full result set.
- Requests 48×48 Windows shell icons and displays them at 26×26 logical pixels with scale-down filtering.
- Removes the rounded mask from the outer root background so the opaque surface fills the full client area; only the top-level Windows window edge determines the final corner shape.
- Keeps the inset search surface rounded independently, avoiding the double-rounded grey wedges seen around the window corners.
- Reduces the background message poll from 100ms to 160ms to lower idle wakeups while retaining responsive UI events.
- Keeps the TinySkia software renderer; WGPU remains disabled.
- Makes the search bar draggable: grab its icon area or unused surface space; text input and clear-button clicks keep working normally.
- Uses the native Iced window-drag operation rather than a custom pointer-tracking loop.
- Moves the default launch position to 25% of the monitor height, horizontally centred.
- Saves the last stable window position to `%APPDATA%\\LATCH\\window-position.txt` after dragging settles; the setting is a few bytes and is only written after movement stops.
- Restores the saved position on the next launch, clamping it to the current monitor so the launcher remains reachable.
- Keeps the existing global hotkey, application discovery, search ranking and ShellExecute launching.

## Disk activity and storage

LATCH 0.0.0.11 does not create a persistent application index, icon cache, log, or configuration file. Its current discovery worker reads Desktop, Start Menu and Windows application-alias entries; icon extraction reads the shell's icon resources for visible results. The Task Manager process **Disk** column reports current I/O throughput in MB/s, not bytes of permanent storage consumed. A brief spike while discovery runs is expected; it should fall after indexing and visible icon extraction finish.

The application catalogue is held in memory only for the lifetime of the process. No recursive scan of arbitrary user folders or entire drives is performed.

File search is not yet implemented. It will be designed as a separate source using Windows Search/indexed locations rather than an unrestricted whole-drive crawl.

## Renderer

Iced 0.14 uses the TinySkia software renderer and the `crisp` feature. WGPU is explicitly disabled. No GPU backend is compiled.

## Build

GitHub Actions builds the x64 Windows executable with the MSVC target. No local MSVC or Windows SDK installation is required. Artifacts are uploaded as `latch-windows-x64` and retained for three days.
