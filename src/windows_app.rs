//! LATCH 0.0.0.4 — a focused, minimal Windows command palette.
//!
//! Discovery only collects launchable entries. Shell icons are extracted
//! asynchronously and only for visible search results, keeping startup and
//! steady-state memory use down. The palette minimizes when it loses focus
//! and remains available from the taskbar and global hotkey.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    ptr::null_mut,
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use eframe::egui::{self, Align2, Color32, FontId, Key, RichText, Sense, Stroke, Vec2};
use windows_sys::Win32::{
    Foundation::WPARAM,
    UI::{
        Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey},
        WindowsAndMessaging::{
            DispatchMessageW, GetMessageW, GetSystemMetrics, MSG, TranslateMessage,
            SM_CXSCREEN, SM_CYSCREEN,
        },
    },
};
use wintheon::file::{FileEntry, FileIcon, IconSize, Priority};
use wintheon::gather::Gatherer;

const APP_VERSION: &str = "0.0.0.4";

const HOTKEY_ID: i32 = 0x4C41;
const VK_SPACE: u32 = 0x20;
const WM_HOTKEY: u32 = 0x0312;
const MOD_ALT: u32 = 0x0001;
const MOD_CONTROL: u32 = 0x0002;
const MOD_SHIFT: u32 = 0x0004;
const MOD_NOREPEAT: u32 = 0x4000;

const WIN_W: f32 = 620.0;
const WIN_H_COMPACT: f32 = 76.0;
const WIN_H_MAX: f32 = 390.0;
const WIN_TOP_RATIO: f32 = 0.16;

const ICON_PIXELS: usize = 32;
const ICON_DISPLAY: f32 = 30.0;
const ROW_HEIGHT: f32 = 43.0;
const ROW_GAP: f32 = 2.0;
const MAX_VISIBLE_RESULTS: usize = 6;
const FOOTER_HEIGHT: f32 = 25.0;

const WINDOW_BG: Color32 = Color32::from_rgb(19, 20, 23);
const SEARCH_BG: Color32 = Color32::from_rgb(31, 33, 38);
const ROW_HOVER: Color32 = Color32::from_rgb(31, 34, 40);
const ROW_SELECTED: Color32 = Color32::from_rgb(39, 43, 51);
const BORDER: Color32 = Color32::from_rgb(48, 51, 58);
const TEXT: Color32 = Color32::from_rgb(235, 237, 240);
const MUTED: Color32 = Color32::from_rgb(139, 145, 155);
const ACCENT: Color32 = Color32::from_rgb(132, 173, 231);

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
    texture: Option<egui::TextureHandle>,
}

struct IconRequest {
    app_index: usize,
    icon: FileIcon,
}

struct IconResult {
    app_index: usize,
    pixels: Option<Vec<u8>>,
}

enum HotkeyEvent {
    Registered(String),
    Unavailable(String),
    Pressed,
}

struct LatchApp {
    query: String,
    apps: Vec<AppEntry>,
    filtered: Vec<usize>,
    selected: usize,
    last_query: String,

    hotkey_label: String,
    hotkey_receiver: Receiver<HotkeyEvent>,
    discovery_receiver: Receiver<Vec<DiscoveredApp>>,
    discovery_loading: bool,

    icon_request_sender: Sender<IconRequest>,
    icon_result_receiver: Receiver<IconResult>,

    visible: bool,
    focus_watch_armed: bool,
    request_focus: bool,
    last_height: f32,
    launch_after_frame: bool,
}

impl LatchApp {
    fn new(ctx: egui::Context) -> Self {
        let (hotkey_sender, hotkey_receiver) = mpsc::channel();
        start_hotkey_listener(ctx.clone(), hotkey_sender);

        let (discovery_sender, discovery_receiver) = mpsc::channel();
        start_discovery_worker(discovery_sender);

        let (icon_request_sender, icon_request_receiver) = mpsc::channel();
        let (icon_result_sender, icon_result_receiver) = mpsc::channel();
        start_icon_worker(icon_request_receiver, icon_result_sender);

        Self {
            query: String::new(),
            apps: Vec::new(),
            filtered: Vec::new(),
            selected: 0,
            last_query: String::new(),

            hotkey_label: "Registering shortcut…".to_owned(),
            hotkey_receiver,
            discovery_receiver,
            discovery_loading: true,

            icon_request_sender,
            icon_result_receiver,

            visible: true,
            focus_watch_armed: false,
            request_focus: true,
            last_height: WIN_H_COMPACT,
            launch_after_frame: false,
        }
    }

    fn process_background_events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.hotkey_receiver.try_recv() {
            match event {
                HotkeyEvent::Registered(label) => {
                    self.hotkey_label = label;
                }
                HotkeyEvent::Unavailable(reason) => {
                    self.hotkey_label = reason;
                }
                HotkeyEvent::Pressed => {
                    if self.visible {
                        self.minimize(ctx);
                    } else {
                        self.show(ctx);
                    }
                }
            }
        }

        if let Ok(discovered) = self.discovery_receiver.try_recv() {
            self.apps = discovered
                .into_iter()
                .map(|app| AppEntry {
                    name: app.name,
                    launch_path: app.launch_path,
                    icon: app.icon,
                    icon_requested: false,
                    texture: None,
                })
                .collect();

            self.discovery_loading = false;
            self.update_filter();
            self.apply_window_height(ctx);
            ctx.request_repaint();
        }

        while let Ok(result) = self.icon_result_receiver.try_recv() {
            let Some(app) = self.apps.get_mut(result.app_index) else {
                continue;
            };

            if let Some(pixels) = result.pixels {
                if pixels.len() == ICON_PIXELS * ICON_PIXELS * 4 {
                    let image = egui::ColorImage::from_rgba_unmultiplied(
                        [ICON_PIXELS, ICON_PIXELS],
                        &pixels,
                    );
                    app.texture = Some(ctx.load_texture(
                        format!("latch-app-icon-{}", result.app_index),
                        image,
                        egui::TextureOptions::LINEAR,
                    ));
                }
            }

            ctx.request_repaint();
        }
    }

    fn show(&mut self, ctx: &egui::Context) {
        self.visible = true;
        self.focus_watch_armed = false;
        self.query.clear();
        self.last_query.clear();
        self.filtered.clear();
        self.selected = 0;
        self.request_focus = true;
        self.apply_window_height(ctx);

        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    fn minimize(&mut self, ctx: &egui::Context) {
        self.visible = false;
        self.focus_watch_armed = false;
        self.query.clear();
        self.last_query.clear();
        self.filtered.clear();
        self.selected = 0;
        self.apply_window_height(ctx);

        // Minimize rather than hide: the taskbar button remains available,
        // so LATCH can be restored or closed without Task Manager.
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
    }

    fn apply_window_height(&mut self, ctx: &egui::Context) {
        let height = if self.query.trim().is_empty() {
            WIN_H_COMPACT
        } else {
            let rows = if self.discovery_loading {
                1
            } else {
                self.filtered.len().clamp(1, MAX_VISIBLE_RESULTS)
            };

            (WIN_H_COMPACT
                + rows as f32 * (ROW_HEIGHT + ROW_GAP)
                + FOOTER_HEIGHT)
                .min(WIN_H_MAX)
        };

        if (height - self.last_height).abs() > 1.0 {
            self.last_height = height;
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(WIN_W, height)));
        }
    }

    fn update_filter(&mut self) {
        let query = self.query.trim().to_lowercase();
        self.filtered.clear();

        if !query.is_empty() {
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
                        .split(|character: char| !character.is_alphanumeric())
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
        }

        self.selected = 0;
        self.last_query.clone_from(&self.query);
    }

    fn launch_selected(&mut self, ctx: &egui::Context) {
        let Some(&app_index) = self.filtered.get(self.selected) else {
            return;
        };

        let path = self.apps[app_index].launch_path.clone();
        if shell_open(&path).is_ok() {
            self.minimize(ctx);
        }
    }

    fn request_visible_icon(&mut self, app_index: usize) {
        let Some(app) = self.apps.get_mut(app_index) else {
            return;
        };

        if app.icon_requested || app.texture.is_some() {
            return;
        }

        let Some(icon) = app.icon.clone() else {
            app.icon_requested = true;
            return;
        };

        app.icon_requested = true;
        if self
            .icon_request_sender
            .send(IconRequest { app_index, icon })
            .is_err()
        {
            if let Some(app) = self.apps.get_mut(app_index) {
                app.icon_requested = false;
            }
        }
    }

    fn apply_theme(ctx: &egui::Context) {
        ctx.set_theme(egui::Theme::Dark);
        let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();

        style.visuals = egui::Visuals::dark();
        style.visuals.panel_fill = Color32::TRANSPARENT;
        style.visuals.window_fill = WINDOW_BG;
        style.visuals.extreme_bg_color = WINDOW_BG;
        style.visuals.override_text_color = Some(TEXT);
        style.visuals.selection.bg_fill = ROW_SELECTED;
        style.visuals.selection.stroke = Stroke::new(1.0, ACCENT);

        style.spacing.item_spacing = Vec2::new(6.0, 4.0);
        style.spacing.button_padding = Vec2::new(6.0, 4.0);

        ctx.set_style_of(egui::Theme::Dark, style);
    }

    fn render_search(&mut self, ui: &mut egui::Ui) {
        egui::Frame::new()
            .fill(SEARCH_BG)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(egui::CornerRadius::same(12))
            .inner_margin(egui::Margin::symmetric(14, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (icon_rect, _) =
                        ui.allocate_exact_size(Vec2::new(24.0, 30.0), Sense::hover());
                    draw_search_icon(ui.painter(), icon_rect.center());

                    ui.add_space(8.0);

                    let search = egui::TextEdit::singleline(&mut self.query)
                        .frame(egui::Frame::NONE)
                        .margin(egui::Margin::ZERO)
                        .font(FontId::proportional(17.0))
                        .hint_text(RichText::new("Search apps…").color(MUTED))
                        .desired_width(f32::INFINITY);

                    let response = ui.add_sized(
                        Vec2::new(ui.available_width() - 24.0, 32.0),
                        search,
                    );

                    if self.request_focus {
                        response.request_focus();
                        self.request_focus = false;
                    }

                    if response.changed() || self.query != self.last_query {
                        self.update_filter();
                    }

                    ui.add_space(4.0);

                    let close_response = ui.add_sized(
                        Vec2::new(20.0, 28.0),
                        egui::Button::new(RichText::new("x").size(12.0).color(MUTED))
                            .frame(egui::Frame::NONE),
                    );
                    if close_response.clicked() {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    close_response.on_hover_text("Exit LATCH");
                });
            });
    }

    fn render_results(&mut self, ui: &mut egui::Ui) {
        ui.add_space(5.0);

        egui::ScrollArea::vertical()
            .id_salt("latch-command-results")
            .auto_shrink([false, false])
            .max_height(MAX_VISIBLE_RESULTS as f32 * (ROW_HEIGHT + ROW_GAP) + 4.0)
            .show(ui, |ui| {
                if self.discovery_loading {
                    ui.add_space(8.0);
                    ui.label(RichText::new("Searching applications…").size(12.5).color(MUTED));
                    return;
                }

                if self.filtered.is_empty() {
                    ui.add_space(8.0);
                    ui.label(RichText::new("No matching applications").size(12.5).color(MUTED));
                    return;
                }

                for position in 0..self.filtered.len() {
                    let app_index = self.filtered[position];
                    let selected = self.selected == position;
                    let width = ui.available_width();

                    let (rect, response) = ui.allocate_exact_size(
                        Vec2::new(width, ROW_HEIGHT),
                        Sense::click(),
                    );

                    let fill = if selected {
                        ROW_SELECTED
                    } else if response.hovered() {
                        ROW_HOVER
                    } else {
                        Color32::TRANSPARENT
                    };

                    ui.painter().rect_filled(
                        rect,
                        egui::CornerRadius::same(7),
                        fill,
                    );

                    if selected {
                        let marker = egui::Rect::from_min_size(
                            rect.min + Vec2::new(0.0, 9.0),
                            Vec2::new(2.0, ROW_HEIGHT - 18.0),
                        );
                        ui.painter().rect_filled(
                            marker,
                            egui::CornerRadius::same(1),
                            ACCENT,
                        );
                    }

                    if ui.is_rect_visible(rect) {
                        self.request_visible_icon(app_index);
                    }

                    let texture = self.apps[app_index].texture.clone();
                    let icon_rect = egui::Rect::from_min_size(
                        rect.min + Vec2::new(10.0, (ROW_HEIGHT - ICON_DISPLAY) / 2.0),
                        Vec2::splat(ICON_DISPLAY),
                    );

                    if let Some(texture) = texture {
                        ui.painter().image(
                            texture.id(),
                            icon_rect,
                            egui::Rect::from_min_max(
                                egui::Pos2::ZERO,
                                egui::Pos2::new(1.0, 1.0),
                            ),
                            Color32::WHITE,
                        );
                    } else {
                        draw_generic_app_icon(ui.painter(), icon_rect);
                    }

                    let name = self.apps[app_index].name.clone();
                    ui.painter().text(
                        rect.min + Vec2::new(54.0, ROW_HEIGHT / 2.0),
                        Align2::LEFT_CENTER,
                        name,
                        FontId::proportional(14.0),
                        if selected { Color32::WHITE } else { TEXT },
                    );

                    if response.clicked() {
                        self.selected = position;
                    }

                    if response.double_clicked() {
                        self.selected = position;
                        self.launch_after_frame = true;
                    }

                    ui.add_space(ROW_GAP);
                }
            });
    }

    fn render_footer(&self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            footer_hint(ui, "UP/DOWN", "Navigate");
            footer_hint(ui, "ENTER", "Open");
            footer_hint(ui, "ESC", "Hide");

            ui.with_layout(
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    ui.label(
                        RichText::new(&self.hotkey_label)
                            .size(9.0)
                            .color(MUTED),
                    );
                },
            );
        });
    }
}

impl eframe::App for LatchApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.process_background_events(ctx);

        if self.visible {
            let focused = ctx.input(|input| input.focused);
            if focused {
                self.focus_watch_armed = true;
            } else if self.focus_watch_armed {
                self.minimize(ctx);
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.process_background_events(&ctx);

        let focused = ctx.input(|input| input.focused);
        if !self.visible && focused {
            // Clicking the taskbar item restores the palette too.
            self.visible = true;
            self.focus_watch_armed = true;
            self.request_focus = true;
        } else if self.visible && focused {
            self.focus_watch_armed = true;
        } else if self.visible && !focused && self.focus_watch_armed {
            self.minimize(&ctx);
            return;
        }

        let (down, up, enter, escape, ctrl_q) = ctx.input_mut(|input| {
            (
                input.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
                input.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
                input.consume_key(egui::Modifiers::NONE, Key::Enter),
                input.consume_key(egui::Modifiers::NONE, Key::Escape),
                input.modifiers.ctrl && input.key_pressed(Key::Q),
            )
        });

        if escape {
            self.minimize(&ctx);
            return;
        }

        if ctrl_q {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        if !self.filtered.is_empty() {
            if down {
                self.selected = (self.selected + 1).min(self.filtered.len() - 1);
            }
            if up {
                self.selected = self.selected.saturating_sub(1);
            }
            self.selected = self.selected.min(self.filtered.len().saturating_sub(1));
        } else {
            self.selected = 0;
        }

        Self::apply_theme(&ctx);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ui, |ui| {
                egui::Frame::new()
                    .fill(WINDOW_BG)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::same(9))
                    .show(ui, |ui| {
                        self.render_search(ui);

                        if !self.query.trim().is_empty() {
                            self.render_results(ui);
                            self.render_footer(ui);
                        }
                    });
            });

        self.apply_window_height(&ctx);

        if enter && !self.filtered.is_empty() {
            self.launch_selected(&ctx);
        }

        if self.launch_after_frame {
            self.launch_after_frame = false;
            self.launch_selected(&ctx);
        }

        ctx.request_repaint_after(std::time::Duration::from_millis(120));
    }
}

fn footer_hint(ui: &mut egui::Ui, key: &str, description: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).size(8.5).strong().color(ACCENT));
        ui.label(RichText::new(description).size(8.5).color(MUTED));
    });
    ui.add_space(8.0);
}

fn draw_search_icon(painter: &egui::Painter, center: egui::Pos2) {
    painter.circle_stroke(
        center + Vec2::new(-2.0, -2.0),
        6.5,
        Stroke::new(1.7, MUTED),
    );
    painter.line_segment(
        [center + Vec2::new(3.0, 3.0), center + Vec2::new(8.0, 8.0)],
        Stroke::new(1.7, MUTED),
    );
}

fn draw_generic_app_icon(painter: &egui::Painter, rect: egui::Rect) {
    painter.rect_filled(
        rect,
        egui::CornerRadius::same(7),
        Color32::from_rgb(43, 46, 52),
    );
    painter.rect_stroke(
        rect.shrink(8.0),
        egui::CornerRadius::same(3),
        Stroke::new(1.0, MUTED),
        egui::StrokeKind::Inside,
    );
}

fn launcher_position() -> egui::Pos2 {
    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) as f32 };
    let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) as f32 };

    egui::Pos2::new(
        ((screen_w - WIN_W) / 2.0).max(0.0),
        (screen_h * WIN_TOP_RATIO).max(80.0),
    )
}

fn start_discovery_worker(sender: Sender<Vec<DiscoveredApp>>) {
    let _ = thread::Builder::new()
        .name("latch-app-discovery".to_owned())
        .spawn(move || {
            let apps = discover_applications();
            let _ = sender.send(apps);
        });
}

fn start_icon_worker(receiver: Receiver<IconRequest>, sender: Sender<IconResult>) {
    let _ = thread::Builder::new()
        .name("latch-icon-extraction".to_owned())
        .spawn(move || {
            while let Ok(request) = receiver.recv() {
                let pixels = request.icon.extract_icon_at(IconSize::Large);
                let _ = sender.send(IconResult {
                    app_index: request.app_index,
                    pixels,
                });
            }
        });
}

fn discover_applications() -> Vec<DiscoveredApp> {
    let gatherer = Gatherer::new()
        .with_desktop(Priority(1.0))
        .with_start_menu(Priority(1.5))
        .with_windows_apps(Priority(2.0));

    let mut apps = Vec::new();
    let mut seen_names = HashSet::new();

    for result in gatherer.scan() {
        let Ok(weighted) = result else {
            continue;
        };

        let entry = &weighted.entry;

        // Desktop scanning also sees ZIPs, documents, and other files.
        // Keep only resolved shortcuts / app aliases and runnable files.
        if entry.link_path().is_none() && !entry.is_executable() {
            continue;
        }

        let name = entry.display_name().trim().to_owned();
        if name.is_empty() {
            continue;
        }

        let key = name.to_lowercase();
        if !seen_names.insert(key) {
            continue;
        }

        let launch_path = entry
            .link_path()
            .unwrap_or_else(|| entry.path())
            .to_path_buf();

        // FileIcon creation stores source/target paths only. Actual shell
        // icon extraction is deferred until a result is visible.
        let icon = entry.icon().ok();

        apps.push(DiscoveredApp {
            name,
            launch_path,
            icon,
        });
    }

    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

fn start_hotkey_listener(ctx: egui::Context, sender: Sender<HotkeyEvent>) {
    let _ = thread::Builder::new()
        .name("latch-global-hotkey".to_owned())
        .spawn(move || unsafe {
            let candidates = [
                (MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, "Ctrl + Alt + Space"),
                (MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, "Ctrl + Shift + Space"),
                (MOD_ALT | MOD_SHIFT | MOD_NOREPEAT, "Alt + Shift + Space"),
            ];

            let mut registered = None;
            let mut last_error = 0u32;

            for (modifiers, label) in candidates {
                if RegisterHotKey(null_mut(), HOTKEY_ID, modifiers, VK_SPACE) != 0 {
                    registered = Some(label);
                    break;
                }
                last_error = windows_sys::Win32::Foundation::GetLastError();
            }

            if let Some(label) = registered {
                let _ = sender.send(HotkeyEvent::Registered(label.to_owned()));
            } else {
                let _ = sender.send(HotkeyEvent::Unavailable(format!(
                    "Global shortcut unavailable ({last_error})"
                )));
                ctx.request_repaint();
                return;
            }

            ctx.request_repaint();

            let mut message: MSG = std::mem::zeroed();
            loop {
                let result = GetMessageW(&mut message, null_mut(), 0, 0);
                if result <= 0 {
                    break;
                }

                if message.message == WM_HOTKEY && message.wParam == HOTKEY_ID as WPARAM {
                    let _ = sender.send(HotkeyEvent::Pressed);
                    ctx.request_repaint();
                } else {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }

            UnregisterHotKey(null_mut(), HOTKEY_ID);
        });
}

fn shell_open(path: &Path) -> Result<(), isize> {
    let operation: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
    let target = path
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect::<Vec<u16>>();

    unsafe {
        let result = windows_sys::Win32::UI::Shell::ShellExecuteW(
            null_mut(),
            operation.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        ) as isize;

        if result > 32 {
            Ok(())
        } else {
            Err(result)
        }
    }
}

pub fn run() {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(format!("LATCH {APP_VERSION}"))
            .with_inner_size([WIN_W, WIN_H_COMPACT])
            .with_min_inner_size([WIN_W, WIN_H_COMPACT])
            .with_max_inner_size([WIN_W, WIN_H_MAX])
            .with_position(launcher_position())
            .with_decorations(false)
            .with_resizable(false)
            .with_transparent(true)
            .with_taskbar(true),
        ..Default::default()
    };

    if let Err(error) = eframe::run_native(
        &format!("LATCH {APP_VERSION}"),
        options,
        Box::new(|creation_context| {
            Ok(Box::new(LatchApp::new(creation_context.egui_ctx.clone())))
        }),
    ) {
        eprintln!("LATCH could not start: {error}");
    }
}
