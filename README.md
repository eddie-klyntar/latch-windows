# LATCH

A lightweight Windows command palette built in Rust.

**Application version:** 0.0.0.12

## 0.0.0.12 — Appearance, layout and motion refinement

### Themes
- Graphite, OLED, Nord, Dracula, Fluent Light, and Warm Slate.
- Palette changes use an eased colour transition.
- The selected theme is saved to `%APPDATA%\\LATCH\\preferences.txt`.

### Layout styles
- Compact: narrower window, four results, tighter rows.
- Standard: balanced default layout.
- Expanded: wider window, seven results and more breathing room.
- Spotlight: wide layout, larger icons and more prominent result rows.
- Layout controls width, height, visible result count, row density, icon size and typography.
- The selected layout is persisted with the theme.

### Motion and interaction
- Smooth eased movement of the selected result highlight as Up/Down is pressed.
- Short result reveal transition when a query first produces results.
- Settings-panel reveal/hide transition.
- Theme colour transition.
- A 60 FPS animation subscription runs only while an animation is active; the normal 160ms background poll remains unchanged.

### UI refinement
- A small appearance control in the search surface opens a compact settings panel.
- Theme and layout controls use small chips instead of a separate oversized settings window.
- Existing application discovery, shell icons, draggable position, global hotkey and TinySkia software renderer remain intact.

### Performance
- No new animation dependency and no GPU backend.
- Preferences are written only when the user changes theme or layout.
- Animation frame ticks stop when transitions finish.

## Build

GitHub Actions builds the x64 Windows executable using the MSVC target. No local MSVC or Windows SDK installation is required.
