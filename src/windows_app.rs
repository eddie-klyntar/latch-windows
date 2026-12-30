//! LATCH 0.0.0.2 — compact, custom-drawn Windows command launcher.
//!
//! The UI is rendered by egui/eframe. Windows-specific integration stays native:
//! Start Menu/Desktop discovery, ShellExecute launching, and a registered global
//! hotkey on a dedicated Win32 message thread.

use std::{
    collections::HashMap,
    env,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use eframe::egui::{
    self, Align2, Color32, FontId, Key, RichText, Sense, Stroke, Vec2,
};
use windows_sys::Win32::{
    Foundation::WPARAM,
    UI::{
        Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey},
        Shell::ShellExecuteW,
        WindowsAndMessaging::{DispatchMessageW, GetMessageW, MSG, TranslateMessage},
    },
};

const APP_VERSION: &str = "0.0.0.2";
const HOTKEY_ID: i32 = 0x4C41;
const VK_SPACE: u32 = 0x20;
const WM_HOTKEY: u32 = 0x0312;
const MOD_ALT: u32 = 0x0001;
const MOD_CONTROL: u32 = 0x0002;
const MOD_SHIFT: u32 = 0x0004;
const MOD_NOREPEAT: u32 = 0x4000;

const MAX_DISCOVERED_APPS: usize = 1600;
const MAX_SCAN_DEPTH: usize = 9;

const BG: Color32 = Color32::from_rgb(18, 20, 25);
const SURFACE: Color32 = Color32::from_rgb(27, 30, 37);
const SURFACE_RAISED: Color32 = Color32::from_rgb(35, 39, 48);
const SURFACE_SELECTED: Color32 = Color32::from_rgb(43, 54, 72);
const BORDER: Color32 = Color32::from_rgb(48, 53, 64);
const TEXT: Color32 = Color32::from_rgb(239, 241, 245);
const MUTED: Color32 = Color32::from_rgb(145, 153, 166);
const ACCENT: Color32 = Color32::from_rgb(104, 169, 255);
const ACCENT_DARK: Color32 = Color32::from_rgb(35, 67, 108);
const SUCCESS: Color32 = Color32::from_rgb(125, 205, 155);
const WARNING: Color32 = Color32::from_rgb(232, 184, 105);

#[derive(Clone)]
struct AppEntry {
    name: String,
    path: PathBuf,
}

enum HotkeyEvent {
    Registered(String),
    Unavailable(String),
    Pressed,
}

struct LatchApp {
    query: String,
    apps: Vec<AppEntry>,
    selected: usize,
    status: String,
    hotkey_label: String,
    hotkey_receiver: Receiver<HotkeyEvent>,
    focus_search: bool,
    last_query: String,
    filtered: Vec<usize>,
}

impl LatchApp {
    fn new(ctx: egui::Context) -> Self {
        let apps = discover_applications();
        let (sender, receiver) = mpsc::channel();
        start_hotkey_listener(ctx, sender);

        let mut app = Self {
            query: String::new(),
            apps,
            selected: 0,
            status: String::new(),
            hotkey_label: "Registering shortcut…".to_owned(),
            hotkey_receiver: receiver,
            focus_search: true,
            last_query: String::new(),
            filtered: Vec::new(),
        };
        app.update_filter();
        app.set_loaded_status();
        app
    }

    fn set_loaded_status(&mut self) {
        self.status = format!("{} applications ready", self.apps.len());
    }

    fn update_filter(&mut self) {
        let normalized = self.query.trim().to_lowercase();
        let terms: Vec<&str> = normalized.split_whitespace().collect();

        let mut matches: Vec<(u8, usize)> = self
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
                self.apps[*index_a]
                    .name
                    .to_lowercase()
                    .cmp(&self.apps[*index_b].name.to_lowercase())
            })
        });

        self.filtered = matches
            .into_iter()
            .map(|(_, index)| index)
            .collect();

        if self.filtered.is_empty() {
            self.selected = 0;
        } else {
            self.selected = self.selected.min(self.filtered.len() - 1);
        }

        self.last_query.clone_from(&self.query);
    }

    fn refresh(&mut self) {
        self.apps = discover_applications();
        self.update_filter();
        self.status = format!("Refreshed · {} unique applications found", self.apps.len());
    }

    fn launch_selected(&mut self, ctx: &egui::Context) {
        let Some(&app_index) = self.filtered.get(self.selected) else {
            self.status = "No matching application to launch".to_owned();
            return;
        };

        let app = &self.apps[app_index];
        match shell_open(&app.path) {
            Ok(()) => {
                self.status = format!("Launched {}", app.name);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
            Err(code) => {
                self.status = format!("Windows could not launch {} (ShellExecute: {})", app.name, code);
            }
        }
    }

    fn process_hotkey_events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.hotkey_receiver.try_recv() {
            match event {
                HotkeyEvent::Registered(label) => {
                    self.hotkey_label = label.clone();
                    self.status = format!("Global shortcut active: {label}");
                }
                HotkeyEvent::Unavailable(reason) => {
                    self.hotkey_label = "Shortcut unavailable".to_owned();
                    self.status = reason;
                }
                HotkeyEvent::Pressed => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    self.focus_search = true;
                }
            }
        }
    }

    fn apply_theme(ctx: &egui::Context) {
        ctx.set_theme(egui::Theme::Dark);
        let mut style = (*ctx.style_of(egui::Theme::Dark)).clone();
        let visuals = &mut style.visuals;

        *visuals = egui::Visuals::dark();
        visuals.panel_fill = BG;
        visuals.window_fill = SURFACE;
        visuals.extreme_bg_color = Color32::from_rgb(13, 15, 19);
        visuals.faint_bg_color = SURFACE;
        visuals.override_text_color = Some(TEXT);
        visuals.selection.bg_fill = ACCENT_DARK;
        visuals.selection.stroke = Stroke::new(1.0, ACCENT);

        visuals.widgets.noninteractive.bg_fill = BG;
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, MUTED);
        visuals.widgets.inactive.bg_fill = SURFACE;
        visuals.widgets.inactive.weak_bg_fill = SURFACE;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
        visuals.widgets.hovered.bg_fill = SURFACE_RAISED;
        visuals.widgets.hovered.weak_bg_fill = SURFACE_RAISED;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT);
        visuals.widgets.active.bg_fill = ACCENT_DARK;
        visuals.widgets.active.weak_bg_fill = ACCENT_DARK;
        visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0, TEXT);

        style.spacing.item_spacing = Vec2::new(10.0, 8.0);
        style.spacing.button_padding = Vec2::new(13.0, 8.0);
        ctx.set_style_of(egui::Theme::Dark, style);
    }
}

impl eframe::App for LatchApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // eframe invokes logic while the viewport is hidden as well, allowing
        // the global hotkey to restore the launcher from its hidden state.
        self.process_hotkey_events(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.process_hotkey_events(&ctx);

        let (enter, down, up, escape, ctrl_q) = ctx.input(|input| {
            (
                input.key_pressed(Key::Enter),
                input.key_pressed(Key::ArrowDown),
                input.key_pressed(Key::ArrowUp),
                input.key_pressed(Key::Escape),
                input.modifiers.ctrl && input.key_pressed(Key::Q),
            )
        });

        if ctrl_q {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        if escape {
            if !self.query.is_empty() {
                self.query.clear();
                self.update_filter();
                self.focus_search = true;
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
        }

        if down && !self.filtered.is_empty() {
            self.selected = (self.selected + 1).min(self.filtered.len() - 1);
        }
        if up && !self.filtered.is_empty() {
            self.selected = self.selected.saturating_sub(1);
        }
        if enter {
            self.launch_selected(&ctx);
        }

        if self.query != self.last_query {
            self.update_filter();
        }

        Self::apply_theme(&ctx);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(BG)
                    .inner_margin(egui::Margin::same(22)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("◈")
                            .size(29.0)
                            .color(ACCENT)
                            .strong(),
                    );

                    ui.vertical(|ui| {
                        ui.label(RichText::new("LATCH").size(22.0).strong().color(TEXT));
                        ui.label(
                            RichText::new("COMMAND EVERYTHING")
                                .size(9.5)
                                .strong()
                                .color(MUTED),
                        );
                    });

                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            ui.label(
                                RichText::new(APP_VERSION)
                                    .size(11.0)
                                    .color(MUTED),
                            );
                            ui.label(
                                RichText::new("WINDOWS")
                                    .size(9.0)
                                    .strong()
                                    .color(ACCENT),
                            );
                        },
                    );
                });

                ui.add_space(22.0);

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("SEARCH")
                            .size(10.0)
                            .strong()
                            .color(MUTED),
                    );
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            ui.label(
                                RichText::new(format!("{} RESULTS", self.filtered.len()))
                                    .size(10.0)
                                    .strong()
                                    .color(MUTED),
                            );
                        },
                    );
                });

                ui.add_space(7.0);

                let search = egui::TextEdit::singleline(&mut self.query)
                    .hint_text("Search applications…")
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Body)
                    .margin(Vec2::new(13.0, 12.0));

                let search_response = ui.add_sized(
                    Vec2::new(ui.available_width(), 48.0),
                    search,
                );

                if self.focus_search {
                    search_response.request_focus();
                    self.focus_search = false;
                }

                ui.add_space(14.0);

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(if self.query.trim().is_empty() {
                            "APPLICATIONS"
                        } else {
                            "MATCHING APPLICATIONS"
                        })
                        .size(10.0)
                        .strong()
                        .color(MUTED),
                    );
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            ui.label(
                                RichText::new("START MENU  ·  DESKTOP")
                                    .size(9.0)
                                    .color(MUTED),
                            );
                        },
                    );
                });

                ui.add_space(7.0);

                let list_height = (ui.available_height() - 105.0).max(130.0);
                // Defer double-click launches until the results iterator releases
                // its immutable borrows of the application catalogue.
                let mut launch_after_list: Option<usize> = None;

                egui::Frame::new()
                    .fill(SURFACE)
                    .stroke(Stroke::new(1.0, BORDER))
                    .inner_margin(egui::Margin::same(7))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("latch-app-results")
                            .auto_shrink([false, false])
                            .max_height(list_height)
                            .show(ui, |ui| {
                                if self.filtered.is_empty() {
                                    ui.add_space(28.0);
                                    ui.vertical_centered(|ui| {
                                        ui.label(
                                            RichText::new("No applications found")
                                                .size(15.0)
                                                .strong()
                                                .color(TEXT),
                                        );
                                        ui.label(
                                            RichText::new("Try another search term or refresh the app index.")
                                                .size(11.0)
                                                .color(MUTED),
                                        );
                                    });
                                    ui.add_space(28.0);
                                } else {
                                    for (position, &app_index) in self.filtered.iter().enumerate() {
                                        let app = &self.apps[app_index];
                                        let selected = self.selected == position;
                                        let width = ui.available_width();
                                        let (rect, response) = ui.allocate_exact_size(
                                            Vec2::new(width, 55.0),
                                            Sense::click(),
                                        );

                                        let fill = if selected {
                                            SURFACE_SELECTED
                                        } else if response.hovered() {
                                            SURFACE_RAISED
                                        } else {
                                            SURFACE
                                        };

                                        ui.painter().rect_filled(
                                            rect,
                                            egui::CornerRadius::same(8),
                                            fill,
                                        );

                                        let icon_rect = egui::Rect::from_min_size(
                                            rect.min + Vec2::new(10.0, 9.0),
                                            Vec2::new(36.0, 36.0),
                                        );
                                        ui.painter().rect_filled(
                                            icon_rect,
                                            egui::CornerRadius::same(7),
                                            if selected { ACCENT_DARK } else { SURFACE_RAISED },
                                        );

                                        let glyph = app
                                            .name
                                            .chars()
                                            .next()
                                            .unwrap_or('•')
                                            .to_uppercase()
                                            .to_string();

                                        ui.painter().text(
                                            icon_rect.center(),
                                            Align2::CENTER_CENTER,
                                            glyph,
                                            FontId::proportional(16.0),
                                            if selected { Color32::WHITE } else { ACCENT },
                                        );

                                        let name_position = rect.min + Vec2::new(58.0, 18.0);
                                        let path_position = rect.min + Vec2::new(58.0, 38.0);
                                        ui.painter().text(
                                            name_position,
                                            Align2::LEFT_CENTER,
                                            &app.name,
                                            FontId::proportional(13.5),
                                            if selected { Color32::WHITE } else { TEXT },
                                        );
                                        ui.painter().text(
                                            path_position,
                                            Align2::LEFT_CENTER,
                                            compact_path(&app.path),
                                            FontId::proportional(10.0),
                                            MUTED,
                                        );

                                        if selected {
                                            ui.painter().rect_stroke(
                                                rect,
                                                egui::CornerRadius::same(8),
                                                Stroke::new(1.0, ACCENT_DARK),
                                                egui::StrokeKind::Inside,
                                            );
                                        }

                                        if response.clicked() {
                                            self.selected = position;
                                            self.focus_search = false;
                                        }

                                        if response.double_clicked() {
                                            launch_after_list = Some(position);
                                        }

                                        ui.add_space(4.0);
                                    }
                                }
                            });
                    });

                // The list and app-entry borrows are now out of scope, so it is
                // safe to mutably update LatchApp and launch the selected entry.
                if let Some(position) = launch_after_list {
                    self.selected = position;
                    self.launch_selected(&ctx);
                }

                ui.add_space(12.0);

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(&self.status)
                            .size(10.5)
                            .color(if self.hotkey_label == "Shortcut unavailable" {
                                WARNING
                            } else {
                                MUTED
                            }),
                    );
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if ui
                                .add_sized(
                                    Vec2::new(94.0, 34.0),
                                    egui::Button::new("Quit")
                                        .fill(SURFACE)
                                        .stroke(Stroke::new(1.0, BORDER)),
                                )
                                .clicked()
                            {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }

                            if ui
                                .add_sized(
                                    Vec2::new(116.0, 34.0),
                                    egui::Button::new("Refresh")
                                        .fill(SURFACE)
                                        .stroke(Stroke::new(1.0, BORDER)),
                                )
                                .clicked()
                            {
                                self.refresh();
                            }

                            if ui
                                .add_sized(
                                    Vec2::new(112.0, 34.0),
                                    egui::Button::new(
                                        RichText::new("Launch").strong().color(Color32::from_rgb(12, 18, 27)),
                                    )
                                    .fill(ACCENT),
                                )
                                .clicked()
                            {
                                self.launch_selected(&ctx);
                            }
                        },
                    );
                });

                ui.add_space(10.0);

                egui::Frame::new()
                    .fill(SURFACE)
                    .inner_margin(egui::Margin::symmetric(11, 8))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            hint(ui, "↑ ↓", "Navigate");
                            hint(ui, "ENTER", "Launch");
                            hint(ui, "ESC", "Clear / Hide");
                            hint(ui, "CTRL Q", "Quit");
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(&self.hotkey_label)
                                            .size(9.5)
                                            .color(if self.hotkey_label == "Shortcut unavailable" {
                                                WARNING
                                            } else {
                                                SUCCESS
                                            }),
                                    );
                                },
                            );
                        });
                    });
            });

        ctx.request_repaint_after(std::time::Duration::from_millis(80));
    }
}

fn hint(ui: &mut egui::Ui, key: &str, description: &str) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(key)
                .size(9.0)
                .strong()
                .color(ACCENT),
        );
        ui.label(
            RichText::new(description)
                .size(9.0)
                .color(MUTED),
        );
    });
}

pub fn run() {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(format!("LATCH {APP_VERSION}"))
            .with_inner_size([760.0, 650.0])
            .with_min_inner_size([620.0, 540.0]),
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
                    "Could not register a global shortcut (Windows error {}). Use the window normally.",
                    last_error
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

fn discover_applications() -> Vec<AppEntry> {
    let mut roots = Vec::new();

    if let Some(appdata) = env::var_os("APPDATA") {
        roots.push(
            PathBuf::from(appdata)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        );
    }

    if let Some(program_data) = env::var_os("PROGRAMDATA") {
        roots.push(
            PathBuf::from(program_data)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        );
    }

    if let Some(profile) = env::var_os("USERPROFILE") {
        roots.push(PathBuf::from(profile).join("Desktop"));
    }

    if let Some(public) = env::var_os("PUBLIC") {
        roots.push(PathBuf::from(public).join("Desktop"));
    }

    let mut unique: HashMap<String, AppEntry> = HashMap::new();

    for root in roots {
        walk_directory(&root, 0, &mut unique);
        if unique.len() >= MAX_DISCOVERED_APPS {
            break;
        }
    }

    let mut apps: Vec<AppEntry> = unique.into_values().collect();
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
    apps: &mut HashMap<String, AppEntry>,
) {
    if depth > MAX_SCAN_DEPTH || apps.len() >= MAX_DISCOVERED_APPS {
        return;
    }

    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };

    for entry in entries.flatten() {
        if apps.len() >= MAX_DISCOVERED_APPS {
            break;
        }

        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };

        if file_type.is_dir() {
            walk_directory(&path, depth + 1, apps);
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

        let name = stem.to_string_lossy().trim().to_owned();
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

        // Dedupe by visible application name, not shortcut filename/path.
        // User Start Menu entries are visited first and therefore take priority.
        let key = lowered_name;
        apps.entry(key).or_insert(AppEntry { name, path });
    }
}

fn compact_path(path: &Path) -> String {
    let full = path.to_string_lossy();
    let text = full.replace("\\", "/");
    const LIMIT: usize = 86;

    if text.chars().count() <= LIMIT {
        text
    } else {
        let tail: String = text.chars().rev().take(LIMIT - 3).collect();
        format!("…{}", tail.chars().rev().collect::<String>())
    }
}

fn shell_open(path: &Path) -> Result<(), isize> {
    let operation: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
    let target: Vec<u16> = path
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let result = ShellExecuteW(
            null_mut(),
            operation.as_ptr(),
            target.as_ptr(),
            null(),
            null(),
            1,
        ) as isize;

        if result > 32 {
            Ok(())
        } else {
            Err(result)
        }
    }
}
