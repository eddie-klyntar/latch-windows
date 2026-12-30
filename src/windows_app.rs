//! LATCH 0.0.0.7 — lightweight Win32/GDI command palette.
//!
//! The search field is drawn directly with GDI; there is no child EDIT
//! control, egui, eframe, Glow, or GPU rendering context. Losing activation
//! never hides the window: screenshots and app switching leave the palette
//! in place behind the foreground application. It can be hidden explicitly
//! with Escape or the global shortcut, and restored from the taskbar/hotkey.

use std::{
    collections::HashSet,
    ffi::c_void,
    path::PathBuf,
    ptr::{null, null_mut},
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use windows_sys::Win32::{
    Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::{
        Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE},
        Gdi::{
        BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, EndPaint,
        Ellipse, FillRect, GetTextExtentPoint32W, InvalidateRect, LineTo, MoveToEx,
        RoundRect, SelectObject, SetBkMode, SetTextColor, StretchDIBits, TextOutW,
        BITMAPINFO, BITMAPINFOHEADER, PAINTSTRUCT,
        },
    },
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Input::KeyboardAndMouse::{
            GetKeyState, RegisterHotKey, SetFocus, UnregisterHotKey,
        },
        WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
            GetClientRect, GetMessageW, GetSystemMetrics, LoadCursorW, PostQuitMessage,
            RegisterClassW, SetForegroundWindow, SetWindowPos, ShowWindow, TranslateMessage,
            CREATESTRUCTW, MSG, WNDCLASSW, CS_DBLCLKS, CS_DROPSHADOW, CS_HREDRAW,
            CS_VREDRAW, GWLP_USERDATA, SW_MINIMIZE, SW_RESTORE, SW_SHOW,
            SWP_NOZORDER, SWP_SHOWWINDOW, WA_INACTIVE, WM_ACTIVATE, WM_APP,
            WM_CHAR, WM_CLOSE, WM_CREATE, WM_DESTROY, WM_HOTKEY, WM_KEYDOWN,
            WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NCCREATE, WM_PAINT, WM_SIZE,
            WM_TIMER, SIZE_MINIMIZED, SIZE_RESTORED, WS_CLIPCHILDREN,
            WS_EX_APPWINDOW, WS_POPUP, WS_SYSMENU, SM_CXSCREEN, SM_CYSCREEN,
        },
    },
};
use wintheon::file::{FileEntry, FileIcon, IconSize, Priority};
use wintheon::gather::Gatherer;

const APP_VERSION: &str = "0.0.0.7";
const CLASS_NAME: &str = "LatchWin32Palette";
const WINDOW_WIDTH: i32 = 620;
const COMPACT_HEIGHT: i32 = 76;
const SEARCH_TOP: i32 = 10;
const SEARCH_HEIGHT: i32 = 56;
const RESULTS_TOP: i32 = 76;
const ROW_HEIGHT: i32 = 44;
const FOOTER_HEIGHT: i32 = 25;
const MAX_RESULTS: usize = 6;

const TIMER_ID: usize = 1;
const HOTKEY_ID: i32 = 0x4C41;
const WM_APP_REPAINT: u32 = WM_APP + 1;

const VK_SPACE: u32 = 0x20;
const VK_RETURN: usize = 0x0D;
const VK_ESCAPE: usize = 0x1B;
const VK_UP: usize = 0x26;
const VK_DOWN: usize = 0x28;
const VK_Q: usize = 0x51;
const VK_CONTROL: i32 = 0x11;

const MOD_ALT: u32 = 0x0001;
const MOD_CONTROL: u32 = 0x0002;
const MOD_SHIFT: u32 = 0x0004;
const MOD_NOREPEAT: u32 = 0x4000;

const ICON_SIZE: usize = 32;
const ICON_DRAW_SIZE: i32 = 30;
const ICON_BG_R: u8 = 37;
const ICON_BG_G: u8 = 40;
const ICON_BG_B: u8 = 46;

// LATCH's visual system: opaque graphite surfaces, restrained blue focus,
// neutral text, and spacing borrowed from polished developer tools.
const BG: COLORREF = rgb(15, 17, 21);
const SEARCH_BG: COLORREF = rgb(25, 28, 34);
const ROW_SELECTED: COLORREF = rgb(37, 44, 55);
const ROW_HOVER: COLORREF = rgb(28, 33, 40);
const BORDER: COLORREF = rgb(47, 53, 63);
const ACTIVE_BORDER: COLORREF = rgb(68, 91, 124);
const TEXT: COLORREF = rgb(235, 239, 245);
const MUTED: COLORREF = rgb(139, 149, 162);
const ACCENT: COLORREF = rgb(129, 176, 245);
const WHITE: COLORREF = rgb(247, 249, 252);

const PS_SOLID_VALUE: i32 = 0;
const PS_NULL_VALUE: i32 = 5;
const TRANSPARENT_BK: i32 = 1;
const DIB_RGB_COLORS_VALUE: u32 = 0;
const SRCCOPY_VALUE: u32 = 0x00CC0020;
const BI_RGB_VALUE: u32 = 0;
const SWP_SHOWWINDOW_VALUE: u32 = SWP_SHOWWINDOW;
const SWP_NOZORDER_VALUE: u32 = SWP_NOZORDER;
const ERASE_BACKGROUND_MSG: u32 = 0x0014;
const CLOSE_GLYPH_RIGHT: i32 = 36;

#[derive(Clone)]
struct DiscoveredApp {
    name: String,
    launch_path: PathBuf,
    icon: Option<FileIcon>,
}

struct AppEntry {
    name: String,
    launch_path: PathBuf,
    icon: Option<FileIcon>,
    icon_requested: bool,
    icon_bgra: Option<Vec<u8>>,
}

struct IconRequest {
    index: usize,
    generation: u64,
    icon: FileIcon,
}

struct IconResult {
    index: usize,
    generation: u64,
    pixels_rgba: Option<Vec<u8>>,
}

struct AppState {
    hwnd: HWND,
    instance: HINSTANCE,
    font: *mut c_void,

    apps: Vec<AppEntry>,
    filtered: Vec<usize>,
    selected: usize,
    query: String,
    pending_high_surrogate: Option<u16>,
    indexing: bool,

    discovery_rx: Receiver<Vec<DiscoveredApp>>,
    icon_request_tx: Sender<IconRequest>,
    icon_result_rx: Receiver<IconResult>,
    icon_generation: u64,

    visible: bool,
    active: bool,
    hotkey_registered: bool,
    hotkey_label: String,
}

unsafe impl Send for AppState {}

const fn rgb(red: u8, green: u8, blue: u8) -> COLORREF {
    (red as u32) | ((green as u32) << 8) | ((blue as u32) << 16)
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn create_discovery_worker() -> Receiver<Vec<DiscoveredApp>> {
    let (sender, receiver) = mpsc::channel();
    let _ = thread::Builder::new()
        .name("latch-app-index".to_owned())
        .spawn(move || {
            let _ = sender.send(discover_applications());
        });
    receiver
}

fn create_icon_worker() -> (Sender<IconRequest>, Receiver<IconResult>) {
    let (request_tx, request_rx) = mpsc::channel::<IconRequest>();
    let (result_tx, result_rx) = mpsc::channel::<IconResult>();

    let _ = thread::Builder::new()
        .name("latch-shell-icons".to_owned())
        .spawn(move || {
            while let Ok(request) = request_rx.recv() {
                let pixels_rgba = request.icon.extract_icon_at(IconSize::Large);
                let _ = result_tx.send(IconResult {
                    index: request.index,
                    generation: request.generation,
                    pixels_rgba,
                });
            }
        });

    (request_tx, result_rx)
}

fn discover_applications() -> Vec<DiscoveredApp> {
    let gatherer = Gatherer::new()
        .with_start_menu(Priority(1.5))
        .with_desktop(Priority(1.0))
        .with_windows_apps(Priority(2.0));

    let mut apps = Vec::new();
    let mut seen = HashSet::new();

    for result in gatherer.scan() {
        let Ok(weighted) = result else {
            continue;
        };

        let entry = &weighted.entry;
        if entry.link_path().is_none() && !entry.is_executable() {
            continue;
        }

        let name = entry.display_name().trim().to_owned();
        if name.is_empty() {
            continue;
        }

        if !seen.insert(name.to_lowercase()) {
            continue;
        }

        let launch_path = entry
            .link_path()
            .unwrap_or_else(|| entry.path())
            .to_path_buf();

        apps.push(DiscoveredApp {
            name,
            launch_path,
            icon: entry.icon().ok(),
        });
    }

    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

impl AppState {
    fn new(
        instance: HINSTANCE,
        discovery_rx: Receiver<Vec<DiscoveredApp>>,
        icon_request_tx: Sender<IconRequest>,
        icon_result_rx: Receiver<IconResult>,
    ) -> Self {
        Self {
            hwnd: null_mut(),
            instance,
            font: null_mut(),

            apps: Vec::new(),
            filtered: Vec::new(),
            selected: 0,
            query: String::new(),
            pending_high_surrogate: None,
            indexing: true,

            discovery_rx,
            icon_request_tx,
            icon_result_rx,
            icon_generation: 0,

            visible: true,
            active: true,
            hotkey_registered: false,
            hotkey_label: "Registering…".to_owned(),
        }
    }

    fn query_changed(&mut self) {
        self.icon_generation = self.icon_generation.wrapping_add(1);

        // Keep raster memory bounded to the current visible result set.
        for app in &mut self.apps {
            app.icon_requested = false;
            app.icon_bgra = None;
        }

        self.rebuild_filter();
    }

    fn append_text_unit(&mut self, unit: u16) {
        let previous = self.query.clone();
        match unit {
            0x0008 => {
                self.query.pop();
                self.pending_high_surrogate = None;
            }
            0x000D | 0x000A | 0x001B | 0x0009 => {}
            0xD800..=0xDBFF => {
                self.pending_high_surrogate = Some(unit);
            }
            0xDC00..=0xDFFF => {
                if let Some(high) = self.pending_high_surrogate.take() {
                    let scalar = 0x10000
                        + (((high as u32 - 0xD800) << 10)
                            | (unit as u32 - 0xDC00));
                    if let Some(ch) = char::from_u32(scalar) {
                        self.query.push(ch);
                    }
                }
            }
            value if value >= 0x20 => {
                self.pending_high_surrogate = None;
                if let Some(ch) = char::from_u32(value as u32) {
                    self.query.push(ch);
                }
            }
            _ => {}
        }

        if self.query.chars().count() > 255 {
            self.query = self.query.chars().take(255).collect();
        }

        if self.query != previous {
            self.query_changed();
        }
    }

    fn rebuild_filter(&mut self) {
        let query = self.query.trim().to_lowercase();
        self.filtered.clear();

        if query.is_empty() {
            self.selected = 0;
            return;
        }

        let terms: Vec<&str> = query.split_whitespace().collect();
        let mut matches: Vec<(u8, usize)> = self
            .apps
            .iter()
            .enumerate()
            .filter_map(|(index, app)| {
                let name = app.name.to_lowercase();
                let score = if name == query {
                    0
                } else if name.starts_with(&query) {
                    1
                } else if name
                    .split(|ch: char| !ch.is_alphanumeric())
                    .any(|word| word.starts_with(&query))
                {
                    2
                } else if name.contains(&query) {
                    3
                } else if terms.iter().all(|term| name.contains(term)) {
                    4
                } else {
                    return None;
                };

                Some((score, index))
            })
            .collect();

        matches.sort_by(|(score_a, index_a), (score_b, index_b)| {
            score_a.cmp(score_b).then_with(|| {
                self.apps[*index_a]
                    .name
                    .to_lowercase()
                    .cmp(&self.apps[*index_b].name.to_lowercase())
            })
        });

        self.filtered = matches.into_iter().map(|(_, index)| index).collect();
        self.selected = 0;
    }

    fn process_background_results(&mut self) -> bool {
        let mut changed = false;

        if let Ok(discovered) = self.discovery_rx.try_recv() {
            self.apps = discovered
                .into_iter()
                .map(|app| AppEntry {
                    name: app.name,
                    launch_path: app.launch_path,
                    icon: app.icon,
                    icon_requested: false,
                    icon_bgra: None,
                })
                .collect();

            self.indexing = false;
            self.rebuild_filter();
            changed = true;
        }

        while let Ok(result) = self.icon_result_rx.try_recv() {
            if result.generation != self.icon_generation {
                continue;
            }

            let Some(app) = self.apps.get_mut(result.index) else {
                continue;
            };

            if let Some(mut rgba) = result.pixels_rgba {
                if rgba.len() == ICON_SIZE * ICON_SIZE * 4 {
                    // GDI's 32-bit BI_RGB DIB expects BGRA channel order.
                    // StretchDIBits ignores alpha, so composite on row colour.
                    for pixel in rgba.chunks_exact_mut(4) {
                        let alpha = pixel[3] as u16;
                        let inv = 255 - alpha;
                        let red = (pixel[0] as u16 * alpha
                            + ICON_BG_R as u16 * inv) / 255;
                        let green = (pixel[1] as u16 * alpha
                            + ICON_BG_G as u16 * inv) / 255;
                        let blue = (pixel[2] as u16 * alpha
                            + ICON_BG_B as u16 * inv) / 255;

                        pixel[0] = blue as u8;
                        pixel[1] = green as u8;
                        pixel[2] = red as u8;
                        pixel[3] = 0;
                    }
                    app.icon_bgra = Some(rgba);
                    changed = true;
                }
            }
        }

        changed
    }

    fn request_icon(&mut self, index: usize) {
        let Some(app) = self.apps.get_mut(index) else {
            return;
        };

        if app.icon_requested || app.icon_bgra.is_some() {
            return;
        }

        let Some(icon) = app.icon.clone() else {
            app.icon_requested = true;
            return;
        };

        app.icon_requested = true;
        if self
            .icon_request_tx
            .send(IconRequest {
                index,
                generation: self.icon_generation,
                icon,
            })
            .is_err()
        {
            if let Some(app) = self.apps.get_mut(index) {
                app.icon_requested = false;
            }
        }
    }

    fn current_height(&self) -> i32 {
        if self.query.trim().is_empty() {
            return COMPACT_HEIGHT;
        }

        let rows = if self.indexing {
            1
        } else {
            self.filtered.len().clamp(1, MAX_RESULTS)
        };

        COMPACT_HEIGHT + rows as i32 * ROW_HEIGHT + FOOTER_HEIGHT + 8
    }

    fn visible_start(&self) -> usize {
        self.selected
            .saturating_sub(MAX_RESULTS.saturating_sub(1))
    }

    fn launch_selected(&mut self) {
        let Some(&index) = self.filtered.get(self.selected) else {
            return;
        };

        let path = self.apps[index].launch_path.clone();
        if shell_open(&path) {
            self.minimize();
        }
    }

    fn minimize(&mut self) {
        if !self.visible {
            return;
        }

        self.visible = false;
        self.query.clear();
        self.pending_high_surrogate = None;
        self.filtered.clear();
        self.selected = 0;
        self.icon_generation = self.icon_generation.wrapping_add(1);

        unsafe {
            resize_palette(self);
            ShowWindow(self.hwnd, SW_MINIMIZE);
        }
    }

    fn show(&mut self) {
        self.visible = true;
        self.query.clear();
        self.pending_high_surrogate = None;
        self.filtered.clear();
        self.selected = 0;
        self.icon_generation = self.icon_generation.wrapping_add(1);

        unsafe {
            resize_palette(self);
            let (x, y) = launcher_position();
            SetWindowPos(
                self.hwnd,
                null_mut(),
                x,
                y,
                WINDOW_WIDTH,
                self.current_height(),
                SWP_NOZORDER | SWP_SHOWWINDOW,
            );
            ShowWindow(self.hwnd, SW_RESTORE);
            SetForegroundWindow(self.hwnd);
            SetFocus(self.hwnd);
            InvalidateRect(self.hwnd, null(), 1);
        }
    }

    fn resize(&self) {
        unsafe { resize_palette(self) };
    }
}

fn launcher_position() -> (i32, i32) {
    unsafe {
        let width = GetSystemMetrics(SM_CXSCREEN);
        let height = GetSystemMetrics(SM_CYSCREEN);
        (((width - WINDOW_WIDTH) / 2).max(0), (height * 14 / 100).max(70))
    }
}

unsafe fn resize_palette(state: &AppState) {
    let (x, y) = launcher_position();
    SetWindowPos(
        state.hwnd,
        null_mut(),
        x,
        y,
        WINDOW_WIDTH,
        state.current_height(),
        SWP_NOZORDER,
    );
}

unsafe fn fill_round_rect(
    hdc: *mut c_void,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    radius: i32,
    fill: COLORREF,
    border: Option<COLORREF>,
) {
    let brush = CreateSolidBrush(fill);
    let pen = match border {
        Some(color) => CreatePen(PS_SOLID_VALUE, 1, color),
        None => CreatePen(PS_NULL_VALUE, 0, fill),
    };

    let old_brush = SelectObject(hdc, brush);
    let old_pen = SelectObject(hdc, pen);
    RoundRect(hdc, left, top, right, bottom, radius, radius);
    SelectObject(hdc, old_brush);
    SelectObject(hdc, old_pen);
    DeleteObject(brush);
    DeleteObject(pen);
}

unsafe fn draw_text(
    hdc: *mut c_void,
    x: i32,
    y: i32,
    value: &str,
    color: COLORREF,
) {
    let text = wide(value);

    // GDI defaults to OPAQUE text backgrounds (white unless SetBkColor was
    // changed). Transparent mode is essential for a custom-drawn search bar:
    // otherwise every string is painted on a white rectangular patch.
    SetBkMode(hdc, TRANSPARENT_BK);
    SetTextColor(hdc, color);
    TextOutW(hdc, x, y, text.as_ptr(), (text.len() - 1) as i32);
}

unsafe fn draw_close_glyph(hdc: *mut c_void, x: i32, y: i32) {
    let pen = CreatePen(PS_SOLID_VALUE, 1, MUTED);
    let old_pen = SelectObject(hdc, pen);
    MoveToEx(hdc, x, y, null_mut());
    LineTo(hdc, x + 9, y + 9);
    MoveToEx(hdc, x + 9, y, null_mut());
    LineTo(hdc, x, y + 9);
    SelectObject(hdc, old_pen);
    DeleteObject(pen);
}

unsafe fn draw_search_glyph(hdc: *mut c_void, x: i32, y: i32) {
    let pen = CreatePen(PS_SOLID_VALUE, 2, MUTED);
    let brush = CreateSolidBrush(SEARCH_BG);
    let old_pen = SelectObject(hdc, pen);
    let old_brush = SelectObject(hdc, brush);

    Ellipse(hdc, x, y, x + 17, y + 17);
    MoveToEx(hdc, x + 13, y + 14, null_mut());
    LineTo(hdc, x + 21, y + 22);

    SelectObject(hdc, old_brush);
    SelectObject(hdc, old_pen);
    DeleteObject(brush);
    DeleteObject(pen);
}

unsafe fn draw_caret(hdc: *mut c_void, query: &str, font: *mut c_void) {
    if query.is_empty() {
        return;
    }

    let encoded = wide(query);
    let mut extent = windows_sys::Win32::Foundation::SIZE { cx: 0, cy: 0 };
    let old_font = SelectObject(hdc, font);
    GetTextExtentPoint32W(
        hdc,
        encoded.as_ptr(),
        (encoded.len() - 1) as i32,
        &mut extent,
    );
    SelectObject(hdc, old_font);

    let x = (77 + extent.cx + 1).min(WINDOW_WIDTH - 50);
    let pen = CreatePen(PS_SOLID_VALUE, 1, ACCENT);
    let old_pen = SelectObject(hdc, pen);
    MoveToEx(hdc, x, 25, null_mut());
    LineTo(hdc, x, 49);
    SelectObject(hdc, old_pen);
    DeleteObject(pen);
}

unsafe fn draw_icon(hdc: *mut c_void, x: i32, y: i32, pixels: &[u8]) {
    if pixels.len() != ICON_SIZE * ICON_SIZE * 4 {
        return;
    }

    let mut info: BITMAPINFO = std::mem::zeroed();
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: ICON_SIZE as i32,
        biHeight: -(ICON_SIZE as i32),
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB_VALUE,
        biSizeImage: (ICON_SIZE * ICON_SIZE * 4) as u32,
        ..Default::default()
    };

    StretchDIBits(
        hdc,
        x,
        y,
        ICON_DRAW_SIZE,
        ICON_DRAW_SIZE,
        0,
        0,
        ICON_SIZE as i32,
        ICON_SIZE as i32,
        pixels.as_ptr() as *const c_void,
        &info,
        DIB_RGB_COLORS_VALUE,
        SRCCOPY_VALUE,
    );
}

unsafe fn draw_generic_icon(hdc: *mut c_void, x: i32, y: i32, row_fill: COLORREF) {
    fill_round_rect(
        hdc,
        x,
        y,
        x + ICON_DRAW_SIZE,
        y + ICON_DRAW_SIZE,
        6,
        row_fill,
        Some(BORDER),
    );

    let pen = CreatePen(PS_SOLID_VALUE, 1, MUTED);
    let old_pen = SelectObject(hdc, pen);
    MoveToEx(hdc, x + 8, y + 11, null_mut());
    LineTo(hdc, x + 22, y + 11);
    MoveToEx(hdc, x + 8, y + 16, null_mut());
    LineTo(hdc, x + 22, y + 16);
    MoveToEx(hdc, x + 8, y + 21, null_mut());
    LineTo(hdc, x + 18, y + 21);
    SelectObject(hdc, old_pen);
    DeleteObject(pen);
}

unsafe fn paint(hwnd: HWND, state: &mut AppState) {
    let mut paint_struct: PAINTSTRUCT = std::mem::zeroed();
    let hdc = BeginPaint(hwnd, &mut paint_struct);
    if hdc.is_null() {
        return;
    }

    let mut client: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut client);
    let old_font = SelectObject(hdc, state.font);
    // All GDI text must blend into the palette, never paint a solid backdrop.
    SetBkMode(hdc, TRANSPARENT_BK);

    let bg_brush = CreateSolidBrush(BG);
    FillRect(hdc, &client, bg_brush);
    DeleteObject(bg_brush);

    fill_round_rect(
        hdc,
        0,
        0,
        client.right,
        client.bottom,
        14,
        BG,
        Some(BORDER),
    );

    fill_round_rect(
        hdc,
        10,
        SEARCH_TOP,
        client.right - 10,
        SEARCH_TOP + SEARCH_HEIGHT,
        12,
        SEARCH_BG,
        Some(if state.active { ACTIVE_BORDER } else { BORDER }),
    );

    draw_search_glyph(hdc, 28, 27);

    if state.query.is_empty() {
        draw_text(hdc, 77, 28, "Search apps…", MUTED);
    } else {
        draw_text(hdc, 77, 28, &state.query, TEXT);
        draw_caret(hdc, &state.query, state.font);
    }

    // A quiet close affordance with a hairline divider; both are vector
    // strokes rather than a font glyph so they render consistently.
    let divider_pen = CreatePen(PS_SOLID_VALUE, 1, BORDER);
    let old_divider_pen = SelectObject(hdc, divider_pen);
    MoveToEx(hdc, client.right - 53, 22, null_mut());
    LineTo(hdc, client.right - 53, 54);
    SelectObject(hdc, old_divider_pen);
    DeleteObject(divider_pen);
    draw_close_glyph(hdc, client.right - 32, 31);

    if !state.query.trim().is_empty() {
        if state.indexing {
            draw_text(hdc, 18, RESULTS_TOP + 12, "Searching applications…", MUTED);
        } else if state.filtered.is_empty() {
            draw_text(hdc, 18, RESULTS_TOP + 12, "No matching apps", MUTED);
        } else {
            let start = state.visible_start();
            let end = state.filtered.len().min(start + MAX_RESULTS);

            for position in start..end {
                let app_index = state.filtered[position];
                let visible_row = position - start;
                let top = RESULTS_TOP + 4 + visible_row as i32 * ROW_HEIGHT;
                let bottom = top + ROW_HEIGHT - 2;
                let selected = state.selected == position;
                let row_fill = if selected { ROW_SELECTED } else { BG };

                if selected {
                    fill_round_rect(
                        hdc,
                        11,
                        top,
                        client.right - 11,
                        bottom,
                        7,
                        row_fill,
                        None,
                    );
                    fill_round_rect(
                        hdc,
                        11,
                        top + 10,
                        13,
                        bottom - 10,
                        1,
                        ACCENT,
                        None,
                    );
                } else {
                    let _ = ROW_HOVER;
                }

                let icon_x = 24;
                let icon_y = top + 5;
                if let Some(icon) = state.apps[app_index].icon_bgra.as_ref() {
                    draw_icon(hdc, icon_x, icon_y, icon);
                } else {
                    state.request_icon(app_index);
                    draw_generic_icon(hdc, icon_x, icon_y, row_fill);
                }

                draw_text(
                    hdc,
                    68,
                    top + 13,
                    &state.apps[app_index].name,
                    if selected { WHITE } else { TEXT },
                );

                if selected {
                    draw_text(hdc, client.right - 30, top + 13, "↵", MUTED);
                }
            }
        }

        let footer_y = client.bottom - 21;
        draw_text(hdc, 17, footer_y, "↑ ↓  Navigate     ↵  Open     Esc  Hide", MUTED);

        let count = if state.indexing {
            "Indexing".to_owned()
        } else {
            format!("{} apps", state.filtered.len())
        };
        let count_width = (count.chars().count() as i32) * 7;
        draw_text(hdc, client.right - count_width - 17, footer_y, &count, MUTED);
    }

    SelectObject(hdc, old_font);
    EndPaint(hwnd, &paint_struct);
}

unsafe fn register_global_hotkey(state: &mut AppState) {
    let candidates = [
        (MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, "Ctrl + Alt + Space"),
        (MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, "Ctrl + Shift + Space"),
        (MOD_ALT | MOD_SHIFT | MOD_NOREPEAT, "Alt + Shift + Space"),
    ];

    for (modifiers, label) in candidates {
        if RegisterHotKey(state.hwnd, HOTKEY_ID, modifiers, VK_SPACE) != 0 {
            state.hotkey_registered = true;
            state.hotkey_label = label.to_owned();
            return;
        }
    }

    state.hotkey_label = "Shortcut unavailable".to_owned();
}

fn shell_open(path: &std::path::Path) -> bool {
    let operation = wide("open");
    let target = wide(&path.to_string_lossy());

    unsafe {
        let result = windows_sys::Win32::UI::Shell::ShellExecuteW(
            null_mut(),
            operation.as_ptr(),
            target.as_ptr(),
            null(),
            null(),
            1,
        ) as isize;
        result > 32
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        let create = &*(lparam as *const CREATESTRUCTW);
        windows_sys::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            create.lpCreateParams as isize,
        );
    }

    let state_ptr = windows_sys::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
        hwnd,
        GWLP_USERDATA,
    ) as *mut AppState;

    if state_ptr.is_null() {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    let state = &mut *state_ptr;

    match message {
        WM_CREATE => {
            state.hwnd = hwnd;

            // Ask Windows 11's DWM for native rounded top-level corners. This
            // changes geometry only; the palette remains fully opaque.
            let corner_preference: i32 = 2; // DWMWCP_ROUND
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                &corner_preference as *const i32 as *const c_void,
                std::mem::size_of::<i32>() as u32,
            );

            state.font = CreateFontW(
                -19,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                wide("Segoe UI Variable").as_ptr(),
            );
            register_global_hotkey(state);
            windows_sys::Win32::UI::WindowsAndMessaging::SetTimer(hwnd, TIMER_ID, 80, None);
            SetFocus(hwnd);
            0
        }
        WM_CHAR => {
            state.append_text_unit(wparam as u16);
            resize_palette(state);
            InvalidateRect(hwnd, null(), 1);
            0
        }
        WM_KEYDOWN => {
            let ctrl = (GetKeyState(VK_CONTROL) as u16 & 0x8000) != 0;

            match wparam {
                VK_RETURN => {
                    state.launch_selected();
                    0
                }
                VK_ESCAPE => {
                    state.minimize();
                    0
                }
                VK_UP => {
                    state.selected = state.selected.saturating_sub(1);
                    InvalidateRect(hwnd, null(), 1);
                    0
                }
                VK_DOWN => {
                    if !state.filtered.is_empty() {
                        state.selected = (state.selected + 1).min(state.filtered.len() - 1);
                    }
                    InvalidateRect(hwnd, null(), 1);
                    0
                }
                VK_Q if ctrl => {
                    DestroyWindow(hwnd);
                    0
                }
                _ => DefWindowProcW(hwnd, message, wparam, lparam),
            }
        }
        WM_ACTIVATE => {
            // Losing activation only softens the search outline. It must never
            // minimize the palette: screenshots and app switching are normal.
            state.active = (wparam & 0xFFFF) as u32 != WA_INACTIVE;
            InvalidateRect(hwnd, null(), 1);
            0
        }
        WM_SIZE => {
            if wparam as u32 == SIZE_MINIMIZED {
                state.visible = false;
            } else if wparam as u32 == SIZE_RESTORED {
                state.visible = true;
                SetFocus(hwnd);
                InvalidateRect(hwnd, null(), 1);
            }
            0
        }
        WM_HOTKEY if wparam == HOTKEY_ID as usize => {
            if state.visible {
                state.minimize();
            } else {
                state.show();
            }
            0
        }
        WM_TIMER if wparam == TIMER_ID => {
            if state.process_background_results() {
                resize_palette(state);
                InvalidateRect(hwnd, null(), 1);
            }
            0
        }
        WM_APP_REPAINT => {
            InvalidateRect(hwnd, null(), 1);
            0
        }
        WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
            let x = (lparam as u16) as i16 as i32;
            let y = ((lparam >> 16) as u16) as i16 as i32;

            if y < SEARCH_TOP + SEARCH_HEIGHT && x > WINDOW_WIDTH - CLOSE_GLYPH_RIGHT {
                DestroyWindow(hwnd);
                return 0;
            }

            if y < SEARCH_TOP + SEARCH_HEIGHT {
                SetFocus(hwnd);
                InvalidateRect(hwnd, null(), 1);
                return 0;
            }

            if !state.query.trim().is_empty() && y >= RESULTS_TOP + 4 {
                let start = state.visible_start();
                let row = ((y - (RESULTS_TOP + 4)) / ROW_HEIGHT) as usize;
                let position = start + row;

                if position < state.filtered.len().min(start + MAX_RESULTS) {
                    state.selected = position;
                    if message == WM_LBUTTONDBLCLK {
                        state.launch_selected();
                    } else {
                        SetFocus(hwnd);
                        InvalidateRect(hwnd, null(), 1);
                    }
                }
            }
            0
        }
        WM_PAINT => {
            paint(hwnd, state);
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            windows_sys::Win32::UI::WindowsAndMessaging::KillTimer(hwnd, TIMER_ID);
            if state.hotkey_registered {
                UnregisterHotKey(hwnd, HOTKEY_ID);
            }
            if !state.font.is_null() {
                DeleteObject(state.font);
            }
            PostQuitMessage(0);
            0
        }
        ERASE_BACKGROUND_MSG => 1,
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

pub fn run() {
    unsafe {
        let instance = GetModuleHandleW(null());
        if instance.is_null() {
            return;
        }

        let discovery_rx = create_discovery_worker();
        let (icon_request_tx, icon_result_rx) = create_icon_worker();

        let mut state = Box::new(AppState::new(
            instance,
            discovery_rx,
            icon_request_tx,
            icon_result_rx,
        ));

        let class_name = wide(CLASS_NAME);
        let class = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS | CS_DROPSHADOW,
            lpfnWndProc: Some(window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), 32512usize as *const u16),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
        };

        if RegisterClassW(&class) == 0 {
            return;
        }

        let (x, y) = launcher_position();
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
            class_name.as_ptr(),
            wide(&format!("LATCH {APP_VERSION}")).as_ptr(),
            WS_POPUP | WS_SYSMENU | WS_CLIPCHILDREN,
            x,
            y,
            WINDOW_WIDTH,
            COMPACT_HEIGHT,
            null_mut(),
            null_mut(),
            instance,
            (&mut *state as *mut AppState).cast::<c_void>(),
        );

        if hwnd.is_null() {
            return;
        }

        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);

        let mut message: MSG = std::mem::zeroed();
        loop {
            let result = GetMessageW(&mut message, null_mut(), 0, 0);
            if result <= 0 {
                break;
            }
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}
