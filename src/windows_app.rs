//! LATCH 0.0.0.3 — a compact Windows command palette.
//!
//! The idle window is a single search field. Typing expands it into a short,
//! ranked list of launchable applications with their real Windows shell icons.
//! Discovery and icon extraction happen off the UI thread via wintheon.

use std::{
    collections::HashSet,
    env,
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
use wintheon::file::{FileEntry, IconSize, Priority};
use wintheon::gather::Gatherer;

const APP_VERSION: &str = "0.0.0.3";

const HOTKEY_ID: i32 = 0x4C41;
const VK_SPACE: u32 = 0x20;
const WM_HOTKEY: u32 = 0x0312;
const MOD_ALT: u32 = 0x0001;
const MOD_CONTROL: u32 = 0x0002;
const MOD_SHIFT: u32 = 0x0004;
const MOD_NOREPEAT: u32 = 0x4000;

const WIN_W: f32 = 680.0;
const WIN_H_COMPACT: f32 = 88.0;
const WIN_H_EXPANDED: f32 = 450.0;
const WIN_TOP_RATIO: f32 = 0.22;

const ICON_PIXELS: usize = 48;
const ICON_DISPLAY: f32 = 34.0;
const ROW_HEIGHT: f32 = 50.0;

const WINDOW_BG: Color32 = Color32::from_rgb(19, 20, 23);
const SEARCH_BG: Color32 = Color32::from_rgb(31, 33, 38);
const ROW_BG: Color32 = Color32::from_rgb(25, 27, 31);
const ROW_HOVER: Color32 = Color32::from_rgb(34, 37, 43);
const ROW_SELECTED: Color32 = Color32::from_rgb(43, 47, 55);
const BORDER: Color32 = Color32::from_rgb(53, 57, 65);
const TEXT: Color32 = Color32::from_rgb(238, 239, 242);
const MUTED: Color32 = Color32::from_rgb(145, 150, 160);
const ACCENT: Color32 = Color32::from_rgb(122, 169, 235);

struct DiscoveredApp {
    name: String,
    launch_path: PathBuf,
    icon_rgba: Option<Vec<u8>>,
}

struct AppEntry {
    name: String,
    launch_path: PathBuf,
    icon_rgba: Option<Vec<u8>>,
    texture: Option<egui::TextureHandle>,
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

    visible: bool,
    request_focus: bool,
    last_compact: bool,
}

impl LatchApp {
    fn new(ctx: egui::Context) -> Self {
        let (hotkey_sender, hotkey_receiver) = mpsc::channel();
        start_hotkey_listener(ctx.clone(), hotkey_sender);

        let (discovery_sender, discovery_receiver) = mpsc::channel();
        start_discovery_worker(discovery_sender);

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

            visible: true,
            request_focus: true,
            last_compact: true,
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
                        self.hide(ctx);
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
                    icon_rgba: app.icon_rgba,
                    texture: None,
                })
                .collect();

            self.discovery_loading = false;
            self.update_filter();
            ctx.request_repaint();
        }
    }

    fn show(&mut self, ctx: &egui::Context) {
        self.visible = true;
        self.query.clear();
        self.last_query.clear();
        self.filtered.clear();
        self.selected = 0;
        self.request_focus = true;
        self.apply_compact_state(ctx);
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    fn hide(&mut self, ctx: &egui::Context) {
        self.visible = false;
        self.query.clear();
        self.last_query.clear();
        self.filtered.clear();
        self.selected = 0;
        self.apply_compact_state(ctx);
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    }

    fn apply_compact_state(&mut self, ctx: &egui::Context) {
        let compact = self.query.trim().is_empty();
        if compact == self.last_compact {
            return;
        }

        self.last_compact = compact;
        let height = if compact {
            WIN_H_COMPACT
        } else {
            WIN_H_EXPANDED
        };

        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(WIN_W, height)));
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
                    } else if name.contains(&query) {
                        2
                    } else if terms.iter().all(|term| name.contains(term)) {
                        3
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
        match shell_open(&path) {
            Ok(()) => self.hide(ctx),
            Err(_) => {}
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
        style.visuals.selection.bg_fill = Color32::from_rgb(57, 73, 96);
        style.visuals.selection.stroke = Stroke::new(1.0, ACCENT);

        style.spacing.item_spacing = Vec2::new(8.0, 5.0);
        style.spacing.button_padding = Vec2::new(8.0, 5.0);

        ctx.set_style_of(egui::Theme::Dark, style);
    }

    fn render_search(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        egui::Frame::new()
            .fill(SEARCH_BG)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(egui::CornerRadius::same(13))
            .inner_margin(egui::Margin::symmetric(15, 9))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (icon_rect, _) =
                        ui.allocate_exact_size(Vec2::new(26.0, 30.0), Sense::hover());
                    draw_search_icon(ui.painter(), icon_rect.center());

                    ui.add_space(7.0);

                    let search = egui::TextEdit::singleline(&mut self.query)
                        .frame(false)
                        .margin(egui::Margin::ZERO)
                        .font(FontId::proportional(18.0))
                        .hint_text(RichText::new("Start typing…").color(MUTED))
                        .desired_width(f32::INFINITY);

                    let response = ui.add_sized(
                        Vec2::new(ui.available_width() - 115.0, 34.0),
                        search,
                    );

                    if self.request_focus {
                        response.request_focus();
                        self.request_focus = false;
                    }

                    if response.changed() || self.query != self.last_query {
                        self.update_filter();
                        self.apply_compact_state(ctx);
                    }

                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(7.0);

                    ui.label(
                        RichText::new(self.hotkey_label.to_uppercase())
                            .size(9.0)
                            .color(MUTED),
                    );
                });
            });
    }

    fn render_results(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) -> Option<usize> {
        let mut launch_after_list = None;

        ui.add_space(8.0);

        egui::ScrollArea::vertical()
            .id_salt("latch-command-results")
            .auto_shrink([false, false])
            .max_height(318.0)
            .show(ui, |ui| {
                if self.discovery_loading {
                    ui.add_space(22.0);
                    ui.label(RichText::new("Indexing applications…").size(13.0).color(MUTED));
                    return;
                }

                if self.filtered.is_empty() {
                    ui.add_space(22.0);
                    ui.label(RichText::new("No matching applications").size(13.0).color(MUTED));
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
                        egui::CornerRadius::same(8),
                        fill,
                    );

                    if selected {
                        let marker = egui::Rect::from_min_size(
                            rect.min + Vec2::new(0.0, 10.0),
                            Vec2::new(2.0, ROW_HEIGHT - 20.0),
                        );
                        ui.painter().rect_filled(
                            marker,
                            egui::CornerRadius::same(1),
                            ACCENT,
                        );
                    }

                    // Load the already-extracted Windows icon into egui only
                    // when the result row is actually being displayed.
                    if self.apps[app_index].texture.is_none() {
                        if let Some(pixels) = self.apps[app_index].icon_rgba.as_ref() {
                            if pixels.len() == ICON_PIXELS * ICON_PIXELS * 4 {
                                let image = egui::ColorImage::from_rgba_unmultiplied(
                                    [ICON_PIXELS, ICON_PIXELS],
                                    pixels,
                                );
                                self.apps[app_index].texture = Some(ctx.load_texture(
                                    format!("latch-app-icon-{app_index}"),
                                    image,
                                    egui::TextureOptions::LINEAR,
                                ));
                            }
                        }
                    }

                    let icon_rect = egui::Rect::from_min_size(
                        rect.min + Vec2::new(12.0, (ROW_HEIGHT - ICON_DISPLAY) / 2.0),
                        Vec2::splat(ICON_DISPLAY),
                    );

                    if let Some(texture) = self.apps[app_index].texture.as_ref() {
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
                        rect.min + Vec2::new(58.0, ROW_HEIGHT / 2.0),
                        Align2::LEFT_CENTER,
                        name,
                        FontId::proportional(14.5),
                        if selected { Color32::WHITE } else { TEXT },
                    );

                    if selected {
                        ui.painter().text(
                            rect.right_top() + Vec2::new(-18.0, ROW_HEIGHT / 2.0),
                            Align2::RIGHT_CENTER,
                            "↵",
                            FontId::proportional(15.0),
                            MUTED,
                        );
                    }

                    if response.clicked() {
                        self.selected = position;
                    }

                    if response.double_clicked() {
                        launch_after_list = Some(position);
                    }

                    ui.add_space(2.0);
                }
            });

        launch_after_list
    }

    fn render_footer(&self, ui: &mut egui::Ui) {
        ui.add_space(5.0);
        ui.horizontal(|ui| {
            footer_hint(ui, "↑ ↓", "Navigate");
            footer_hint(ui, "↵", "Open");
            footer_hint(ui, "ESC", "Close");
            ui.with_layout(
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    if !self.discovery_loading {
                        ui.label(
                            RichText::new(format!("{} apps", self.apps.len()))
                                .size(9.0)
                                .color(MUTED),
                        );
                    }
                },
            );
        });
    }
}

impl eframe::App for LatchApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.process_background_events(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.process_background_events(&ctx);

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
            self.hide(&ctx);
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
                    .corner_radius(egui::CornerRadius::same(14))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        self.render_search(ui, &ctx);

                        if !self.query.trim().is_empty() {
                            if let Some(position) = self.render_results(ui, &ctx) {
                                self.selected = position;
                                self.launch_selected(&ctx);
                            }
                            self.render_footer(ui);
                        }
                    });
            });

        // The search widget may have changed the query during this frame.
        self.apply_compact_state(&ctx);

        if enter && !self.filtered.is_empty() {
            self.launch_selected(&ctx);
        }

        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
}

fn footer_hint(ui: &mut egui::Ui, key: &str, description: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).size(9.0).strong().color(ACCENT));
        ui.label(RichText::new(description).size(9.0).color(MUTED));
    });
    ui.add_space(10.0);
}

fn draw_search_icon(painter: &egui::Painter, center: egui::Pos2) {
    painter.circle_stroke(
        center + Vec2::new(-2.0, -2.0),
        7.0,
        Stroke::new(1.8, MUTED),
    );
    painter.line_segment(
        [center + Vec2::new(3.0, 3.0), center + Vec2::new(9.0, 9.0)],
        Stroke::new(1.8, MUTED),
    );
}

fn draw_generic_app_icon(painter: &egui::Painter, rect: egui::Rect) {
    painter.rect_filled(
        rect,
        egui::CornerRadius::same(7),
        Color32::from_rgb(39, 42, 48),
    );

    let inner = rect.shrink(9.0);
    painter.rect_stroke(
        inner,
        egui::CornerRadius::same(2),
        Stroke::new(1.2, MUTED),
        egui::StrokeKind::Inside,
    );

    painter.line_segment(
        [
            inner.left_top() + Vec2::new(0.0, 5.0),
            inner.right_top() + Vec2::new(0.0, 5.0),
        ],
        Stroke::new(1.0, MUTED),
    );
}

fn launcher_position() -> egui::Pos2 {
    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) as f32 };
    let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) as f32 };

    egui::Pos2::new(
        ((screen_w - WIN_W) / 2.0).max(0.0),
        (screen_h * WIN_TOP_RATIO).max(100.0),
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
        let name = entry.display_name().trim().to_owned();
        if name.is_empty() {
            continue;
        }

        let key = name.to_lowercase();
        if !seen_names.insert(key) {
            continue;
        }

        // A shortcut should be handed back to the Windows shell as a
        // shortcut, not replaced by the resolved EXE path.
        let launch_path = entry
            .link_path()
            .unwrap_or_else(|| entry.path())
            .to_path_buf();

        // Shell icon extraction is deliberately performed on this worker,
        // never during the UI frame.
        let icon_rgba = entry
            .icon()
            .ok()
            .and_then(|icon| icon.extract_icon_at(IconSize::ExtraLarge));

        apps.push(DiscoveredApp {
            name,
            launch_path,
            icon_rgba,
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
    let target: Vec<u16> = path
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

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
            .with_max_inner_size([WIN_W, WIN_H_EXPANDED])
            .with_position(launcher_position())
            .with_decorations(false)
            .with_resizable(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false),
        ..Default::default()
    };

    if let Err(error) = eframe::run_native(
        &format!("LATCH {APP_VERSION}"),
        options,
        Box::new(|_creation_context| Ok(Box::new(LatchApp::new(_creation_context.egui_ctx.clone())))),
    ) {
        eprintln!("LATCH could not start: {error}");
    }
}
