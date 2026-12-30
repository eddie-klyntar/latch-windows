# LATCH

A compact, keyboard-first Windows command palette built in Rust.

Application version: 0.0.0.4

## 0.0.0.4 — Focus, taskbar and memory refinement

- Shows only a compact search field while idle; result rows appear only after typing.
- Window height adapts to the number of matching results instead of reserving a large empty panel.
- Removes the permanent always-on-top behaviour. The palette is foregrounded when summoned and minimizes when it loses focus.
- Adds a taskbar entry. Clicking it restores the palette; use the taskbar menu to close it.
- Escape minimizes the palette. Ctrl+Q or the close control exits LATCH. Alt+F4 is also supported.
- Filters Desktop scan results to launchable shortcuts, executable files and Windows app aliases; documents and archives are excluded.
- Extracts actual Windows shell icons asynchronously and only for visible search results.
- Drops CPU-side icon bitmaps after uploading each visible result's texture.
- Uses smaller 32×32 icon images and a shorter, cleaner results list.
- Keeps global shortcut fallbacks: Ctrl+Alt+Space, Ctrl+Shift+Space, then Alt+Shift+Space.

## Keyboard controls

- Global shortcut: the registered combination shown in the result footer.
- Up / Down: navigate.
- Enter: launch selected app.
- Escape: minimize LATCH.
- Ctrl+Q: exit LATCH.
- Alt+F4: exit LATCH.

## Discovery

LATCH uses Wintheon to enumerate the current user's Desktop, Start Menu and Windows App execution aliases. Only valid LNK shortcuts, executable files and resolved app aliases are retained. The actual icon is extracted only when a matching result becomes visible.

## Build

GitHub Actions builds the x64 Windows executable using the Windows MSVC runner. No local MSVC installation or Windows SDK is required.

Every push to main and manual workflow dispatch creates an artifact named latch-windows-x64, retained for three days.
