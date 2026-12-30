//! LATCH 0.0.0.13 — a compact, software-rendered Windows command palette.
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
    animation::{Animation, Easing},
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

const APP_VERSION: &str = "0.0.0.13";
const HOTKEY_ID: i32 = 0x4C41;
const VK_SPACE: u32 = 0x20;
const MOD_ALT: u32 = 0x0001;
const MOD_CONTROL: u32 = 0x0002;
const MOD_SHIFT: u32 = 0x0004;
const MOD_NOREPEAT: u32 = 0x4000;

const SEARCH_INPUT_ID: &str = "latch-search-input";
const WINDOW_WIDTH: f32 = 680.0;
const BASE_HEIGHT: f32 = 76.0;
const ICON_SIZE: u32 = 48;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThemePreset { Graphite, Oled, Nord, Dracula, FluentLight, WarmSlate }
impl ThemePreset {
    const ALL: [Self; 6] = [Self::Graphite, Self::Oled, Self::Nord, Self::Dracula, Self::FluentLight, Self::WarmSlate];
    fn label(self) -> &'static str {
        match self {
            Self::Graphite => "Graphite", Self::Oled => "OLED", Self::Nord => "Nord",
            Self::Dracula => "Dracula", Self::FluentLight => "Fluent Light", Self::WarmSlate => "Warm Slate",
        }
    }
    fn key(self) -> &'static str {
        match self {
            Self::Graphite => "graphite", Self::Oled => "oled", Self::Nord => "nord",
            Self::Dracula => "dracula", Self::FluentLight => "fluent-light", Self::WarmSlate => "warm-slate",
        }
    }
    fn parse(value: &str) -> Option<Self> { Self::ALL.into_iter().find(|theme| theme.key() == value) }
    fn palette(self) -> Palette {
        match self {
            Self::Graphite => Palette {
                background: Color::from_rgb(0.055, 0.063, 0.078), surface: Color::from_rgb(0.090, 0.102, 0.122),
                hover: Color::from_rgb(0.112, 0.129, 0.157), selected: Color::from_rgb(0.145, 0.176, 0.224),
                border: Color::from_rgb(0.190, 0.216, 0.255), focus: Color::from_rgb(0.310, 0.420, 0.570),
                text: Color::from_rgb(0.925, 0.941, 0.965), muted: Color::from_rgb(0.545, 0.592, 0.659),
                accent: Color::from_rgb(0.510, 0.690, 0.930),
            },
            Self::Oled => Palette {
                background: Color::from_rgb(0.012, 0.014, 0.018), surface: Color::from_rgb(0.045, 0.050, 0.061),
                hover: Color::from_rgb(0.075, 0.082, 0.098), selected: Color::from_rgb(0.105, 0.145, 0.205),
                border: Color::from_rgb(0.145, 0.157, 0.180), focus: Color::from_rgb(0.310, 0.465, 0.690),
                text: Color::from_rgb(0.955, 0.965, 0.980), muted: Color::from_rgb(0.560, 0.590, 0.640),
                accent: Color::from_rgb(0.365, 0.650, 1.000),
            },
            Self::Nord => Palette {
                background: Color::from_rgb(0.180, 0.204, 0.251), surface: Color::from_rgb(0.220, 0.247, 0.298),
                hover: Color::from_rgb(0.255, 0.290, 0.345), selected: Color::from_rgb(0.290, 0.365, 0.455),
                border: Color::from_rgb(0.310, 0.345, 0.400), focus: Color::from_rgb(0.510, 0.635, 0.760),
                text: Color::from_rgb(0.925, 0.937, 0.953), muted: Color::from_rgb(0.680, 0.725, 0.780),
                accent: Color::from_rgb(0.560, 0.725, 0.835),
            },
            Self::Dracula => Palette {
                background: Color::from_rgb(0.125, 0.122, 0.165), surface: Color::from_rgb(0.165, 0.157, 0.216),
                hover: Color::from_rgb(0.220, 0.204, 0.278), selected: Color::from_rgb(0.300, 0.245, 0.380),
                border: Color::from_rgb(0.300, 0.275, 0.380), focus: Color::from_rgb(0.610, 0.510, 0.820),
                text: Color::from_rgb(0.945, 0.930, 0.970), muted: Color::from_rgb(0.690, 0.665, 0.770),
                accent: Color::from_rgb(0.740, 0.630, 0.980),
            },
            Self::FluentLight => Palette {
                background: Color::from_rgb(0.925, 0.937, 0.953), surface: Color::from_rgb(0.985, 0.989, 0.996),
                hover: Color::from_rgb(0.895, 0.916, 0.945), selected: Color::from_rgb(0.820, 0.875, 0.955),
                border: Color::from_rgb(0.805, 0.835, 0.880), focus: Color::from_rgb(0.250, 0.465, 0.760),
                text: Color::from_rgb(0.105, 0.130, 0.175), muted: Color::from_rgb(0.365, 0.410, 0.475),
                accent: Color::from_rgb(0.160, 0.395, 0.760),
            },
            Self::WarmSlate => Palette {
                background: Color::from_rgb(0.145, 0.133, 0.125), surface: Color::from_rgb(0.205, 0.188, 0.169),
                hover: Color::from_rgb(0.250, 0.227, 0.202), selected: Color::from_rgb(0.330, 0.275, 0.235),
                border: Color::from_rgb(0.340, 0.305, 0.270), focus: Color::from_rgb(0.680, 0.510, 0.350),
                text: Color::from_rgb(0.960, 0.935, 0.895), muted: Color::from_rgb(0.735, 0.685, 0.620),
                accent: Color::from_rgb(0.850, 0.650, 0.430),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LayoutStyle { Compact, Standard, Expanded, Spotlight }
impl LayoutStyle {
    const ALL: [Self; 4] = [Self::Compact, Self::Standard, Self::Expanded, Self::Spotlight];
    fn label(self) -> &'static str {
        match self {
            Self::Compact => "Compact", Self::Standard => "Standard", Self::Expanded => "Expanded", Self::Spotlight => "Spotlight",
        }
    }
    fn key(self) -> &'static str {
        match self {
            Self::Compact => "compact", Self::Standard => "standard", Self::Expanded => "expanded", Self::Spotlight => "spotlight",
        }
    }
    fn parse(value: &str) -> Option<Self> { Self::ALL.into_iter().find(|style| style.key() == value) }
    fn spec(self) -> LayoutSpec {
        match self {
            Self::Compact => LayoutSpec { width: 600.0, base_height: 70.0, row_height: 40.0, max_results: 4, icon_size: 22.0, text_size: 14.0, search_size: 18.0, row_padding: [5, 9], gap: 7.0 },
            Self::Standard => LayoutSpec { width: 680.0, base_height: 76.0, row_height: 44.0, max_results: 5, icon_size: 26.0, text_size: 15.0, search_size: 19.0, row_padding: [6, 10], gap: 9.0 },
            Self::Expanded => LayoutSpec { width: 780.0, base_height: 80.0, row_height: 48.0, max_results: 7, icon_size: 30.0, text_size: 15.5, search_size: 20.0, row_padding: [7, 12], gap: 10.0 },
            Self::Spotlight => LayoutSpec { width: 840.0, base_height: 88.0, row_height: 60.0, max_results: 4, icon_size: 40.0, text_size: 17.0, search_size: 22.0, row_padding: [10, 15], gap: 12.0 },
        }
    }
}
#[derive(Clone, Copy)]
struct LayoutSpec {
    width: f32, base_height: f32, row_height: f32, max_results: usize,
    icon_size: f32, text_size: f32, search_size: f32, row_padding: [u16; 2], gap: f32,
}
#[derive(Clone, Copy)]
struct Palette {
    background: Color, surface: Color, hover: Color, selected: Color,
    border: Color, focus: Color, text: Color, muted: Color, accent: Color,
}
fn lerp_color(from: Color, to: Color, factor: f32) -> Color {
    let t = factor.clamp(0.0, 1.0);
    Color::from_rgba(
        from.r + (to.r - from.r) * t,
        from.g + (to.g - from.g) * t,
        from.b + (to.b - from.b) * t,
        from.a + (to.a - from.a) * t,
    )
}

impl Palette {
    fn mix(self, other: Self, factor: f32) -> Self {
        Self {
            background: lerp_color(self.background, other.background, factor),
            surface: lerp_color(self.surface, other.surface, factor),
            hover: lerp_color(self.hover, other.hover, factor),
            selected: lerp_color(self.selected, other.selected, factor),
            border: lerp_color(self.border, other.border, factor),
            focus: lerp_color(self.focus, other.focus, factor),
            text: lerp_color(self.text, other.text, factor),
            muted: lerp_color(self.muted, other.muted, factor),
            accent: lerp_color(self.accent, other.accent, factor),
        }
    }
}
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
    ToggleSettings,
    SetTheme(ThemePreset),
    SetLayout(LayoutStyle),
    AnimationFrame(Instant),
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
    theme: ThemePreset,
    previous_theme: ThemePreset,
    layout: LayoutStyle,
    settings_open: bool,
    theme_animation: Animation<f32>,
    selection_animation: Animation<f32>,
    settings_animation: Animation<f32>,
    results_animation: Animation<f32>,
    animation_time: Instant,
}

impl Latch {
    fn new() -> (Self, Task<Message>) {
        let discovery_rx = start_discovery_worker();
        let (icon_request_tx, icon_result_rx) = start_icon_worker();
        let (hotkey_tx, hotkey_rx) = mpsc::channel();
        start_hotkey_listener(hotkey_tx);

        let (theme, layout) = load_preferences();
        let now = Instant::now();
        let state = Self {
            query: String::new(), apps: Vec::new(), filtered: Vec::new(), selected: 0,
            indexing: true, discovery_rx, icon_request_tx, icon_result_rx, hotkey_rx,
            window_focused: true, window_id: None, pending_position: None,
            theme, previous_theme: theme, layout, settings_open: false,
            theme_animation: Animation::new(1.0).duration(Duration::from_millis(220)).easing(Easing::EaseOutCubic),
            selection_animation: Animation::new(0.0).duration(Duration::from_millis(150)).easing(Easing::EaseOutCubic),
            settings_animation: Animation::new(0.0).duration(Duration::from_millis(190)).easing(Easing::EaseOutCubic),
            results_animation: Animation::new(0.0).duration(Duration::from_millis(170)).easing(Easing::EaseOutCubic),
            animation_time: now,
        };

        let focus = Task::batch([
            window::oldest().map(Message::WindowId),
            widget::operation::focus(widget::Id::new(SEARCH_INPUT_ID)),
        ]);

        (state, focus)
    }

    fn animations_running(&self) -> bool {
        let now = Instant::now();
        self.theme_animation.is_animating(now) || self.selection_animation.is_animating(now)
            || self.settings_animation.is_animating(now) || self.results_animation.is_animating(now)
    }

    fn subscription(&self) -> Subscription<Message> {
        let animation_ticks = if self.animations_running() {
            iced::time::every(Duration::from_millis(16)).map(|_| Message::AnimationFrame(Instant::now()))
        } else { Subscription::none() };
        Subscription::batch([
            iced::time::every(Duration::from_millis(160)).map(|_| Message::Poll),
            event::listen_with(handle_runtime_event),
            animation_ticks,
        ])
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::QueryChanged(query) => {
                if self.query != query {
                    let was_empty = self.query.trim().is_empty();
                    self.query = query;
                    self.selected = 0;
                    if was_empty && !self.query.trim().is_empty() {
                        self.results_animation = Animation::new(0.0).duration(Duration::from_millis(170))
                            .easing(Easing::EaseOutCubic).go(1.0, Instant::now());
                    }
                    self.selection_animation = Animation::new(0.0).duration(Duration::from_millis(150))
                        .easing(Easing::EaseOutCubic);
                    self.rebuild_filter();
                    self.request_visible_icons();
                    self.resize_task()
                } else { Task::none() }
            }
            Message::ClearQuery => {
                self.query.clear(); self.selected = 0; self.filtered.clear();
                self.results_animation = Animation::new(1.0).duration(Duration::from_millis(130))
                    .easing(Easing::EaseOutCubic).go(0.0, Instant::now());
                Task::batch([self.resize_task(), widget::operation::focus(widget::Id::new(SEARCH_INPUT_ID))])
            }
            Message::Poll => self.poll_background(),
            Message::MoveUp => {
                self.selected = self.selected.saturating_sub(1);
                self.selection_animation.go_mut(self.selected as f32, Instant::now());
                self.request_visible_icons(); Task::none()
            }
            Message::MoveDown => {
                if !self.filtered.is_empty() {
                    self.selected = (self.selected + 1).min(self.filtered.len() - 1);
                    self.selection_animation.go_mut(self.selected as f32, Instant::now());
                    self.request_visible_icons();
                }
                Task::none()
            }
            Message::LaunchSelected => self.launch_index(self.selected),
            Message::Launch(index) => self.launch_index(index),
            Message::Hotkey => self.toggle_palette(),
            Message::ToggleSettings => {
                self.settings_open = !self.settings_open;
                self.settings_animation.go_mut(if self.settings_open { 1.0 } else { 0.0 }, Instant::now());
                self.resize_task()
            }
            Message::SetTheme(theme) => {
                if self.theme != theme {
                    self.previous_theme = self.theme; self.theme = theme;
                    self.theme_animation = Animation::new(0.0).duration(Duration::from_millis(220))
                        .easing(Easing::EaseOutCubic).go(1.0, Instant::now());
                    save_preferences(self.theme, self.layout);
                }
                Task::none()
            }
            Message::SetLayout(layout) => {
                if self.layout != layout {
                    self.layout = layout; save_preferences(self.theme, self.layout);
                    self.request_visible_icons(); self.resize_task()
                } else { Task::none() }
            }
            Message::AnimationFrame(at) => {
                self.animation_time = at;
                if self.settings_animation.is_animating(at) { self.resize_task() } else { Task::none() }
            }
            Message::DragWindow => match self.window_id {
                Some(id) => window::drag(id),
                None => Task::none(),
            },
            Message::WindowId(id) => { self.window_id = id; self.resize_task() }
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

    fn layout_spec(&self) -> LayoutSpec { self.layout.spec() }

    fn visible_start(&self) -> usize {
        let visible = self.layout_spec().max_results;
        if self.filtered.len() <= visible { 0 } else {
            self.selected.saturating_sub(visible / 2).min(self.filtered.len() - visible)
        }
    }

    fn request_visible_icons(&mut self) {
        let visible: Vec<usize> = self
            .filtered
            .iter()
            .skip(self.visible_start())
            .take(self.layout_spec().max_results)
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
            Some(id) => window::resize(id, Size::new(self.layout_spec().width, self.desired_height())),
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
        let spec = self.layout_spec();
        let results_height = if self.query.trim().is_empty() { 0.0 } else {
            let rows = if self.indexing { 1 } else { self.filtered.len().clamp(1, spec.max_results) };
            12.0 + rows as f32 * spec.row_height
        };
        let progress = self.settings_animation.interpolate_with(|v| v, self.animation_time).clamp(0.0, 1.0);
        let settings_height = if self.settings_open || progress > 0.01 { 138.0 * progress } else { 0.0 };
        (spec.base_height + results_height + settings_height).min(520.0)
    }

    fn launch_index(&mut self, position: usize) -> Task<Message> {
        let Some(&app_index) = self.filtered.get(position) else {
            return Task::none();
        };

        let path = self.apps[app_index].launch_path.clone();
        if shell_open(&path) {
            self.persist_pending_position();
            self.settings_open = false;
            self.settings_animation.go_mut(0.0, Instant::now());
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
            self.settings_open = false;
            self.settings_animation.go_mut(0.0, Instant::now());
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
            self.settings_open = false;
            self.settings_animation.go_mut(0.0, Instant::now());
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
        let now = self.animation_time;
        let theme_t = self.theme_animation.interpolate_with(|v| v, now).clamp(0.0, 1.0);
        let palette = self.previous_theme.palette().mix(self.theme.palette(), theme_t);
        let spec = self.layout_spec();
        let settings_t = self.settings_animation.interpolate_with(|v| v, now).clamp(0.0, 1.0);
        let results_t = self.results_animation.interpolate_with(|v| v, now).clamp(0.0, 1.0);
        let animated_selection = self.selection_animation.interpolate_with(|v| v, now);

        let input_palette = palette;
        let search_input = text_input("Search applications", &self.query)
            .id(widget::Id::new(SEARCH_INPUT_ID))
            .on_input(Message::QueryChanged)
            .on_submit(Message::LaunchSelected)
            .font(UI_FONT).size(spec.search_size).padding([6, 0]).width(Length::Fill)
            .style(move |_theme, status| {
                let border_color = if matches!(status, text_input::Status::Focused { .. }) {
                    input_palette.focus
                } else { Color::TRANSPARENT };
                text_input::Style {
                    background: Background::Color(Color::TRANSPARENT),
                    border: Border { color: border_color, width: 0.0, radius: 0.0.into() },
                    icon: input_palette.muted, placeholder: input_palette.muted,
                    value: input_palette.text, selection: input_palette.accent,
                }
            });

        let clear_control: Element<'_, Message> = if self.query.is_empty() {
            space().width(Length::Fixed(18.0)).into()
        } else {
            let p = palette;
            button(text("×").font(UI_FONT).size(18).color(p.muted))
                .on_press(Message::ClearQuery).padding([3, 7])
                .style(move |_, status| button_style(status, p.hover.scale_alpha(0.0), p.text))
                .into()
        };

        let p = palette;
        let gear_glyph = container(text("⚙").font(UI_FONT).size(16).color(p.muted))
            .width(Length::Fixed(30.0))
            .height(Length::Fixed(30.0))
            .center(30.0);
        let settings_control: Element<'_, Message> = button(gear_glyph)
            .on_press(Message::ToggleSettings)
            .width(Length::Fixed(34.0))
            .height(Length::Fixed(34.0))
            .padding(0)
            .style(move |_, status| {
                let bg = if status == button::Status::Hovered || status == button::Status::Pressed {
                    p.hover
                } else { Color::TRANSPARENT };
                button_style(status, bg, p.text)
            })
            .into();

        let search_row = row![text("⌕").font(UI_FONT).size(24).color(palette.muted), search_input, clear_control, settings_control]
            .spacing(9).align_y(alignment::Vertical::Center);

        let search_surface = widget::mouse_area(
            container(search_row).width(Length::Fill).padding([9, 14])
                .style(move |_| container_style(palette.surface, palette.border, 13.0)),
        )
        .on_press(Message::DragWindow)
        .interaction(iced::mouse::Interaction::Grab);

        let mut content = column![search_surface].width(Length::Fill).spacing(spec.gap);

        if self.settings_open || settings_t > 0.01 {
            let alpha = settings_t.max(0.04);
            let muted = palette.muted.scale_alpha(alpha);
            let mut themes = row![].spacing(5);
            for preset in ThemePreset::ALL {
                let chosen = preset == self.theme;
                let p = palette;
                let chip = button(text(preset.label()).font(UI_FONT).size(11)
                    .color(if chosen { p.text.scale_alpha(alpha) } else { muted }))
                    .on_press(Message::SetTheme(preset)).padding([6, 8])
                    .style(move |_, status| {
                        let bg = if chosen { p.selected.scale_alpha(alpha) }
                            else if status == button::Status::Hovered { p.hover.scale_alpha(alpha) }
                            else { p.surface.scale_alpha(alpha * 0.65) };
                        button_style(status, bg, p.text.scale_alpha(alpha))
                    });
                themes = themes.push(chip);
            }
            let mut layouts = row![].spacing(5);
            for style in LayoutStyle::ALL {
                let chosen = style == self.layout;
                let p = palette;
                let chip = button(text(style.label()).font(UI_FONT).size(11)
                    .color(if chosen { p.text.scale_alpha(alpha) } else { muted }))
                    .on_press(Message::SetLayout(style)).padding([9, 13])
                    .style(move |_, status| {
                        let bg = if chosen { p.selected.scale_alpha(alpha) }
                            else if status == button::Status::Hovered { p.hover.scale_alpha(alpha) }
                            else { p.surface.scale_alpha(alpha * 0.65) };
                        button_style(status, bg, p.text.scale_alpha(alpha))
                    });
                layouts = layouts.push(chip);
            }
            let settings_panel = column![
                text("THEME").font(UI_FONT).size(10).color(muted),
                themes,
                text("LAYOUT").font(UI_FONT).size(10).color(muted),
                layouts,
            ].spacing(9);

            content = content.push(
                container(settings_panel).width(Length::Fill).padding([12, 14])
                    .style(move |_| container_style(palette.surface.scale_alpha(alpha), palette.border.scale_alpha(alpha), 11.0)),
            );
        }

        if !self.query.trim().is_empty() {
            if self.indexing {
                content = content.push(container(text("Finding applications…").font(UI_FONT).size(13)
                    .color(palette.muted.scale_alpha(results_t.max(0.15)))).padding([10, 11]));
            } else if self.filtered.is_empty() {
                content = content.push(container(text("No matching applications").font(UI_FONT).size(13)
                    .color(palette.muted.scale_alpha(results_t.max(0.15)))).padding([10, 11]));
            } else {
                let mut results = column![].width(Length::Fill).spacing(3);
                let start = self.visible_start();
                let end = self.filtered.len().min(start + spec.max_results);
                for position in start..end {
                    let app_index = self.filtered[position];
                    let app = &self.apps[app_index];
                    let distance = (animated_selection - position as f32).abs();
                    let selected_weight = (1.0 - distance).clamp(0.0, 1.0);
                    let row_bg = lerp_color(palette.surface, palette.selected, selected_weight);
                    let p = palette;
                    let icon_element: Element<'_, Message> =
                        if let Some(handle) = app.icon_handle.as_ref() {
                            image(handle.clone()).width(Length::Fixed(spec.icon_size))
                                .height(Length::Fixed(spec.icon_size))
                                .content_fit(iced::ContentFit::ScaleDown)
                                .filter_method(image::FilterMethod::Linear).into()
                        } else {
                            container(text("◈").font(UI_FONT).size(spec.icon_size * 0.68).color(p.muted))
                                .width(Length::Fixed(spec.icon_size))
                                .height(Length::Fixed(spec.icon_size)).center(spec.icon_size)
                                .style(move |_| container_style(p.hover, Color::TRANSPARENT, 8.0)).into()
                        };
                    let row_content = row![
                        icon_element,
                        text(app.name.as_str()).font(UI_FONT).size(spec.text_size)
                            .color(palette.text.scale_alpha(results_t.max(0.3))),
                        space().width(Length::Fill),
                    ].spacing(spec.gap + 3.0).align_y(alignment::Vertical::Center);
                    let result = button(row_content).width(Length::Fill)
                        .padding(spec.row_padding).on_press(Message::Launch(position))
                        .style(move |_, status| {
                            let bg = if status == button::Status::Hovered || status == button::Status::Pressed {
                                lerp_color(p.hover, row_bg, 0.35)
                            } else { row_bg };
                            button_style(status, bg.scale_alpha(results_t.max(0.3)), p.text)
                        });
                    results = results.push(result);
                }
                content = content.push(container(results).width(Length::Fill).padding([2, 0]));
            }
        }

        container(content).width(Length::Fill).height(Length::Fill).padding(12)
            .style(move |_| container_style(palette.background, Color::TRANSPARENT, 0.0))
            .into()
    }
}

fn container_style(background: Color, border_color: Color, radius: f32) -> container::Style {
    container::Style {
        text_color: None,
        background: Some(Background::Color(background)),
        border: Border {
            color: border_color,
            width: if border_color == Color::TRANSPARENT { 0.0 } else { 1.0 },
            radius: radius.into(),
        },
        ..Default::default()
    }
}

fn button_style(_status: button::Status, background: Color, text_color: Color) -> button::Style {
    button::Style {
        background: Some(Background::Color(background)),
        text_color,
        border: Border {
            color: Color::TRANSPARENT,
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

fn preferences_file() -> Option<PathBuf> {
    let app_data = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(app_data).join("LATCH").join("preferences.txt"))
}
fn load_preferences() -> (ThemePreset, LayoutStyle) {
    let Some(path) = preferences_file() else { return (ThemePreset::Graphite, LayoutStyle::Standard); };
    let Ok(contents) = fs::read_to_string(path) else { return (ThemePreset::Graphite, LayoutStyle::Standard); };
    let mut theme = ThemePreset::Graphite;
    let mut layout = LayoutStyle::Standard;
    for line in contents.lines() {
        if let Some((key, value)) = line.split_once('=') {
            match key.trim() {
                "theme" => theme = ThemePreset::parse(value.trim()).unwrap_or(theme),
                "layout" => layout = LayoutStyle::parse(value.trim()).unwrap_or(layout),
                _ => {}
            }
        }
    }
    (theme, layout)
}
fn save_preferences(theme: ThemePreset, layout: LayoutStyle) {
    let Some(path) = preferences_file() else { return; };
    let Some(parent) = path.parent() else { return; };
    if fs::create_dir_all(parent).is_ok() {
        let contents = format!("theme={}\nlayout={}\n", theme.key(), layout.key());
        let _ = fs::write(path, contents);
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
        size: Size::new(680.0, 76.0),
        position: window::Position::SpecificWith(initial_window_position),
        min_size: Some(Size::new(600.0, 70.0)),
        max_size: Some(Size::new(840.0, 520.0)),
        visible: true,
        resizable: false,
        closeable: true,
        minimizable: true,
        decorations: false,
        transparent: false,
        blur: false,
        level: window::Level::Normal,
        icon: Some(
            window::icon::from_rgba(
                include_bytes!(concat!(env!("OUT_DIR"), "/latch-32.rgba")).to_vec(),
                32,
                32,
            )
            .expect("embedded LATCH icon must be valid RGBA"),
        ),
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
