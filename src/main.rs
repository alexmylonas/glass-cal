#[cfg(not(target_os = "macos"))]
compile_error!("This application currently targets macOS only.");

use core::time;
use jiff::ZonedDateTime;
use jiff::civil::Date;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event::{ElementState, Event, StartCause, WindowEvent};
use tao::event_loop::{
    ControlFlow, EventLoop, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget,
};
use tao::keyboard::{KeyCode, ModifiersState};
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS, WindowBuilderExtMacOS};
use tao::window::{Window, WindowBuilder, WindowId};
use tray_icon::menu::accelerator::{Accelerator, Code, Modifiers};
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{
    MouseButton::Left, MouseButtonState::Up, Rect, TrayIcon, TrayIconBuilder, TrayIconEvent,
};

mod calendar;
mod config;
mod icon;
mod login_item;
mod renderer;
mod settings_ui;
mod ui;

use calendar::CalendarMonth;
use config::{Config, TopBarTitle};
use renderer::{EguiRenderer, GpuContext};

const MENU_SETTINGS: &str = "settings";
const MENU_CLOSE: &str = "close_window";
const MENU_QUIT: &str = "quit";

enum AppEvent {
    ClockTick {
        now: ZonedDateTime,
        day_changed: bool,
    },
    LeftClick(Rect),
    Menu(MenuId),
}

struct SettingsWindow {
    window: Arc<Window>,
    renderer: EguiRenderer,
}

impl SettingsWindow {
    fn new(
        target: &EventLoopWindowTarget<AppEvent>,
        gpu: GpuContext,
        config: &Config,
        launch_at_login: bool,
    ) -> Self {
        let window = Arc::new(build_settings_window(target));
        center_window_upper_third(&window);
        let mut renderer = EguiRenderer::with_gpu(gpu, Arc::clone(&window), 0.0);
        let mut warmup_config = config.clone();
        let mut warmup_login = launch_at_login;
        renderer.warmup(|ui| {
            settings_ui::render_settings(ui, &mut warmup_config, &mut warmup_login);
        });
        Self { window, renderer }
    }
}

struct App {
    config: Config,
    launch_at_login: bool,
    tray_icon: Option<TrayIcon>,
    _app_menu: Option<Menu>,
    window: Arc<Window>,
    renderer: EguiRenderer,
    settings: Option<SettingsWindow>,
    month: CalendarMonth,
    today: Date,
    selected: Option<Date>,
    last_hidden: Option<Instant>,
    modifiers: ModifiersState,
}

impl App {
    fn new(event_loop: &EventLoop<AppEvent>) -> Self {
        let first_launch = !Config::exists();
        let config = Config::load();
        let launch_at_login = if first_launch && login_item::is_bundled_app() {
            config.save();
            login_item::set_enabled(true)
        } else {
            login_item::is_enabled()
        };
        let month = CalendarMonth::with_week_start(config.week_start);
        let today = ZonedDateTime::now().date();
        let window = Arc::new(build_calendar_window(event_loop, month.week_count()));
        let mut renderer = EguiRenderer::new(Arc::clone(&window), ui::CORNER_RADIUS);
        renderer.warmup(|ui| {
            ui::render_calendar(ui, &mut { month }, today, &mut None);
        });

        Self {
            config,
            launch_at_login,
            tray_icon: None,
            _app_menu: None,
            window,
            renderer,
            settings: None,
            month,
            today,
            selected: None,
            last_hidden: None,
            modifiers: ModifiersState::empty(),
        }
    }

    fn handle_event(
        &mut self,
        target: &EventLoopWindowTarget<AppEvent>,
        cf: &mut ControlFlow,
        event: Event<'_, AppEvent>,
    ) {
        match event {
            Event::NewEvents(StartCause::Init) => self.init_tray(),
            Event::WindowEvent {
                window_id, event, ..
            } => self.handle_window_event(window_id, event, target, cf),
            Event::RedrawRequested(window_id) => self.redraw(window_id),
            Event::UserEvent(AppEvent::ClockTick { now, day_changed }) => {
                self.on_clock_tick(now, day_changed)
            }
            Event::UserEvent(AppEvent::LeftClick(rect)) => self.toggle_popup(rect),
            Event::UserEvent(AppEvent::Menu(id)) => self.handle_menu_event(&id, target, cf),
            _ => (),
        }
    }

    fn init_tray(&mut self) {
        let app_menu = build_app_menu();
        app_menu.init_for_nsapp();
        self._app_menu = Some(app_menu);

        let now = ZonedDateTime::now();
        let menu = build_tray_menu();

        let mut builder = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false);

        if self.config.show_icon {
            builder = builder.with_icon_templated(icon::calendar_icon(now.day()));
        }
        if let Some(title) = self.config.format_title(&now) {
            builder = builder.with_title(title);
        }

        self.tray_icon = Some(builder.build().unwrap());
    }

    fn apply_tray_appearance(&self, now: &ZonedDateTime, update_icon: bool) {
        let Some(tray) = &self.tray_icon else {
            return;
        };

        if update_icon {
            let icon = self
                .config
                .show_icon
                .then(|| icon::calendar_icon(now.day()));
            let _ = tray.set_icon_templated(icon);
        }

        tray.set_title(self.config.format_title(now));
    }

    fn handle_menu_event(
        &mut self,
        id: &MenuId,
        target: &EventLoopWindowTarget<AppEvent>,
        cf: &mut ControlFlow,
    ) {
        match id.as_ref() {
            MENU_SETTINGS => self.open_settings(target),
            MENU_CLOSE => {
                if self.window.is_focused() {
                    self.window.set_visible(false);
                } else if let Some(settings) = &self.settings
                    && settings.window.is_focused()
                {
                    settings.window.set_visible(false);
                }
            }
            MENU_QUIT => *cf = ControlFlow::Exit,
            _ => (),
        }
    }

    fn open_settings(&mut self, target: &EventLoopWindowTarget<AppEvent>) {
        // Hide the calendar popover if it's currently open
        if self.window.is_visible() {
            self.window.set_visible(false);
        }

        // Sync with live macOS System Settings -> Login Items state
        self.launch_at_login = login_item::is_enabled();

        let gpu = self.renderer.gpu();
        let settings = self.settings.get_or_insert_with(|| {
            SettingsWindow::new(target, gpu, &self.config, self.launch_at_login)
        });

        // Paint the first frame onto the Metal layer before revealing so there's no blank glass flash
        settings.renderer.render(|ui| {
            settings_ui::render_settings(ui, &mut self.config, &mut self.launch_at_login);
        });
        settings.window.set_visible(true);
        settings.window.set_focus();
        settings.window.request_redraw();
    }

    fn handle_window_event(
        &mut self,
        window_id: WindowId,
        event: WindowEvent<'_>,
        target: &EventLoopWindowTarget<AppEvent>,
        cf: &mut ControlFlow,
    ) {
        if let WindowEvent::ModifiersChanged(modifiers) = event {
            self.modifiers = modifiers;
        }

        if window_id == self.window.id() {
            self.renderer.handle_window_event(&event);
            match event {
                WindowEvent::CloseRequested => {
                    self.window.set_visible(false);
                }
                WindowEvent::Focused(false) => {
                    self.last_hidden = Some(Instant::now());
                    self.window.set_visible(false);
                }
                WindowEvent::KeyboardInput { event, .. }
                    if event.state == ElementState::Pressed =>
                {
                    let cmd = self.modifiers.super_key();
                    match event.physical_key {
                        KeyCode::Escape => self.window.set_visible(false),
                        KeyCode::KeyQ if cmd => *cf = ControlFlow::Exit,
                        KeyCode::Comma if cmd => self.open_settings(target),
                        KeyCode::ArrowLeft if !cmd => self.set_month(self.month.prev()),
                        KeyCode::ArrowRight if !cmd => self.set_month(self.month.next()),
                        _ if self.window.is_visible() => self.window.request_redraw(),
                        _ => {}
                    }
                }
                _ => {
                    if self.window.is_visible() {
                        self.window.request_redraw();
                    }
                }
            }
            return;
        }

        if let Some(settings) = &mut self.settings
            && window_id == settings.window.id()
        {
            settings.renderer.handle_window_event(&event);
            match event {
                WindowEvent::CloseRequested => {
                    settings.window.set_visible(false);
                }
                WindowEvent::KeyboardInput { event, .. }
                    if event.state == ElementState::Pressed =>
                {
                    let cmd = self.modifiers.super_key();
                    match event.physical_key {
                        KeyCode::Escape => settings.window.set_visible(false),
                        KeyCode::KeyW if cmd => settings.window.set_visible(false),
                        KeyCode::KeyQ if cmd => *cf = ControlFlow::Exit,
                        _ if settings.window.is_visible() => settings.window.request_redraw(),
                        _ => {}
                    }
                }
                _ => {
                    if settings.window.is_visible() {
                        settings.window.request_redraw();
                    }
                }
            }
        }
    }

    fn set_month(&mut self, next_month: CalendarMonth) {
        let prev_weeks = self.month.week_count();
        self.month = next_month;
        if self.month.week_count() != prev_weeks {
            self.window.set_inner_size(LogicalSize::new(
                ui::WINDOW_WIDTH,
                ui::window_height(self.month.week_count()),
            ));
        }
        if self.window.is_visible() {
            self.window.request_redraw();
        }
    }

    fn redraw(&mut self, window_id: WindowId) {
        if window_id == self.window.id() {
            if !self.window.is_visible() {
                return;
            }
            let prev_month = self.month;
            let prev_selected = self.selected;
            self.renderer.render(|ui| {
                ui::render_calendar(ui, &mut self.month, self.today, &mut self.selected)
            });
            if self.month != prev_month || self.selected != prev_selected {
                if self.month.week_count() != prev_month.week_count() {
                    self.window.set_inner_size(LogicalSize::new(
                        ui::WINDOW_WIDTH,
                        ui::window_height(self.month.week_count()),
                    ));
                }
                self.window.request_redraw();
            }
            return;
        }

        if let Some(settings) = &mut self.settings
            && window_id == settings.window.id()
        {
            if !settings.window.is_visible() {
                return;
            }
            let prev_config = self.config.clone();
            let mut change = settings_ui::SettingsChange::default();
            settings.renderer.render(|ui| {
                change =
                    settings_ui::render_settings(ui, &mut self.config, &mut self.launch_at_login);
            });
            if change.config_changed {
                self.on_config_changed(&prev_config);
            }
            if let Some(enabled) = change.login_item_toggled {
                self.launch_at_login = login_item::set_enabled(enabled);
            }
            if (change.config_changed || change.login_item_toggled.is_some())
                && let Some(settings) = &self.settings
                && settings.window.is_visible()
            {
                settings.window.request_redraw();
            }
        }
    }

    fn on_config_changed(&mut self, prev: &Config) {
        self.config.save();

        let icon_changed = self.config.show_icon != prev.show_icon;
        let title_changed = self.config.title != prev.title;
        if icon_changed || title_changed {
            let now = ZonedDateTime::now();
            self.apply_tray_appearance(&now, icon_changed);
        }

        if self.config.week_start != prev.week_start {
            self.set_month(self.month.set_week_start(self.config.week_start));
        }
    }

    fn on_clock_tick(&mut self, now: ZonedDateTime, day_changed: bool) {
        if day_changed {
            let prev_today = self.today;
            self.today = now.date();
            if self.month.is_same_month(prev_today) && !self.month.is_same_month(self.today) {
                self.set_month(self.month.with_date(self.today));
            }
            self.apply_tray_appearance(&now, true);
            if self.window.is_visible() {
                self.window.request_redraw();
            }
        } else if self.config.title == TopBarTitle::DateTime {
            self.apply_tray_appearance(&now, false);
        }
    }

    fn toggle_popup(&mut self, rect: Rect) {
        if self.window.is_visible() {
            self.last_hidden = None;
            self.window.set_visible(false);
        } else if let Some(since) = self.last_hidden
            && since.elapsed() < Duration::from_millis(250)
        {
            // Debounce reopen: clicking the tray icon blurs the popover on mouse-down
            // before LeftClick arrives on mouse-up.
            self.last_hidden = None;
        } else {
            self.last_hidden = None;
            let x = clamped_popup_x(&self.window, rect);
            let y = rect.position.y + rect.size.height as f64;

            self.window.set_outer_position(PhysicalPosition::new(x, y));
            self.renderer.render(|ui| {
                ui::render_calendar(ui, &mut self.month, self.today, &mut self.selected)
            });
            self.window.set_visible(true);
            self.window.set_focus();
            self.window.request_redraw();
        }
    }
}

fn build_app_menu() -> Menu {
    let menu = Menu::new();
    let app_submenu = Submenu::new("GlassCal", true);
    let settings = MenuItem::with_id(
        MENU_SETTINGS,
        "Settings…",
        true,
        Some(Accelerator::new(Modifiers::META, Code::Comma)),
    );
    let close = MenuItem::with_id(
        MENU_CLOSE,
        "Close Window",
        true,
        Some(Accelerator::new(Modifiers::META, Code::KeyW)),
    );
    let quit = MenuItem::with_id(
        MENU_QUIT,
        "Quit",
        true,
        Some(Accelerator::new(Modifiers::META, Code::KeyQ)),
    );
    let _ = app_submenu.append_items(&[
        &settings,
        &PredefinedMenuItem::separator(),
        &close,
        &PredefinedMenuItem::separator(),
        &quit,
    ]);
    let _ = menu.append(&app_submenu);
    menu
}

fn build_tray_menu() -> Menu {
    let menu = Menu::new();
    let settings = MenuItem::with_id(
        MENU_SETTINGS,
        "Settings…",
        true,
        Some(Accelerator::new(Modifiers::META, Code::Comma)),
    );
    let quit = MenuItem::with_id(
        MENU_QUIT,
        "Quit",
        true,
        Some(Accelerator::new(Modifiers::META, Code::KeyQ)),
    );
    let _ = menu.append_items(&[&settings, &PredefinedMenuItem::separator(), &quit]);
    menu
}

fn main() {
    run_app();
}

fn run_app() {
    let mut event_loop = EventLoopBuilder::<AppEvent>::with_user_event().build();

    let clock_proxy = event_loop.create_proxy();
    let tray_proxy = event_loop.create_proxy();
    let menu_proxy = event_loop.create_proxy();

    clock_tick(clock_proxy);
    register_tray_handlers(tray_proxy, menu_proxy);
    event_loop.set_activation_policy(ActivationPolicy::Accessory);

    let mut app = App::new(&event_loop);
    event_loop.run(move |event, target, control_flow| {
        *control_flow = ControlFlow::Wait;
        app.handle_event(target, control_flow, event);
    });
}

fn register_tray_handlers(
    tray_proxy: EventLoopProxy<AppEvent>,
    menu_proxy: EventLoopProxy<AppEvent>,
) {
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: Left,
            button_state: Up,
            rect,
            ..
        } = event
        {
            let _ = tray_proxy.send_event(AppEvent::LeftClick(rect));
        }
    }));

    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        let _ = menu_proxy.send_event(AppEvent::Menu(event.id));
    })));
}

fn clock_tick(proxy: EventLoopProxy<AppEvent>) {
    thread::spawn(move || {
        let mut last = ZonedDateTime::now();
        loop {
            std::thread::sleep(time::Duration::from_secs(1));
            let now = ZonedDateTime::now();
            let day_changed = now.date() != last.date();
            let minute_changed = now.hour() != last.hour() || now.minute() != last.minute();
            if day_changed || minute_changed {
                last = now.clone();
                if proxy
                    .send_event(AppEvent::ClockTick { now, day_changed })
                    .is_err()
                {
                    break;
                }
            }
        }
    });
}

fn build_calendar_window(event_loop: &EventLoopWindowTarget<AppEvent>, weeks: usize) -> Window {
    WindowBuilder::new()
        .with_inner_size(LogicalSize::new(ui::WINDOW_WIDTH, ui::window_height(weeks)))
        .with_decorations(false)
        .with_transparent(true)
        .with_has_shadow(false)
        .with_always_on_top(true)
        .with_visible(false)
        .build(event_loop)
        .unwrap()
}

fn build_settings_window(event_loop: &EventLoopWindowTarget<AppEvent>) -> Window {
    WindowBuilder::new()
        .with_title("GlassCal Settings")
        .with_inner_size(LogicalSize::new(
            settings_ui::SETTINGS_WIDTH,
            settings_ui::SETTINGS_HEIGHT,
        ))
        .with_resizable(false)
        .with_minimizable(false)
        .with_maximizable(false)
        .with_transparent(true)
        .with_titlebar_transparent(true)
        .with_title_hidden(true)
        .with_fullsize_content_view(true)
        .with_visible(false)
        .build(event_loop)
        .unwrap()
}

fn clamped_popup_x(window: &Window, rect: Rect) -> f64 {
    let win_width = window.outer_size().width as f64;
    let ideal_x = rect.position.x + (rect.size.width as f64 / 2.0) - (win_width / 2.0);

    let click_x = rect.position.x + (rect.size.width as f64 / 2.0);
    let click_y = rect.position.y + (rect.size.height as f64 / 2.0);

    let monitor = window
        .available_monitors()
        .find(|m| {
            let pos = m.position();
            let size = m.size();
            let left = pos.x as f64;
            let top = pos.y as f64;
            click_x >= left
                && click_x < left + size.width as f64
                && click_y >= top
                && click_y < top + size.height as f64
        })
        .or_else(|| window.current_monitor())
        .or_else(|| window.primary_monitor());

    let Some(monitor) = monitor else {
        return ideal_x;
    };

    let margin = 6.0 * monitor.scale_factor();
    let mon_left = monitor.position().x as f64 + margin;
    let mon_right = monitor.position().x as f64 + monitor.size().width as f64 - win_width - margin;
    if mon_left <= mon_right {
        ideal_x.clamp(mon_left, mon_right)
    } else {
        ideal_x
    }
}

fn center_window_upper_third(window: &Window) {
    let Some(monitor) = window
        .current_monitor()
        .or_else(|| window.primary_monitor())
    else {
        return;
    };
    let mon_pos = monitor.position();
    let mon_size = monitor.size();
    let win_size = window.outer_size();

    let x = mon_pos.x as f64 + (mon_size.width as f64 - win_size.width as f64) * 0.5;
    let y = mon_pos.y as f64 + (mon_size.height as f64 - win_size.height as f64) * 0.32;
    window.set_outer_position(PhysicalPosition::new(x, y));
}
