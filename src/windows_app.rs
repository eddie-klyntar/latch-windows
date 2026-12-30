//! LATCH 0.0.0.5 — lightweight Win32/GDI command palette.
//!
//! No egui, eframe, Glow, GPU context, or always-on-top window. The shell
//! catalogue is indexed in the background, while shell icons are extracted
//! only for visible results. The unowned WS_EX_APPWINDOW top-level window
//! keeps a taskbar button and minimizes when another app takes focus.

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
    Graphics::Gdi::{
        BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, EndPaint,
        Ellipse, FillRect, InvalidateRect, LineTo, MoveToEx, RoundRect, SelectObject, SetBkColor,
        SetBkMode, SetTextColor, StretchDIBits, TextOutW, BITMAPINFO, BITMAPINFOHEADER,
        PAINTSTRUCT,
    },
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Input::KeyboardAndMouse::{GetKeyState, RegisterHotKey, SetFocus, UnregisterHotKey},
        WindowsAndMessaging::{
            CallWindowProcW, CreateWindowExW, DefWindowProcW, DestroyWindow,
            DispatchMessageW, GetClientRect, GetMessageW, GetSystemMetrics,
            GetWindowLongPtrW, GetWindowTextW, KillTimer, LoadCursorW,
            PostMessageW, PostQuitMessage, RegisterClassW, SendMessageW, SetForegroundWindow,
            SetWindowLongPtrW, SetWindowPos, SetWindowTextW, SetTimer, ShowWindow,
            TranslateMessage, CREATESTRUCTW, MSG, WNDCLASSW, WNDPROC,
            CS_DBLCLKS, CS_DROPSHADOW, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA,
            GWLP_WNDPROC, SW_MINIMIZE, SW_RESTORE, SW_SHOW, SWP_NOZORDER,
            SWP_SHOWWINDOW, WA_INACTIVE, WM_ACTIVATE, WM_APP, WM_CLOSE, WM_COMMAND,
            WM_CREATE, WM_CTLCOLOREDIT, WM_DESTROY, WM_HOTKEY, WM_LBUTTONDBLCLK,
            WM_LBUTTONUP, WM_NCCREATE, WM_PAINT, WM_TIMER, WS_CHILD,
            WS_CLIPCHILDREN, WS_EX_APPWINDOW, WS_POPUP, WS_SYSMENU, WS_TABSTOP,
            WS_VISIBLE, ES_AUTOHSCROLL, SM_CXSCREEN, SM_CYSCREEN,
        },
    },
};
use wintheon::file::{FileEntry, FileIcon, IconSize, Priority};
use wintheon::gather::Gatherer;

const APP_VERSION: &str = "0.0.0.5";
const CLASS_NAME: &str = "LatchWin32Palette";
const WINDOW_WIDTH: i32 = 620;
const COMPACT_HEIGHT: i32 = 76;
const SEARCH_TOP: i32 = 10;
const SEARCH_HEIGHT: i32 = 56;
const RESULTS_TOP: i32 = 76;
const ROW_HEIGHT: i32 = 44;
const FOOTER_HEIGHT: i32 = 25;
const MAX_RESULTS: usize = 6;

const SEARCH_ID: i32 = 1001;
const TIMER_ID: usize = 1;
const HOTKEY_ID: i32 = 0x4C41;

const WM_APP_LAUNCH: u32 = WM_APP + 1;
const WM_APP_HIDE: u32 = WM_APP + 2;
const WM_APP_UP: u32 = WM_APP + 3;
const WM_APP_DOWN: u32 = WM_APP + 4;
const WM_APP_QUIT: u32 = WM_APP + 5;

const WM_NC_CREATE: u32 = WM_NCCREATE;
const WM_CREATE_MSG: u32 = WM_CREATE;
const WM_DESTROY_MSG: u32 = WM_DESTROY;
const WM_CLOSE_MSG: u32 = WM_CLOSE;
const WM_PAINT_MSG: u32 = WM_PAINT;
const WM_COMMAND_MSG: u32 = WM_COMMAND;
const WM_HOTKEY_MSG: u32 = WM_HOTKEY;
const WM_ACTIVATE_MSG: u32 = WM_ACTIVATE;
const WM_TIMER_MSG: u32 = WM_TIMER;
const WM_CTLCOLOREDIT_MSG: u32 = WM_CTLCOLOREDIT;
const WM_LBUTTONUP_MSG: u32 = WM_LBUTTONUP;
const WM_LBUTTONDBLCLK_MSG: u32 = WM_LBUTTONDBLCLK;

const EN_CHANGE: u32 = 0x0300;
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

const EM_SETSEL: u32 = 0x00B1;
const EM_SETCUEBANNER: u32 = 0x1501;
const WM_SETFONT: u32 = 0x0030;

const SW_MINIMIZE_VALUE: i32 = SW_MINIMIZE;
const SW_RESTORE_VALUE: i32 = SW_RESTORE;
const SW_SHOW_VALUE: i32 = SW_SHOW;

const ICON_SIZE: usize = 32;
const ICON_DRAW_SIZE: i32 = 30;
const ICON_BG_R: u8 = 37;
const ICON_BG_G: u8 = 40;
const ICON_BG_B: u8 = 46;

const BG: COLORREF = rgb(17, 18, 21);
const SEARCH_BG: COLORREF = rgb(29, 31, 36);
const ROW_SELECTED: COLORREF = rgb(40, 44, 52);
const ROW_HOVER: COLORREF = rgb(31, 34, 39);
const BORDER: COLORREF = rgb(49, 53, 61);
const TEXT: COLORREF = rgb(235, 237, 241);
const MUTED: COLORREF = rgb(137, 144, 155);
const ACCENT: COLORREF = rgb(119, 166, 232);
const WHITE: COLORREF = rgb(255, 255, 255);

const PS_SOLID_VALUE: i32 = 0;
const PS_NULL_VALUE: i32 = 5;
const TRANSPARENT_BK: i32 = 1;
const OPAQUE_BK: i32 = 2;
const DIB_RGB_COLORS_VALUE: u32 = 0;
const SRCCOPY_VALUE: u32 = 0x00CC0020;
const BI_RGB_VALUE: u32 = 0;
const SWP_SHOWWINDOW_VALUE: u32 = SWP_SHOWWINDOW;
const SWP_NOZORDER_VALUE: u32 = SWP_NOZORDER;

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
    edit: HWND,
    instance: HINSTANCE,
    edit_original_proc: isize,

    font: *mut c_void,
    edit_brush: *mut c_void,
    window_brush: *mut c_void,
    search_brush: *mut c_void,

    apps: Vec<AppEntry>,
    filtered: Vec<usize>,
    selected: usize,
    query: String,
    indexing: bool,

    discovery_rx: Receiver<Vec<DiscoveredApp>>,
    icon_request_tx: Sender<IconRequest>,
    icon_result_rx: Receiver<IconResult>,
    icon_generation: u64,

    visible: bool,
    focus_watch_armed: bool,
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

        let key = name.to_lowercase();
        if !seen.insert(key) {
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
            edit: null_mut(),
            instance,
            edit_original_proc: 0,

            font: null_mut(),
            edit_brush: null_mut(),
            window_brush: null_mut(),
            search_brush: null_mut(),

            apps: Vec::new(),
            filtered: Vec::new(),
            selected: 0,
            query: String::new(),
            indexing: true,

            discovery_rx,
            icon_request_tx,
            icon_result_rx,
            icon_generation: 0,

            visible: true,
            focus_watch_armed: false,
            hotkey_registered: false,
            hotkey_label: "Registering…".to_owned(),
        }
    }

    fn set_query(&mut self, query: String) {
        if query == self.query {
            return;
        }

        self.query = query;
        self.icon_generation = self.icon_generation.wrapping_add(1);

        // Keep the shell icon descriptors, but discard raster data from the
        // previous query so the icon cache stays bounded to recent results.
        for app in &mut self.apps {
            app.icon_requested = false;
            app.icon_bgra = None;
        }

        self.rebuild_filter();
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
                    // Composite transparent pixels on the palette's row colour
                    // because StretchDIBits does not blend alpha.
                    for pixel in rgba.chunks_exact_mut(4) {
                        let alpha = pixel[3] as u16;
                        let inv = 255 - alpha;
                        let red = (pixel[0] as u16 * alpha
                            + ICON_BG_R as u16 * inv)
                            / 255;
                        let green = (pixel[1] as u16 * alpha
                            + ICON_BG_G as u16 * inv)
                            / 255;
                        let blue = (pixel[2] as u16 * alpha
                            + ICON_BG_B as u16 * inv)
                            / 255;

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

        COMPACT_HEIGHT
            + (rows as i32 * ROW_HEIGHT)
            + FOOTER_HEIGHT
            + 8
    }

    fn launch_selected(&mut self) {
        let Some(&index) = self.filtered.get(self.selected) else {
            return;
        };

        let path = self.apps[index].launch_path.clone();
        shell_open(&path);
        self.minimize();
    }

    fn minimize(&mut self) {
        if !self.visible {
            return;
        }

        self.visible = false;
        self.focus_watch_armed = false;
        self.query.clear();
        self.filtered.clear();
        self.selected = 0;
        self.icon_generation = self.icon_generation.wrapping_add(1);

        if !self.edit.is_null() {
            unsafe {
                SetWindowTextW(self.edit, wide("").as_ptr());
            }
        }

        unsafe {
            resize_palette(self);
            ShowWindow(self.hwnd, SW_MINIMIZE_VALUE);
        }
    }

    fn show(&mut self) {
        self.visible = true;
        self.focus_watch_armed = false;
        self.query.clear();
        self.filtered.clear();
        self.selected = 0;
        self.icon_generation = self.icon_generation.wrapping_add(1);

        unsafe {
            if !self.edit.is_null() {
                SetWindowTextW(self.edit, wide("").as_ptr());
            }
            resize_palette(self);
            let (x, y) = launcher_position();
            SetWindowPos(
                self.hwnd,
                null_mut(),
                x,
                y,
                WINDOW_WIDTH,
                self.current_height(),
                SWP_NOZORDER_VALUE | SWP_SHOWWINDOW_VALUE,
            );
            ShowWindow(self.hwnd, SW_RESTORE_VALUE);
            SetForegroundWindow(self.hwnd);
            SetFocus(self.edit);
            if !self.edit.is_null() {
                SendMessageW(self.edit, EM_SETSEL, 0, -1);
            }
            InvalidateRect(self.hwnd, null(), 1);
        }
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
    let height = state.current_height();
    let (x, y) = launcher_position();
    SetWindowPos(
        state.hwnd,
        null_mut(),
        x,
        y,
        WINDOW_WIDTH,
        height,
        SWP_NOZORDER_VALUE,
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
        Some(color) => CreatePen(PS_SOLID_VALUE, 1, color as i32),
        None => CreatePen(PS_NULL_VALUE, 0, fill as i32),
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
    SetTextColor(hdc, color);
    SetBkMode(hdc, TRANSPARENT_BK);
    TextOutW(hdc, x, y, text.as_ptr(), (text.len() - 1) as i32);
}

unsafe fn draw_search_glyph(hdc: *mut c_void, x: i32, y: i32) {
    let pen = CreatePen(PS_SOLID_VALUE, 2, MUTED as i32);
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

    let pen = CreatePen(PS_SOLID_VALUE, 1, MUTED as i32);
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

    // Single search surface — no banner, section heading, or permanent
    // application catalogue.
    fill_round_rect(
        hdc,
        10,
        SEARCH_TOP,
        client.right - 10,
        SEARCH_TOP + SEARCH_HEIGHT,
        12,
        SEARCH_BG,
        Some(BORDER),
    );

    draw_search_glyph(hdc, 28, 27);

    // Close affordance is deliberately quiet and lives inside the search bar.
    draw_text(hdc, client.right - 32, 27, "×", MUTED);

    if !state.query.trim().is_empty() {
        if state.indexing {
            draw_text(hdc, 18, RESULTS_TOP + 12, "Searching applications…", MUTED);
        } else if state.filtered.is_empty() {
            draw_text(hdc, 18, RESULTS_TOP + 12, "No matching apps", MUTED);
        } else {
            let visible_count = state.filtered.len().min(MAX_RESULTS);

            for position in 0..visible_count {
                let app_index = state.filtered[position];
                let top = RESULTS_TOP + 4 + position as i32 * ROW_HEIGHT;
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
                    // Subtle hover/selection treatment without boxed cards.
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

    EndPaint(hwnd, &paint_struct);
}

unsafe fn request_search_text(state: &mut AppState) {
    if state.edit.is_null() {
        return;
    }

    let mut buffer = vec![0u16; 512];
    let copied = GetWindowTextW(state.edit, buffer.as_mut_ptr(), buffer.len() as i32).max(0)
        as usize;
    let query = String::from_utf16_lossy(&buffer[..copied]);
    state.set_query(query);
    resize_palette(state);
    InvalidateRect(state.hwnd, null(), 1);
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

unsafe fn create_controls(hwnd: HWND, state: &mut AppState) {
    state.font = CreateFontW(
        -18,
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
        wide("Segoe UI").as_ptr(),
    );

    state.edit_brush = CreateSolidBrush(SEARCH_BG);
    state.window_brush = CreateSolidBrush(BG);
    state.search_brush = CreateSolidBrush(SEARCH_BG);

    let edit_class = wide("EDIT");
    let empty = wide("");
    state.edit = CreateWindowExW(
        0,
        edit_class.as_ptr(),
        empty.as_ptr(),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL as u32,
        58,
        21,
        WINDOW_WIDTH - 110,
        34,
        hwnd,
        SEARCH_ID as usize as *mut c_void,
        state.instance,
        null(),
    );

    if !state.edit.is_null() {
        SendMessageW(state.edit, WM_SETFONT, state.font as usize, 1);

        let cue = wide("Search apps…");
        SendMessageW(
            state.edit,
            EM_SETCUEBANNER,
            1,
            cue.as_ptr() as LPARAM,
        );

        state.edit_original_proc = GetWindowLongPtrW(state.edit, GWLP_WNDPROC);
        if state.edit_original_proc != 0 {
            SetWindowLongPtrW(
                state.edit,
                GWLP_USERDATA,
                state.edit_original_proc,
            );
            SetWindowLongPtrW(state.edit, GWLP_WNDPROC, edit_window_proc as usize as isize);
        }
    }

    register_global_hotkey(state);
    SetTimer(hwnd, TIMER_ID, 80, None);
}

unsafe extern "system" fn edit_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == 0x0100 {
        let parent = windows_sys::Win32::UI::WindowsAndMessaging::GetParent(hwnd);
        match wparam {
            VK_RETURN => {
                PostMessageW(parent, WM_APP_LAUNCH, 0, 0);
                return 0;
            }
            VK_ESCAPE => {
                PostMessageW(parent, WM_APP_HIDE, 0, 0);
                return 0;
            }
            VK_UP => {
                PostMessageW(parent, WM_APP_UP, 0, 0);
                return 0;
            }
            VK_DOWN => {
                PostMessageW(parent, WM_APP_DOWN, 0, 0);
                return 0;
            }
            VK_Q if (GetKeyState(VK_CONTROL) as u16 & 0x8000) != 0 => {
                PostMessageW(parent, WM_APP_QUIT, 0, 0);
                return 0;
            }
            _ => {}
        }
    }

    let original = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    if original != 0 {
        let proc: WNDPROC = Some(std::mem::transmute(original));
        CallWindowProcW(proc, hwnd, message, wparam, lparam)
    } else {
        DefWindowProcW(hwnd, message, wparam, lparam)
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NC_CREATE {
        let create = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            create.lpCreateParams as isize,
        );
    }

    let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
    if state_ptr.is_null() {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    let state = &mut *state_ptr;

    match message {
        WM_CREATE_MSG => {
            state.hwnd = hwnd;
            create_controls(hwnd, state);
            SetFocus(state.edit);
            0
        }
        WM_COMMAND_MSG => {
            let control_id = (wparam & 0xFFFF) as i32;
            let notification = ((wparam >> 16) & 0xFFFF) as u32;

            if control_id == SEARCH_ID && notification == EN_CHANGE {
                request_search_text(state);
            }
            0
        }
        WM_CTLCOLOREDIT_MSG => {
            let hdc = lparam as *mut c_void;
            SetTextColor(hdc, TEXT);
            SetBkColor(hdc, SEARCH_BG);
            SetBkMode(hdc, OPAQUE_BK);
            state.edit_brush as isize
        }
        WM_ACTIVATE_MSG => {
            let activation = (wparam & 0xFFFF) as u32;
            if activation == WA_INACTIVE && state.visible && state.focus_watch_armed {
                state.minimize();
            } else if activation != WA_INACTIVE {
                state.visible = true;
                state.focus_watch_armed = true;
            }
            0
        }
        WM_HOTKEY_MSG if wparam == HOTKEY_ID as usize => {
            if state.visible {
                state.minimize();
            } else {
                state.show();
            }
            0
        }
        WM_TIMER_MSG if wparam == TIMER_ID => {
            let changed = state.process_background_results();
            if changed {
                resize_palette(state);
                InvalidateRect(hwnd, null(), 1);
            }
            0
        }
        WM_APP_LAUNCH => {
            state.launch_selected();
            0
        }
        WM_APP_HIDE => {
            state.minimize();
            0
        }
        WM_APP_UP => {
            state.selected = state.selected.saturating_sub(1);
            InvalidateRect(hwnd, null(), 1);
            0
        }
        WM_APP_DOWN => {
            if !state.filtered.is_empty() {
                state.selected = (state.selected + 1).min(state.filtered.len() - 1);
            }
            InvalidateRect(hwnd, null(), 1);
            0
        }
        WM_APP_QUIT => {
            DestroyWindow(hwnd);
            0
        }
        WM_LBUTTONUP_MSG | WM_LBUTTONDBLCLK_MSG => {
            let x = (lparam as u16) as i16 as i32;
            let y = ((lparam >> 16) as u16) as i16 as i32;

            if y < SEARCH_TOP + SEARCH_HEIGHT && x > WINDOW_WIDTH - 48 {
                DestroyWindow(hwnd);
                return 0;
            }

            if !state.query.trim().is_empty() && y >= RESULTS_TOP + 4 {
                let row = ((y - (RESULTS_TOP + 4)) / ROW_HEIGHT) as usize;
                if row < state.filtered.len().min(MAX_RESULTS) {
                    state.selected = row;
                    if message == WM_LBUTTONDBLCLK_MSG {
                        state.launch_selected();
                    } else {
                        SetFocus(state.edit);
                        InvalidateRect(hwnd, null(), 1);
                    }
                }
            }
            0
        }
        WM_PAINT_MSG => {
            paint(hwnd, state);
            0
        }
        WM_CLOSE_MSG => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY_MSG => {
            KillTimer(hwnd, TIMER_ID);
            if state.hotkey_registered {
                UnregisterHotKey(hwnd, HOTKEY_ID);
            }

            for object in [
                state.font,
                state.edit_brush,
                state.window_brush,
                state.search_brush,
            ] {
                if !object.is_null() {
                    DeleteObject(object);
                }
            }

            PostQuitMessage(0);
            0
        }
        0x0014 => 1, // WM_ERASEBKGND — WM_PAINT draws the full opaque surface.
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

fn shell_open(path: &std::path::Path) {
    let operation = wide("open");
    let target = wide(&path.to_string_lossy());

    unsafe {
        windows_sys::Win32::UI::Shell::ShellExecuteW(
            null_mut(),
            operation.as_ptr(),
            target.as_ptr(),
            null(),
            null(),
            1,
        );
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

        ShowWindow(hwnd, SW_SHOW_VALUE);
        SetForegroundWindow(hwnd);
        SetFocus(state.edit);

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
