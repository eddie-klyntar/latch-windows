//! Native Win32 implementation of LATCH 0.0.0.1.
//!
//! The first release discovers Start Menu and Desktop entries, filters them
//! as the user types, launches the selected item through the Windows Shell,
//! and registers Ctrl+Alt+Space as a system-wide show/hide shortcut.

use std::{
    collections::HashSet,
    env,
    ffi::c_void,
    fs,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};

use windows_sys::Win32::{
    Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::GetSysColorBrush,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Input::KeyboardAndMouse::{GetKeyState, RegisterHotKey, UnregisterHotKey},
        Shell::ShellExecuteW,
        WindowsAndMessaging::{
            CallWindowProcW, CreateWindowExW, DefWindowProcW, DispatchMessageW, GetDlgItem,
            GetMessageW, GetParent, GetSystemMetrics, GetWindowLongPtrW, GetWindowTextLengthW,
            GetWindowTextW, IsWindowVisible, LoadCursorW, MessageBoxW, PostMessageW,
            PostQuitMessage, RegisterClassW, SendMessageW, SetFocus, SetForegroundWindow,
            SetWindowLongPtrW, SetWindowTextW, ShowWindow, TranslateMessage, UpdateWindow,
            CREATESTRUCTW, WNDCLASSW, WNDPROC, GWLP_USERDATA, GWLP_WNDPROC,
        },
    },
};

const APP_VERSION: &str = "0.0.0.1";
const WINDOW_CLASS: &str = "LatchNativeWindow";
const WINDOW_WIDTH: i32 = 700;
const WINDOW_HEIGHT: i32 = 620;

const HOTKEY_ID: i32 = 1;
const HOTKEY_MODIFIERS: u32 = 0x0001 | 0x0002; // MOD_ALT | MOD_CONTROL
const VK_SPACE_KEY: u32 = 0x20;

const ID_SEARCH: i32 = 1001;
const ID_RESULTS: i32 = 1002;
const ID_LAUNCH: i32 = 1003;
const ID_REFRESH: i32 = 1004;
const ID_QUIT: i32 = 1005;
const ID_STATUS: i32 = 1006;
const ID_HINT: i32 = 1007;

const WM_NCCREATE_MSG: u32 = 0x0081;
const WM_CREATE_MSG: u32 = 0x0001;
const WM_DESTROY_MSG: u32 = 0x0002;
const WM_CLOSE_MSG: u32 = 0x0010;
const WM_COMMAND_MSG: u32 = 0x0111;
const WM_HOTKEY_MSG: u32 = 0x0312;
const WM_KEYDOWN_MSG: u32 = 0x0100;
const WM_SETFONT_MSG: u32 = 0x0030;

const EN_CHANGE: u32 = 0x0300;
const BN_CLICKED: u32 = 0;
const LBN_SELCHANGE: u32 = 1;
const LBN_DBLCLK: u32 = 2;

const LB_ADDSTRING: u32 = 0x0180;
const LB_RESETCONTENT: u32 = 0x0184;
const LB_SETCURSEL: u32 = 0x0186;
const LB_GETCURSEL: u32 = 0x0188;
const EM_SETCUEBANNER: u32 = 0x1501;

const VK_RETURN_KEY: usize = 0x0D;
const VK_ESCAPE_KEY: usize = 0x1B;
const VK_DOWN_KEY: usize = 0x28;
const VK_CONTROL_KEY: i32 = 0x11;
const VK_Q_KEY: usize = 0x51;

const SW_HIDE_VALUE: i32 = 0;
const SW_SHOW_VALUE: i32 = 5;
const SW_RESTORE_VALUE: i32 = 9;
const SW_SHOWNORMAL_VALUE: i32 = 1;

const MAX_DISCOVERED_APPS: usize = 1200;
const MAX_SCAN_DEPTH: usize = 8;

const WS_OVERLAPPED_VALUE: u32 = 0x00000000;
const WS_CAPTION_VALUE: u32 = 0x00C00000;
const WS_SYSMENU_VALUE: u32 = 0x00080000;
const WS_MINIMIZEBOX_VALUE: u32 = 0x00020000;
const WS_CHILD_VALUE: u32 = 0x40000000;
const WS_VISIBLE_VALUE: u32 = 0x10000000;
const WS_TABSTOP_VALUE: u32 = 0x00010000;
const WS_BORDER_VALUE: u32 = 0x00800000;
const WS_VSCROLL_VALUE: u32 = 0x00200000;
const WS_EX_APPWINDOW_VALUE: u32 = 0x00040000;
const WS_EX_CLIENTEDGE_VALUE: u32 = 0x00000200;
const ES_AUTOHSCROLL_VALUE: u32 = 0x0080;
const LBS_NOTIFY_VALUE: u32 = 0x0001;
const LBS_HASSTRINGS_VALUE: u32 = 0x0040;
const LBS_NOINTEGRALHEIGHT_VALUE: u32 = 0x0100;
const BS_DEFPUSHBUTTON_VALUE: u32 = 0x0001;
const CS_VREDRAW_VALUE: u32 = 0x0001;
const CS_HREDRAW_VALUE: u32 = 0x0002;

type NativeWindowProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

#[derive(Clone)]
struct AppEntry {
    name: String,
    path: PathBuf,
}

struct AppState {
    instance: HINSTANCE,
    edit: HWND,
    list: HWND,
    status: HWND,
    apps: Vec<AppEntry>,
    filtered: Vec<usize>,
    hotkey_registered: bool,
}

impl AppState {
    fn new(instance: HINSTANCE) -> Self {
        Self {
            instance,
            edit: null_mut(),
            list: null_mut(),
            status: null_mut(),
            apps: discover_applications(),
            filtered: Vec::new(),
            hotkey_registered: false,
        }
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn run() {
    unsafe {
        let instance = GetModuleHandleW(null());
        let class_name = wide(WINDOW_CLASS);
        let window_title = wide(&format!("LATCH {APP_VERSION}"));

        let window_class = WNDCLASSW {
            style: CS_HREDRAW_VALUE | CS_VREDRAW_VALUE,
            lpfnWndProc: Some(window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), 32512usize as *const u16),
            hbrBackground: GetSysColorBrush(5),
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
        };

        if RegisterClassW(&window_class) == 0 {
            show_error("LATCH could not register its native window class.");
            return;
        }

        let state_ptr = Box::into_raw(Box::new(AppState::new(instance)));
        let x = (GetSystemMetrics(0) - WINDOW_WIDTH) / 2;
        let y = (GetSystemMetrics(1) - WINDOW_HEIGHT) / 2;

        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW_VALUE,
            class_name.as_ptr(),
            window_title.as_ptr(),
            WS_OVERLAPPED_VALUE
                | WS_CAPTION_VALUE
                | WS_SYSMENU_VALUE
                | WS_MINIMIZEBOX_VALUE,
            x,
            y,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
            null_mut(),
            null_mut(),
            instance,
            state_ptr.cast::<c_void>(),
        );

        if hwnd.is_null() {
            drop(Box::from_raw(state_ptr));
            show_error("LATCH could not create its application window.");
            return;
        }

        let state = &mut *state_ptr;
        state.hotkey_registered =
            RegisterHotKey(hwnd, HOTKEY_ID, HOTKEY_MODIFIERS, VK_SPACE_KEY) != 0;

        refresh_results(state);
        if !state.hotkey_registered {
            set_status(
                state,
                "Applications loaded. Ctrl+Alt+Space could not be registered (it may already be in use).",
            );
        }

        ShowWindow(hwnd, SW_SHOW_VALUE);
        UpdateWindow(hwnd);
        SetForegroundWindow(hwnd);
        SetFocus(state.edit);

        let mut message = std::mem::zeroed();
        loop {
            let result = GetMessageW(&mut message, null_mut(), 0, 0);
            if result <= 0 {
                break;
            }
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }

        drop(Box::from_raw(state_ptr));
    }
}

unsafe fn show_error(message: &str) {
    let text = wide(message);
    let title = wide("LATCH");
    MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), 0x00000010);
}

unsafe fn create_child(
    parent: HWND,
    instance: HINSTANCE,
    class: &str,
    text: &str,
    style: u32,
    ex_style: u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    id: i32,
) -> HWND {
    let class_name = wide(class);
    let window_text = wide(text);
    let control = CreateWindowExW(
        ex_style,
        class_name.as_ptr(),
        window_text.as_ptr(),
        WS_CHILD_VALUE | WS_VISIBLE_VALUE | style,
        x,
        y,
        width,
        height,
        parent,
        id as usize as *mut c_void,
        instance,
        null(),
    );

    if !control.is_null() {
        // Use the standard Windows GUI font for consistent native controls.
        let gui_font = windows_sys::Win32::Graphics::Gdi::GetStockObject(17);
        SendMessageW(control, WM_SETFONT_MSG, gui_font as usize, 1);
    }

    control
}

unsafe fn create_controls(hwnd: HWND, state: &mut AppState) {
    create_child(
        hwnd, state.instance, "STATIC", "LATCH", 0, 0, 24, 18, 620, 42, 0,
    );
    create_child(
        hwnd,
        state.instance,
        "STATIC",
        &format!("Version {APP_VERSION}  |  A fast, keyboard-first Windows launcher"),
        0,
        0,
        25,
        58,
        640,
        22,
        0,
    );
    create_child(
        hwnd,
        state.instance,
        "STATIC",
        "SEARCH APPLICATIONS",
        0,
        0,
        24,
        96,
        640,
        20,
        0,
    );

    state.edit = create_child(
        hwnd,
        state.instance,
        "EDIT",
        "",
        WS_TABSTOP_VALUE | WS_BORDER_VALUE | ES_AUTOHSCROLL_VALUE,
        WS_EX_CLIENTEDGE_VALUE,
        24,
        121,
        652,
        34,
        ID_SEARCH,
    );

    state.list = create_child(
        hwnd,
        state.instance,
        "LISTBOX",
        "",
        WS_TABSTOP_VALUE
            | WS_BORDER_VALUE
            | WS_VSCROLL_VALUE
            | LBS_NOTIFY_VALUE
            | LBS_HASSTRINGS_VALUE
            | LBS_NOINTEGRALHEIGHT_VALUE,
        WS_EX_CLIENTEDGE_VALUE,
        24,
        170,
        652,
        316,
        ID_RESULTS,
    );

    state.status = create_child(
        hwnd,
        state.instance,
        "STATIC",
        "Discovering applications...",
        0,
        0,
        24,
        494,
        652,
        20,
        ID_STATUS,
    );

    create_child(
        hwnd,
        state.instance,
        "STATIC",
        "Ctrl+Alt+Space: show/hide    Enter: launch    Down: browse    Esc: hide    Ctrl+Q: quit",
        0,
        0,
        24,
        518,
        652,
        20,
        ID_HINT,
    );

    create_child(
        hwnd,
        state.instance,
        "BUTTON",
        "Launch",
        WS_TABSTOP_VALUE | BS_DEFPUSHBUTTON_VALUE,
        0,
        24,
        550,
        150,
        36,
        ID_LAUNCH,
    );

    create_child(
        hwnd,
        state.instance,
        "BUTTON",
        "Refresh apps",
        WS_TABSTOP_VALUE,
        0,
        184,
        550,
        120,
        36,
        ID_REFRESH,
    );

    create_child(
        hwnd,
        state.instance,
        "BUTTON",
        "Quit",
        WS_TABSTOP_VALUE,
        0,
        566,
        550,
        110,
        36,
        ID_QUIT,
    );

    let cue = wide("Type an application name...");
    SendMessageW(state.edit, EM_SETCUEBANNER, 0, cue.as_ptr() as LPARAM);

    subclass_control(state.edit, edit_window_proc);
    subclass_control(state.list, list_window_proc);
}

unsafe fn subclass_control(hwnd: HWND, replacement: NativeWindowProc) {
    let original = GetWindowLongPtrW(hwnd, GWLP_WNDPROC);
    if original != 0 {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, original);
        SetWindowLongPtrW(hwnd, GWLP_WNDPROC, replacement as isize);
    }
}

unsafe extern "system" fn edit_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_KEYDOWN_MSG {
        let parent = GetParent(hwnd);
        match wparam {
            VK_RETURN_KEY => {
                PostMessageW(
                    parent,
                    WM_COMMAND_MSG,
                    command_word(ID_LAUNCH, BN_CLICKED),
                    0,
                );
                return 0;
            }
            VK_DOWN_KEY => {
                SetFocus(GetDlgItem(parent, ID_RESULTS));
                return 0;
            }
            VK_ESCAPE_KEY => {
                ShowWindow(parent, SW_HIDE_VALUE);
                return 0;
            }
            VK_Q_KEY if control_is_down() => {
                PostMessageW(
                    parent,
                    WM_COMMAND_MSG,
                    command_word(ID_QUIT, BN_CLICKED),
                    0,
                );
                return 0;
            }
            _ => {}
        }
    }

    call_original_control_proc(hwnd, message, wparam, lparam)
}

unsafe extern "system" fn list_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_KEYDOWN_MSG {
        let parent = GetParent(hwnd);
        match wparam {
            VK_RETURN_KEY => {
                PostMessageW(
                    parent,
                    WM_COMMAND_MSG,
                    command_word(ID_LAUNCH, BN_CLICKED),
                    0,
                );
                return 0;
            }
            VK_ESCAPE_KEY => {
                ShowWindow(parent, SW_HIDE_VALUE);
                return 0;
            }
            VK_Q_KEY if control_is_down() => {
                PostMessageW(
                    parent,
                    WM_COMMAND_MSG,
                    command_word(ID_QUIT, BN_CLICKED),
                    0,
                );
                return 0;
            }
            _ => {}
        }
    }

    call_original_control_proc(hwnd, message, wparam, lparam)
}

unsafe fn call_original_control_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let original = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    if original != 0 {
        let procedure: NativeWindowProc = std::mem::transmute(original);
        CallWindowProcW(Some(procedure), hwnd, message, wparam, lparam)
    } else {
        DefWindowProcW(hwnd, message, wparam, lparam)
    }
}

unsafe fn control_is_down() -> bool {
    (GetKeyState(VK_CONTROL_KEY) as u16 & 0x8000) != 0
}

fn command_word(id: i32, notification: u32) -> WPARAM {
    ((notification as usize) << 16) | id as usize
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE_MSG {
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
            create_controls(hwnd, state);
            refresh_results(state);
            0
        }
        WM_COMMAND_MSG => {
            let control_id = (wparam & 0xFFFF) as i32;
            let notification = ((wparam >> 16) & 0xFFFF) as u32;

            match (control_id, notification) {
                (ID_SEARCH, EN_CHANGE) => refresh_results(state),
                (ID_RESULTS, LBN_DBLCLK) | (ID_LAUNCH, BN_CLICKED) => {
                    launch_selected(hwnd, state);
                }
                (ID_RESULTS, LBN_SELCHANGE) => update_selected_status(state),
                (ID_REFRESH, BN_CLICKED) => {
                    state.apps = discover_applications();
                    refresh_results(state);
                }
                (ID_QUIT, BN_CLICKED) => {
                    windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
                }
                _ => {}
            }
            0
        }
        WM_HOTKEY_MSG if wparam == HOTKEY_ID as usize => {
            if IsWindowVisible(hwnd) != 0 {
                ShowWindow(hwnd, SW_HIDE_VALUE);
            } else {
                ShowWindow(hwnd, SW_RESTORE_VALUE);
                SetForegroundWindow(hwnd);
                SetFocus(state.edit);
            }
            0
        }
        WM_CLOSE_MSG => {
            // Closing the window hides LATCH so its global hotkey remains active.
            ShowWindow(hwnd, SW_HIDE_VALUE);
            0
        }
        WM_DESTROY_MSG => {
            if state.hotkey_registered {
                UnregisterHotKey(hwnd, HOTKEY_ID);
            }
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

unsafe fn refresh_results(state: &mut AppState) {
    if state.edit.is_null() || state.list.is_null() {
        return;
    }

    let length = GetWindowTextLengthW(state.edit).max(0) as usize;
    let mut buffer = vec![0u16; length + 1];
    let copied = GetWindowTextW(state.edit, buffer.as_mut_ptr(), buffer.len() as i32).max(0)
        as usize;
    let query = String::from_utf16_lossy(&buffer[..copied]);
    let normalized = query.to_lowercase();
    let terms: Vec<&str> = normalized.split_whitespace().collect();

    let mut matches: Vec<(u8, usize)> = state
        .apps
        .iter()
        .enumerate()
        .filter_map(|(index, app)| {
            let name = app.name.to_lowercase();
            if !terms.iter().all(|term| name.contains(term)) {
                return None;
            }

            let score = if normalized.is_empty() || name == normalized {
                0
            } else if name.starts_with(&normalized) {
                1
            } else if name.contains(&normalized) {
                2
            } else {
                3
            };
            Some((score, index))
        })
        .collect();

    matches.sort_by(|(score_a, index_a), (score_b, index_b)| {
        score_a.cmp(score_b).then_with(|| {
            state.apps[*index_a]
                .name
                .to_lowercase()
                .cmp(&state.apps[*index_b].name.to_lowercase())
        })
    });

    state.filtered = matches.into_iter().map(|(_, index)| index).collect();

    SendMessageW(state.list, LB_RESETCONTENT, 0, 0);
    for &app_index in &state.filtered {
        let label = wide(&state.apps[app_index].name);
        SendMessageW(state.list, LB_ADDSTRING, 0, label.as_ptr() as LPARAM);
    }

    if !state.filtered.is_empty() {
        SendMessageW(state.list, LB_SETCURSEL, 0, 0);
    }

    if state.filtered.is_empty() {
        set_status(state, "No matching applications. Try a different search.");
    } else {
        let message = format!(
            "Showing {} of {} discovered applications.",
            state.filtered.len(),
            state.apps.len()
        );
        set_status(state, &message);
    }
}

unsafe fn update_selected_status(state: &AppState) {
    let selection = SendMessageW(state.list, LB_GETCURSEL, 0, 0);
    if selection < 0 {
        return;
    }

    if let Some(&app_index) = state.filtered.get(selection as usize) {
        let message = format!("Selected: {}", state.apps[app_index].name);
        set_status(state, &message);
    }
}

unsafe fn set_status(state: &AppState, message: &str) {
    if !state.status.is_null() {
        let text = wide(message);
        SetWindowTextW(state.status, text.as_ptr());
    }
}

unsafe fn launch_selected(hwnd: HWND, state: &AppState) {
    let selection = SendMessageW(state.list, LB_GETCURSEL, 0, 0);
    if selection < 0 {
        set_status(state, "Select an application before launching.");
        return;
    }

    let Some(&app_index) = state.filtered.get(selection as usize) else {
        set_status(state, "No application is selected.");
        return;
    };

    let app = &state.apps[app_index];
    let operation = wide("open");
    let target = wide(&app.path.to_string_lossy());
    let result = ShellExecuteW(
        hwnd,
        operation.as_ptr(),
        target.as_ptr(),
        null(),
        null(),
        SW_SHOWNORMAL_VALUE,
    ) as isize;

    if result <= 32 {
        let message = format!("Windows could not launch {}.", app.name);
        let body = wide(&message);
        let title = wide("LATCH — launch failed");
        MessageBoxW(hwnd, body.as_ptr(), title.as_ptr(), 0x00000010);
        set_status(state, "Launch failed. Check that the shortcut or application still exists.");
    } else {
        ShowWindow(hwnd, SW_HIDE_VALUE);
    }
}

fn discover_applications() -> Vec<AppEntry> {
    let mut roots = Vec::new();

    if let Some(appdata) = env::var_os("APPDATA") {
        let root = PathBuf::from(appdata)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs");
        roots.push(root);
    }

    if let Some(program_data) = env::var_os("PROGRAMDATA") {
        let root = PathBuf::from(program_data)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs");
        roots.push(root);
    }

    if let Some(profile) = env::var_os("USERPROFILE") {
        roots.push(PathBuf::from(profile).join("Desktop"));
    }

    if let Some(public) = env::var_os("PUBLIC") {
        roots.push(PathBuf::from(public).join("Desktop"));
    }

    let mut apps = Vec::new();
    let mut seen_paths = HashSet::new();

    for root in roots {
        walk_directory(&root, 0, &mut apps, &mut seen_paths);
        if apps.len() >= MAX_DISCOVERED_APPS {
            break;
        }
    }

    apps.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
    });
    apps
}

fn walk_directory(
    directory: &Path,
    depth: usize,
    apps: &mut Vec<AppEntry>,
    seen_paths: &mut HashSet<String>,
) {
    if depth > MAX_SCAN_DEPTH || apps.len() >= MAX_DISCOVERED_APPS {
        return;
    }

    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };

    for entry in entries {
        if apps.len() >= MAX_DISCOVERED_APPS {
            break;
        }

        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };

        if file_type.is_dir() {
            walk_directory(&path, depth + 1, apps, seen_paths);
            continue;
        }

        if !file_type.is_file() {
            continue;
        }

        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();

        if extension != "lnk" && extension != "exe" && extension != "url" {
            continue;
        }

        let Some(stem) = path.file_stem() else {
            continue;
        };
        let name = stem.to_string_lossy().trim().to_string();
        if name.is_empty() {
            continue;
        }

        let lowered_name = name.to_lowercase();
        if lowered_name.starts_with("uninstall")
            || lowered_name.starts_with("unins")
            || lowered_name.contains("uninstaller")
        {
            continue;
        }

        let key = path.to_string_lossy().to_lowercase();
        if !seen_paths.insert(key) {
            continue;
        }

        apps.push(AppEntry { name, path });
    }
}

