//! LATCH 0.0.0.11 — a compact, software-rendered Windows command palette.
//!
//! Iced + TinySkia provides a real widget/layout/text system without enabling
//! the WGPU renderer. Application discovery, shell icon extraction, launching
//! and the global hotkey remain native Windows integrations.

use std::{
    collections::HashSet,
    fs,
    path::PathBuf,
    ptr::null_mut,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};

use iced::{
    alignment,
    border::Border,
    event,
    keyboard::{self, key::Named, Key, Modifiers},
    widget::{
        self, button, column, container, image, row, space, text, text_input,
    },
    window, Background, Color, Element, Font, Length, Point, Size, Subscription, Task, Theme,
};
use windows_sys::Win32::{
    Foundation::WPARAM,
    UI::{
        Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey},
        WindowsAndMessaging::{GetMessageW, MSG, TranslateMessage, DispatchMessageW, WM_HOTKEY},
    },
};
use wintheon::file::{FileIcon, IconSize, Priority};
use wintheon::gather::Gatherer;

const APP_VERSION: &str = "0.0.0.11";
const HOTKEY_ID: i32 = 0x4C41;
const VK_SPACE: u32 = 0x20;
const MOD_ALT: u32 = 0x0001;
const MOD_CONTROL: u32 = 0x0002;
const MOD_SHIFT: u32 = 0x0004;
const MOD_NOREPEAT: u32 = 0x4000;

const SEARCH_INPUT_ID: &str = "latch-search-input";
const WINDOW_WIDTH: f32 = 680.0;
const BASE_HEIGHT: f32 = 76.0;
const RESULT_HEIGHT: f32 = 44.0;
const MAX_VISIBLE_RESULTS: usize = 5;
const WINDOW_MAX_HEIGHT: f32 = 340.0;
const ICON_SIZE: u32 = 48;

const BG: Color = Color::from_rgb(0.055, 0.063, 0.078);
const SURFACE: Color = Color::from_rgb(0.090, 0.102, 0.122);
const SURFACE_HOVER: Color = Color::from_rgb(0.112, 0.129, 0.157);
const SURFACE_SELECTED: Color = Color::from_rgb(0.145, 0.176, 0.224);
const BORDER: Color = Color::from_rgb(0.190, 0.216, 0.255);
const BORDER_FOCUS: Color = Color::from_rgb(0.310, 0.420, 0.570);
const TEXT: Color = Color::from_rgb(0.925, 0.941, 0.965);
const MUTED: Color = Color::from_rgb(0.545, 0.592, 0.659);
const ACCENT: Color = Color::from_rgb(0.510, 0.690, 0.930);
const TRANSPARENT: Color = Color::from_rgba(0.0, 0.0, 0.0, 0.0);

const UI_FONT: Font = Font::with_name("Segoe UI");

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
    icon_handle: Option<image::Handle>,
}

struct IconRequest {
    index: usize,
    icon: FileIcon,
}

struct IconResult {
    index: usize,
    pixels_rgba: Option<Vec<u8>>,
}

#[derive(Debug, Clone)]
enum Message {
    QueryChanged(String),
    ClearQuery,
    Poll,
    MoveUp,
    MoveDown,
    LaunchSelected,
    Launch(usize),
    Hotkey,
    DragWindow,
    WindowId(Option<window::Id>),
    WindowFocused(window::Id, bool),
    WindowMoved(window::Id, Point),
    Quit,
}

struct Latch {
    query: String,
    apps: Vec<AppEntry>,
    filtered: Vec<usize>,
    selected: usize,
    indexing: bool,

    discovery_rx: Receiver<Vec<DiscoveredApp>>,
    icon_request_tx: Sender<IconRequest>,
    icon_result_rx: Receiver<IconResult>,
    hotkey_rx: Receiver<()>,

    window_focused: bool,
    window_id: Option<window::Id>,
    pending_position: Option<(Point, Instant)>,
}

impl Latch {
    fn new() -> (Self, Task<Message>) {
        let discovery_rx = start_discovery_worker();
        let (icon_request_tx, icon_result_rx) = start_icon_worker();
        let (hotkey_tx, hotkey_rx) = mpsc::channel();
        start_hotkey_listener(hotkey_tx);

        let state = Self {
            query: String::new(),
            apps: Vec::new(),
            filtered: Vec::new(),
            selected: 0,
            indexing: true,
            discovery_rx,
            icon_request_tx,
            icon_result_rx,
            hotkey_rx,
            window_focused: true,
            window_id: None,
            pending_position: None,
        };

        let focus = Task::batch([
            window::oldest().map(Message::WindowId),
            widget::operation::focus(widget::Id::new(SEARCH_INPUT_ID)),
        ]);

        (state, focus)
    }

    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            iced::time::every(Duration::from_millis(160)).map(|_| Message::Poll),
            event::listen_with(handle_runtime_event),
        ])
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::QueryChanged(query) => {
                if self.query != query {
                    self.query = query;
                    self.selected = 0;
                    self.rebuild_filter();
                    self.request_visible_icons();
                    self.resize_task()
                } else {
                    Task::none()
                }
            }
            Message::ClearQuery => {
                self.query.clear();
                self.selected = 0;
                self.filtered.clear();
                Task::batch([
                    self.resize_task(),
                    widget::operation::focus(widget::Id::new(SEARCH_INPUT_ID)),
                ])
            }
            Message::Poll => self.poll_background(),
            Message::MoveUp => {
                self.selected = self.selected.saturating_sub(1);
                self.request_visible_icons();
                Task::none()
            }
            Message::MoveDown => {
                if !self.filtered.is_empty() {
                    self.selected = (self.selected + 1).min(self.filtered.len() - 1);
                    self.request_visible_icons();
                }
                Task::none()
            }
            Message::LaunchSelected => self.launch_index(self.selected),
            Message::Launch(index) => self.launch_index(index),
            Message::Hotkey => self.toggle_palette(),
            Message::DragWindow => match self.window_id {
                Some(id) => window::drag(id),
                None => Task::none(),
            },
            Message::WindowId(id) => {
                self.window_id = id;
                Task::none()
            }
            Message::WindowFocused(id, focused) => {
                if self.window_id == Some(id) {
                    self.window_focused = focused;
                }
                Task::none()
            }
            Message::WindowMoved(id, position) => {
                if self.window_id == Some(id) {
                    self.pending_position = Some((position, Instant::now()));
                }
                Task::none()
            }
            Message::Quit => {
                self.persist_pending_position();
                self.window_close_task()
            },
        }
    }

    fn poll_background(&mut self) -> Task<Message> {
        self.persist_position_if_settled();

        if self.hotkey_rx.try_recv().is_ok() {
            return self.toggle_palette();
        }

        let mut resized = false;

        if let Ok(discovered) = self.discovery_rx.try_recv() {
            self.apps = discovered
                .into_iter()
                .map(|app| AppEntry {
                    name: app.name,
                    launch_path: app.launch_path,
                    icon: app.icon,
                    icon_requested: false,
                    icon_handle: None,
                })
                .collect();

            self.indexing = false;
            self.rebuild_filter();
            self.request_visible_icons();
            resized = true;
        }

        while let Ok(result) = self.icon_result_rx.try_recv() {
            let Some(app) = self.apps.get_mut(result.index) else {
                continue;
            };

            if let Some(pixels) = result.pixels_rgba {
                if pixels.len() == ICON_SIZE as usize * ICON_SIZE as usize * 4 {
                    app.icon_handle = Some(image::Handle::from_rgba(
                        ICON_SIZE,
                        ICON_SIZE,
                        pixels,
                    ));
                }
            }
        }

        if resized {
            self.resize_task()
        } else {
            Task::none()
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
        self.selected = 0;
    }

    fn visible_start(&self) -> usize {
        if self.filtered.len() <= MAX_VISIBLE_RESULTS {
            0
        } else {
            self.selected
                .saturating_sub(MAX_VISIBLE_RESULTS / 2)
                .min(self.filtered.len() - MAX_VISIBLE_RESULTS)
        }
    }

    fn request_visible_icons(&mut self) {
        let visible: Vec<usize> = self
            .filtered
            .iter()
            .skip(self.visible_start())
            .take(MAX_VISIBLE_RESULTS)
            .copied()
            .collect();

        for index in visible {
            let Some(app) = self.apps.get_mut(index) else {
                continue;
            };

            if app.icon_requested || app.icon_handle.is_some() {
                continue;
            }

            let Some(icon) = app.icon.clone() else {
                app.icon_requested = true;
                continue;
            };

            app.icon_requested = true;
            if self.icon_request_tx.send(IconRequest { index, icon }).is_err() {
                if let Some(app) = self.apps.get_mut(index) {
                    app.icon_requested = false;
                }
            }
        }
    }

    fn persist_position_if_settled(&mut self) {
        let settled = self
            .pending_position
            .as_ref()
            .map(|(_, moved_at)| moved_at.elapsed() >= Duration::from_millis(650))
            .unwrap_or(false);

        if settled {
            self.persist_pending_position();
        }
    }

    fn persist_pending_position(&mut self) {
        if let Some((position, _)) = self.pending_position.take() {
            save_window_position(position);
        }
    }

    fn resize_task(&self) -> Task<Message> {
        match self.window_id {
            Some(id) => window::resize(id, Size::new(WINDOW_WIDTH, self.desired_height())),
            None => Task::none(),
        }
    }

    fn window_close_task(&self) -> Task<Message> {
        self.window_id
            .map(window::close)
            .unwrap_or_else(Task::none)
    }

    fn minimize_task(&self, minimized: bool) -> Task<Message> {
        self.window_id
            .map(|id| window::minimize(id, minimized))
            .unwrap_or_else(Task::none)
    }

    fn gain_focus_task(&self) -> Task<Message> {
        self.window_id
            .map(window::gain_focus)
            .unwrap_or_else(Task::none)
    }

    fn desired_height(&self) -> f32 {
        if self.query.trim().is_empty() {
            return BASE_HEIGHT;
        }

        let rows = if self.indexing {
            1
        } else {
            self.filtered.len().clamp(1, MAX_VISIBLE_RESULTS)
        };

        (BASE_HEIGHT + 12.0 + rows as f32 * RESULT_HEIGHT).min(WINDOW_MAX_HEIGHT)
    }

    fn launch_index(&mut self, position: usize) -> Task<Message> {
        let Some(&app_index) = self.filtered.get(position) else {
            return Task::none();
        };

        let path = self.apps[app_index].launch_path.clone();
        if shell_open(&path) {
            self.persist_pending_position();
            self.query.clear();
            self.filtered.clear();
            self.selected = 0;
            self.window_focused = false;
            self.minimize_task(true)
        } else {
            Task::none()
        }
    }

    fn toggle_palette(&mut self) -> Task<Message> {
        if self.window_focused {
            self.persist_pending_position();
            self.window_focused = false;
            self.query.clear();
            self.filtered.clear();
            self.selected = 0;
            Task::batch([
                self.resize_task(),
                self.minimize_task(true),
            ])
        } else {
            self.window_focused = true;
            self.query.clear();
            self.filtered.clear();
            self.selected = 0;
            Task::batch([
                self.resize_task(),
                self.minimize_task(false),
                self.gain_focus_task(),
                widget::operation::focus(widget::Id::new(SEARCH_INPUT_ID)),
            ])
        }
    }

    fn view(&self) -> Element<'_, Message> {
        let search_input = text_input("Search applications", &self.query)
            .id(widget::Id::new(SEARCH_INPUT_ID))
            .on_input(Message::QueryChanged)
            .on_submit(Message::LaunchSelected)
            .font(UI_FONT)
            .size(19)
            .padding([6, 0])
            .width(Length::Fill)
            .style(|_theme, status| {
                let border_color = if matches!(status, text_input::Status::Focused { .. }) {
                    BORDER_FOCUS
                } else {
                    TRANSPARENT
                };

                text_input::Style {
                    background: Background::Color(TRANSPARENT),
                    border: Border {
                        color: border_color,
                        width: 0.0,
                        radius: 0.0.into(),
                    },
                    icon: MUTED,
                    placeholder: MUTED,
                    value: TEXT,
                    selection: ACCENT,
                }
            });

        let clear_control: Element<'_, Message> = if self.query.is_empty() {
            space().width(Length::Fixed(24.0)).into()
        } else {
            button(text("×").font(UI_FONT).size(19).color(MUTED))
                .on_press(Message::ClearQuery)
                .padding([3, 7])
                .style(|_theme, status| button_style(status, TRANSPARENT))
                .into()
        };

        let search_row = row![
            text("⌕").font(UI_FONT).size(24).color(MUTED),
            search_input,
            clear_control,
        ]
        .spacing(10)
        .align_y(alignment::Vertical::Center);

        let search_surface = widget::mouse_area(
            container(search_row)
                .width(Length::Fill)
                .padding([9, 14])
                .style(|_| container_style(SURFACE, BORDER, 13.0)),
        )
        .on_press(Message::DragWindow)
        .interaction(iced::mouse::Interaction::Grab);

        let mut content = column![search_surface]
            .width(Length::Fill)
            .spacing(9);

        if !self.query.trim().is_empty() {
            if self.indexing {
                content = content.push(
                    container(text("Finding applications…")
                        .font(UI_FONT)
                        .size(13)
                        .color(MUTED))
                    .padding([10, 11]),
                );
            } else if self.filtered.is_empty() {
                content = content.push(
                    container(text("No matching applications")
                        .font(UI_FONT)
                        .size(13)
                        .color(MUTED))
                    .padding([10, 11]),
                );
            } else {
                let mut results = column![]
                    .width(Length::Fill)
                    .spacing(3);

                let start = self.visible_start();
                let end = self.filtered.len().min(start + MAX_VISIBLE_RESULTS);

                for position in start..end {
                    let app_index = self.filtered[position];
                    let app = &self.apps[app_index];
                    let selected = position == self.selected;

                    let icon_element: Element<'_, Message> =
                        if let Some(handle) = app.icon_handle.as_ref() {
                            image(handle.clone())
                                .width(Length::Fixed(26.0))
                                .height(Length::Fixed(26.0))
                                .content_fit(iced::ContentFit::ScaleDown)
                                .filter_method(image::FilterMethod::Linear)
                                .into()
                        } else {
                            container(
                                text("◈")
                                    .font(UI_FONT)
                                    .size(19)
                                    .color(MUTED),
                            )
                            .width(Length::Fixed(26.0))
                            .height(Length::Fixed(26.0))
                            .center(26)
                            .style(|_| container_style(SURFACE_HOVER, TRANSPARENT, 8.0))
                            .into()
                        };

                    let row_content = row![
                        icon_element,
                        text(app.name.as_str())
                            .font(UI_FONT)
                            .size(15)
                            .color(TEXT),
                        space().width(Length::Fill),
                    ]
                    .spacing(11)
                    .align_y(alignment::Vertical::Center);

                    let result_button = button(row_content)
                        .width(Length::Fill)
                        .padding([6, 10])
                        .on_press(Message::Launch(position))
                        .style(move |_theme, status| {
                            let background = if selected {
                                SURFACE_SELECTED
                            } else if status == button::Status::Hovered {
                                SURFACE_HOVER
                            } else {
                                TRANSPARENT
                            };
                            button_style(status, background)
                        });

                    results = results.push(result_button);
                }

                content = content.push(
                    container(results)
                        .width(Length::Fill)
                        .padding([2, 0]),
                );
            }
        }

        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(12)
            .style(|_| container_style(BG, TRANSPARENT, 0.0))
            .into()
    }
}

fn container_style(background: Color, border_color: Color, radius: f32) -> container::Style {
    container::Style {
        text_color: Some(TEXT),
        background: Some(Background::Color(background)),
        border: Border {
            color: border_color,
            width: if border_color == TRANSPARENT { 0.0 } else { 1.0 },
            radius: radius.into(),
        },
        ..Default::default()
    }
}

fn button_style(_status: button::Status, background: Color) -> button::Style {
    button::Style {
        background: Some(Background::Color(background)),
        text_color: TEXT,
        border: Border {
            color: TRANSPARENT,
            width: 0.0,
            radius: 9.0.into(),
        },
        shadow: Default::default(),
        snap: true,
    }
}

fn handle_runtime_event(
    event: iced::Event,
    status: event::Status,
    _window_id: window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Window(window::Event::Focused) => Some(Message::WindowFocused(_window_id, true)),
        iced::Event::Window(window::Event::Unfocused) => Some(Message::WindowFocused(_window_id, false)),
        iced::Event::Window(window::Event::Moved(position)) => {
            Some(Message::WindowMoved(_window_id, position))
        }
        iced::Event::Keyboard(
            keyboard::Event::KeyPressed { key, modifiers, .. },
        ) if status == event::Status::Ignored => match key {
            Key::Named(Named::ArrowDown) => Some(Message::MoveDown),
            Key::Named(Named::ArrowUp) => Some(Message::MoveUp),
            Key::Named(Named::Escape) => Some(Message::Hotkey),
            Key::Character(character)
                if character.eq_ignore_ascii_case("q")
                    && modifiers.contains(Modifiers::CTRL) =>
            {
                Some(Message::Quit)
            }
            _ => None,
        },
        _ => None,
    }
}

fn window_position_file() -> Option<PathBuf> {
    let app_data = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(app_data).join("LATCH").join("window-position.txt"))
}

fn load_window_position() -> Option<Point> {
    let path = window_position_file()?;
    let contents = fs::read_to_string(path).ok()?;
    let (x, y) = contents.trim().split_once(',')?;
    let x = x.parse::<f32>().ok()?;
    let y = y.parse::<f32>().ok()?;
    let point = Point::new(x, y);

    if point.x.is_finite() && point.y.is_finite() {
        Some(point)
    } else {
        None
    }
}

fn save_window_position(position: Point) {
    if !position.x.is_finite() || !position.y.is_finite() {
        return;
    }

    let Some(path) = window_position_file() else {
        return;
    };
    let Some(parent) = path.parent() else {
        return;
    };

    if fs::create_dir_all(parent).is_ok() {
        let contents = format!("{:.2},{:.2}", position.x, position.y);
        let _ = fs::write(path, contents);
    }
}

fn initial_window_position(window_size: Size, monitor_size: Size) -> Point {
    let max_x = (monitor_size.width - window_size.width).max(0.0);
    let max_y = (monitor_size.height - window_size.height).max(0.0);

    if let Some(saved) = load_window_position() {
        return Point::new(saved.x.clamp(0.0, max_x), saved.y.clamp(0.0, max_y));
    }

    Point::new(
        max_x / 2.0,
        (monitor_size.height * 0.25).clamp(0.0, max_y),
    )
}

fn start_discovery_worker() -> Receiver<Vec<DiscoveredApp>> {
    let (sender, receiver) = mpsc::channel();
    let _ = thread::Builder::new()
        .name("latch-app-index".to_owned())
        .spawn(move || {
            let _ = sender.send(discover_applications());
        });
    receiver
}

fn start_icon_worker() -> (Sender<IconRequest>, Receiver<IconResult>) {
    let (request_tx, request_rx) = mpsc::channel::<IconRequest>();
    let (result_tx, result_rx) = mpsc::channel::<IconResult>();

    let _ = thread::Builder::new()
        .name("latch-shell-icons".to_owned())
        .spawn(move || {
            while let Ok(request) = request_rx.recv() {
                let pixels_rgba = request.icon.extract_icon_at(IconSize::ExtraLarge);
                let _ = result_tx.send(IconResult {
                    index: request.index,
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
    let mut seen_names = HashSet::new();

    for result in gatherer.scan() {
        let Ok(weighted) = result else {
            continue;
        };

        let entry = &weighted.entry;
        if entry.link_path().is_none() && !entry.is_executable() {
            continue;
        }

        let name = entry.display_name().trim().to_owned();
        if name.is_empty() || !seen_names.insert(name.to_lowercase()) {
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

    apps.sort_by(|left, right| {
        left.name.to_lowercase().cmp(&right.name.to_lowercase())
    });
    apps
}

fn start_hotkey_listener(sender: Sender<()>) {
    let _ = thread::Builder::new()
        .name("latch-global-hotkey".to_owned())
        .spawn(move || unsafe {
            let candidates = [
                (MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, "Ctrl + Alt + Space"),
                (MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, "Ctrl + Shift + Space"),
                (MOD_ALT | MOD_SHIFT | MOD_NOREPEAT, "Alt + Shift + Space"),
            ];

            let mut registered = false;
            for (modifiers, _label) in candidates {
                if RegisterHotKey(null_mut(), HOTKEY_ID, modifiers, VK_SPACE) != 0 {
                    registered = true;
                    break;
                }
            }

            if !registered {
                return;
            }

            let mut message: MSG = std::mem::zeroed();
            loop {
                let result = GetMessageW(&mut message, null_mut(), 0, 0);
                if result <= 0 {
                    break;
                }

                if message.message == WM_HOTKEY && message.wParam == HOTKEY_ID as WPARAM {
                    let _ = sender.send(());
                } else {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }

            UnregisterHotKey(null_mut(), HOTKEY_ID);
        });
}

fn shell_open(path: &std::path::Path) -> bool {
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

        result > 32
    }
}

pub fn run() -> iced::Result {
    let window_settings = window::Settings {
        size: Size::new(WINDOW_WIDTH, BASE_HEIGHT),
        position: window::Position::SpecificWith(initial_window_position),
        min_size: Some(Size::new(WINDOW_WIDTH, BASE_HEIGHT)),
        max_size: Some(Size::new(WINDOW_WIDTH, WINDOW_MAX_HEIGHT)),
        visible: true,
        resizable: false,
        closeable: true,
        minimizable: true,
        decorations: false,
        transparent: false,
        blur: false,
        level: window::Level::Normal,
        ..Default::default()
    };

    iced::application(Latch::new, Latch::update, Latch::view)
        .subscription(Latch::subscription)
        .title(|_: &Latch| format!("LATCH {APP_VERSION}"))
        .theme(|_: &Latch| Theme::Dark)
        .default_font(UI_FONT)
        .antialiasing(true)
        .window(window_settings)
        .run()
}
