#[cfg(not(target_os = "macos"))]
compile_error!("This application currently targets macOS only.");

use jiff::ZonedDateTime;
use jiff::civil::Date;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObject};
use objc2::{AllocAnyThread, DefinedClass, Encode, Encoding, class, define_class, msg_send, sel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{ElementState, Event, StartCause, WindowEvent};
use tao::event_loop::{
    ControlFlow, EventLoop, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget,
};
use tao::keyboard::{KeyCode, ModifiersState};
use tao::monitor::MonitorHandle;
use tao::platform::macos::{
    ActivationPolicy, EventLoopExtMacOS, WindowBuilderExtMacOS, WindowExtMacOS,
};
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

const POPUP_SCREEN_MARGIN_PT: f64 = 6.0;

// macOS NSWindowCollectionBehavior flags (AppKit/NSWindow.h)
const COLLECTION_BEHAVIOR_CAN_JOIN_ALL_SPACES: usize = 1 << 0;
const COLLECTION_BEHAVIOR_MOVE_TO_ACTIVE_SPACE: usize = 1 << 1;
const COLLECTION_BEHAVIOR_TRANSIENT: usize = 1 << 3;
const COLLECTION_BEHAVIOR_IGNORES_CYCLE: usize = 1 << 6;
const COLLECTION_BEHAVIOR_FULL_SCREEN_AUXILIARY: usize = 1 << 8;

// macOS NSStatusWindowLevel (CGWindowLevelForKey(kCGStatusWindowLevelKey))
const NS_STATUS_WINDOW_LEVEL: isize = 25;

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {
    static NSSystemClockDidChangeNotification: &'static AnyObject;
    static NSSystemTimeZoneDidChangeNotification: &'static AnyObject;
    static NSCalendarDayChangedNotification: &'static AnyObject;
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {
    static NSWorkspaceDidWakeNotification: &'static AnyObject;
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

unsafe impl Encode for CGPoint {
    const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
}

unsafe impl Encode for CGSize {
    const ENCODING: Encoding = Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
}

unsafe impl Encode for CGRect {
    const ENCODING: Encoding = Encoding::Struct("CGRect", &[CGPoint::ENCODING, CGSize::ENCODING]);
}

enum AppEvent {
    ClockTick {
        now: ZonedDateTime,
        day_changed: bool,
        force_refresh: bool,
    },
    LeftClick(Rect),
    Menu(MenuId),
}

struct ClockWakeState {
    track_minutes: bool,
    system_changed: bool,
    shutdown: bool,
}

struct ClockWakeSignal {
    state: Mutex<ClockWakeState>,
    cvar: Condvar,
}

impl ClockWakeSignal {
    fn new(track_minutes: bool) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(ClockWakeState {
                track_minutes,
                system_changed: false,
                shutdown: false,
            }),
            cvar: Condvar::new(),
        })
    }

    fn set_track_minutes(&self, track_minutes: bool) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.track_minutes != track_minutes {
            state.track_minutes = track_minutes;
            self.cvar.notify_all();
        }
    }

    fn notify_system_change(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.system_changed = true;
        self.cvar.notify_all();
    }

    fn shutdown(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.shutdown = true;
        self.cvar.notify_all();
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "GlassCalClockObserver"]
    #[ivars = Arc<ClockWakeSignal>]
    struct ClockObserver;

    impl ClockObserver {
        #[unsafe(method(handleClockNotification:))]
        fn handle_clock_notification(&self, _notification: Option<&AnyObject>) {
            jiff::tz::reset_system_time_zone_cache();
            self.ivars().notify_system_change();
        }
    }
);

impl ClockObserver {
    fn new(signal: Arc<ClockWakeSignal>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(signal);
        unsafe { msg_send![super(this), init] }
    }
}

struct ClockObserverGuard {
    observer: Retained<ClockObserver>,
}

impl ClockObserverGuard {
    fn register(signal: Arc<ClockWakeSignal>) -> Self {
        let observer = ClockObserver::new(signal);
        unsafe {
            let default_center: *mut AnyObject =
                msg_send![class!(NSNotificationCenter), defaultCenter];
            for name in [
                NSSystemClockDidChangeNotification,
                NSSystemTimeZoneDidChangeNotification,
                NSCalendarDayChangedNotification,
            ] {
                let _: () = msg_send![
                    default_center,
                    addObserver: &*observer,
                    selector: sel!(handleClockNotification:),
                    name: name,
                    object: std::ptr::null::<AnyObject>(),
                ];
            }

            let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
            let workspace_center: *mut AnyObject = msg_send![workspace, notificationCenter];
            let _: () = msg_send![
                workspace_center,
                addObserver: &*observer,
                selector: sel!(handleClockNotification:),
                name: NSWorkspaceDidWakeNotification,
                object: std::ptr::null::<AnyObject>(),
            ];
        }
        Self { observer }
    }
}

impl Drop for ClockObserverGuard {
    fn drop(&mut self) {
        unsafe {
            let default_center: *mut AnyObject =
                msg_send![class!(NSNotificationCenter), defaultCenter];
            let _: () = msg_send![default_center, removeObserver: &*self.observer];

            let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
            let workspace_center: *mut AnyObject = msg_send![workspace, notificationCenter];
            let _: () = msg_send![workspace_center, removeObserver: &*self.observer];
        }
    }
}

struct SettingsWindow {
    // Drop GPU/egui/Metal resources before closing the underlying NSWindow.
    renderer: EguiRenderer,
    window: Arc<Window>,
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
        Self { renderer, window }
    }
}

struct App {
    config: Config,
    launch_at_login: bool,
    tray_icon: Option<TrayIcon>,
    _app_menu: Option<Menu>,
    clock_wake: Arc<ClockWakeSignal>,
    _clock_observer: Option<ClockObserverGuard>,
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
        let clock_wake = ClockWakeSignal::new(config.title == TopBarTitle::DateTime);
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
            clock_wake,
            _clock_observer: None,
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
            Event::UserEvent(AppEvent::ClockTick {
                now,
                day_changed,
                force_refresh,
            }) => self.on_clock_tick(now, day_changed, force_refresh),
            Event::UserEvent(AppEvent::LeftClick(rect)) => self.toggle_popup(rect),
            Event::UserEvent(AppEvent::Menu(id)) => self.handle_menu_event(&id, target, cf),
            Event::LoopDestroyed => {
                self.clock_wake.shutdown();
                self._clock_observer = None;
            }
            _ => (),
        }
    }

    fn init_tray(&mut self) {
        let app_menu = build_app_menu();
        app_menu.init_for_nsapp();
        self._app_menu = Some(app_menu);
        self._clock_observer = Some(ClockObserverGuard::register(Arc::clone(&self.clock_wake)));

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

    fn hide_calendar(&mut self) {
        self.modifiers = ModifiersState::empty();
        self.renderer.clear_hover();
        self.window.set_visible(false);
    }

    fn close_settings(&mut self) {
        self.modifiers = ModifiersState::empty();
        self.settings = None;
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
                    self.hide_calendar();
                } else if self
                    .settings
                    .as_ref()
                    .is_some_and(|settings| settings.window.is_focused())
                {
                    self.close_settings();
                }
            }
            MENU_QUIT => {
                self.clock_wake.shutdown();
                *cf = ControlFlow::Exit;
            }
            _ => (),
        }
    }

    fn open_settings(&mut self, target: &EventLoopWindowTarget<AppEvent>) {
        // Hide the calendar popover if it's currently open
        if self.window.is_visible() {
            self.hide_calendar();
        }

        // Sync with live macOS System Settings -> Login Items state
        self.launch_at_login = login_item::is_enabled();

        let gpu = self.renderer.gpu();
        let settings = self.settings.get_or_insert_with(|| {
            SettingsWindow::new(target, gpu, &self.config, self.launch_at_login)
        });

        // Reveal before rendering so NSWindow occlusionState is Visible and wgpu's
        // acquire_texture succeeds synchronously on the very first frame (no blank flash).
        settings.window.set_visible(true);
        settings.window.set_focus();
        settings.renderer.render(|ui| {
            settings_ui::render_settings(ui, &mut self.config, &mut self.launch_at_login);
        });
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
                    self.hide_calendar();
                }
                WindowEvent::Destroyed => {}
                WindowEvent::Focused(false) => {
                    self.last_hidden = Some(Instant::now());
                    self.hide_calendar();
                }
                WindowEvent::KeyboardInput { event, .. }
                    if event.state == ElementState::Pressed =>
                {
                    let cmd = self.modifiers.super_key();
                    match event.physical_key {
                        KeyCode::Escape => self.hide_calendar(),
                        KeyCode::KeyQ if cmd => {
                            self.clock_wake.shutdown();
                            *cf = ControlFlow::Exit;
                        }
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

        let mut close_settings = false;
        if let Some(settings) = &mut self.settings
            && window_id == settings.window.id()
        {
            settings.renderer.handle_window_event(&event);
            match event {
                WindowEvent::CloseRequested => {
                    close_settings = true;
                }
                WindowEvent::Destroyed => {}
                WindowEvent::KeyboardInput { event, .. }
                    if event.state == ElementState::Pressed =>
                {
                    let cmd = self.modifiers.super_key();
                    match event.physical_key {
                        KeyCode::Escape => close_settings = true,
                        KeyCode::KeyW if cmd => close_settings = true,
                        KeyCode::KeyQ if cmd => {
                            self.clock_wake.shutdown();
                            *cf = ControlFlow::Exit;
                        }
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
        if close_settings {
            self.close_settings();
        }
    }

    fn set_month(&mut self, next_month: CalendarMonth) {
        let prev_weeks = self.month.week_count();
        self.month = next_month;
        if self.month.week_count() != prev_weeks {
            resize_calendar_top_anchored(&self.window, self.month.week_count());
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
                    resize_calendar_top_anchored(&self.window, self.month.week_count());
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
        if title_changed {
            self.clock_wake
                .set_track_minutes(self.config.title == TopBarTitle::DateTime);
        }
        if icon_changed || title_changed {
            let now = ZonedDateTime::now();
            self.apply_tray_appearance(&now, icon_changed);
        }

        if self.config.week_start != prev.week_start {
            self.set_month(self.month.set_week_start(self.config.week_start));
        }
    }

    fn apply_day_change(&mut self, now: &ZonedDateTime) {
        let prev_today = self.today;
        self.today = now.date();
        if self.month.is_same_month(prev_today) && !self.month.is_same_month(self.today) {
            self.set_month(self.month.with_date(self.today));
        }
        self.apply_tray_appearance(now, true);
    }

    fn on_clock_tick(&mut self, now: ZonedDateTime, day_changed: bool, force_refresh: bool) {
        if day_changed || now.date() != self.today {
            self.apply_day_change(&now);
            if self.window.is_visible() {
                self.window.request_redraw();
            }
        } else if force_refresh || self.config.title == TopBarTitle::DateTime {
            self.apply_tray_appearance(&now, false);
        }
    }

    fn toggle_popup(&mut self, rect: Rect) {
        if self.window.is_visible() {
            self.last_hidden = None;
            self.hide_calendar();
        } else if let Some(since) = self.last_hidden
            && since.elapsed() < Duration::from_millis(250)
        {
            // Debounce reopen: clicking the tray icon blurs the popover on mouse-down
            // before LeftClick arrives on mouse-up.
            self.last_hidden = None;
        } else {
            self.last_hidden = None;

            // Refresh today immediately in case the Mac just woke past midnight.
            let now = ZonedDateTime::now();
            if now.date() != self.today {
                self.apply_day_change(&now);
            }

            let (x, y) = popup_position(&self.window, rect);
            self.window.set_outer_position(LogicalPosition::new(x, y));

            // Reveal before rendering so NSWindow occlusionState is Visible and the window's
            // backingScaleFactor reflects the target monitor on the very first frame.
            self.window.set_visible(true);
            self.window.set_focus();
            self.renderer.render(|ui| {
                ui::render_calendar(ui, &mut self.month, self.today, &mut self.selected)
            });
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

    register_tray_handlers(tray_proxy, menu_proxy);
    event_loop.set_activation_policy(ActivationPolicy::Accessory);

    let mut app = App::new(&event_loop);
    clock_tick(clock_proxy, Arc::clone(&app.clock_wake));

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

fn sleep_duration_until_next_tick(now: &ZonedDateTime, track_minutes: bool) -> Duration {
    const MIN_SLEEP: Duration = Duration::from_millis(50);

    if track_minutes {
        let secs = 60_u64.saturating_sub(now.second().max(0) as u64);
        let subsec = now.subsec_nanosecond().clamp(0, 999_999_999) as u64;
        let until_minute = Duration::from_secs(secs).saturating_sub(Duration::from_nanos(subsec));
        return until_minute
            .saturating_add(Duration::from_millis(50))
            .max(MIN_SLEEP);
    }

    // DST-aware sleep until next local midnight (+100ms cushion so `now.date()` has rolled over).
    let until_midnight = now
        .tomorrow()
        .and_then(|t| t.start_of_day())
        .ok()
        .and_then(|midnight| Duration::try_from(now.duration_until(&midnight)).ok())
        .filter(|d| !d.is_zero())
        .unwrap_or_else(|| Duration::from_secs(60));

    until_midnight
        .saturating_add(Duration::from_millis(100))
        .max(MIN_SLEEP)
}

fn clock_tick(proxy: EventLoopProxy<AppEvent>, signal: Arc<ClockWakeSignal>) {
    thread::spawn(move || {
        let mut last = ZonedDateTime::now();
        loop {
            let mut state = signal.state.lock().unwrap_or_else(|e| e.into_inner());
            if state.shutdown {
                break;
            }
            if !state.system_changed {
                let sleep_for =
                    sleep_duration_until_next_tick(&ZonedDateTime::now(), state.track_minutes);
                let (guard, _) = signal
                    .cvar
                    .wait_timeout(state, sleep_for)
                    .unwrap_or_else(|e| e.into_inner());
                state = guard;
                if state.shutdown {
                    break;
                }
            }
            let force_refresh = std::mem::replace(&mut state.system_changed, false);
            let track_minutes = state.track_minutes;
            drop(state);

            let now = ZonedDateTime::now();
            let day_changed = now.date() != last.date();
            let minute_changed =
                track_minutes && (now.hour() != last.hour() || now.minute() != last.minute());
            if day_changed || minute_changed || force_refresh {
                last = now.clone();
                if proxy
                    .send_event(AppEvent::ClockTick {
                        now,
                        day_changed,
                        force_refresh,
                    })
                    .is_err()
                {
                    break;
                }
            }
        }
    });
}

fn configure_calendar_ns_window(window: &Window) {
    let ns_window = window.ns_window().cast::<AnyObject>();
    if ns_window.is_null() {
        return;
    }
    let behavior = COLLECTION_BEHAVIOR_CAN_JOIN_ALL_SPACES
        | COLLECTION_BEHAVIOR_TRANSIENT
        | COLLECTION_BEHAVIOR_IGNORES_CYCLE
        | COLLECTION_BEHAVIOR_FULL_SCREEN_AUXILIARY;
    unsafe {
        let _: () = msg_send![ns_window, setCollectionBehavior: behavior];
        let _: () = msg_send![ns_window, setLevel: NS_STATUS_WINDOW_LEVEL];
    }
}

fn configure_settings_ns_window(window: &Window) {
    let ns_window = window.ns_window().cast::<AnyObject>();
    if ns_window.is_null() {
        return;
    }
    unsafe {
        let _: () = msg_send![
            ns_window,
            setCollectionBehavior: COLLECTION_BEHAVIOR_MOVE_TO_ACTIVE_SPACE
        ];
    }
}

fn top_anchored_frame(frame: CGRect, new_width: f64, new_height: f64) -> CGRect {
    let top = frame.origin.y + frame.size.height;
    CGRect {
        origin: CGPoint {
            x: frame.origin.x,
            y: top - new_height,
        },
        size: CGSize {
            width: new_width,
            height: new_height,
        },
    }
}

fn resize_calendar_top_anchored(window: &Window, weeks: usize) {
    let new_width = ui::WINDOW_WIDTH;
    let new_height = ui::window_height(weeks);
    let ns_window = window.ns_window().cast::<AnyObject>();
    if ns_window.is_null() {
        window.set_inner_size(LogicalSize::new(new_width, new_height));
        return;
    }
    unsafe {
        let current: CGRect = msg_send![ns_window, frame];
        let next = top_anchored_frame(current, new_width, new_height);
        let display = Bool::new(window.is_visible());
        let _: () = msg_send![ns_window, setFrame: next, display: display];
    }
}

fn build_calendar_window(event_loop: &EventLoopWindowTarget<AppEvent>, weeks: usize) -> Window {
    let window = WindowBuilder::new()
        .with_inner_size(LogicalSize::new(ui::WINDOW_WIDTH, ui::window_height(weeks)))
        .with_decorations(false)
        .with_transparent(true)
        .with_has_shadow(false)
        .with_always_on_top(true)
        .with_visible(false)
        .build(event_loop)
        .unwrap();
    configure_calendar_ns_window(&window);
    window
}

fn build_settings_window(event_loop: &EventLoopWindowTarget<AppEvent>) -> Window {
    let window = WindowBuilder::new()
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
        .unwrap();
    configure_settings_ns_window(&window);
    window
}

fn monitor_logical_rect(monitor: &MonitorHandle) -> (f64, f64, f64, f64) {
    let scale = monitor.scale_factor().max(1.0);
    let pos = monitor.position();
    let size = monitor.size();
    (
        pos.x as f64 / scale,
        pos.y as f64 / scale,
        size.width as f64 / scale,
        size.height as f64 / scale,
    )
}

fn monitor_under_cursor(window: &Window) -> Option<MonitorHandle> {
    let cursor = window.cursor_position().ok()?;
    let primary_scale = window
        .primary_monitor()
        .map(|m| m.scale_factor().max(1.0))
        .unwrap_or(1.0);
    let lx = cursor.x / primary_scale;
    let ly = cursor.y / primary_scale;
    window.monitor_from_point(lx, ly)
}

fn popup_logical_position(
    rect_logical: (f64, f64, f64, f64),
    monitor_logical: Option<(f64, f64, f64, f64)>,
    popup_width: f64,
    margin: f64,
) -> (f64, f64) {
    let (rx, ry, rw, rh) = rect_logical;
    let ideal_x = rx + rw * 0.5 - popup_width * 0.5;
    let y = ry + rh;

    let Some((mon_left, _, mon_w, _)) = monitor_logical else {
        return (ideal_x, y);
    };

    let min_x = mon_left + margin;
    let max_x = mon_left + mon_w - popup_width - margin;
    let x = if min_x <= max_x {
        ideal_x.clamp(min_x, max_x)
    } else {
        ideal_x
    };
    (x, y)
}

fn popup_position(window: &Window, rect: Rect) -> (f64, f64) {
    let monitor = monitor_under_cursor(window)
        .or_else(|| {
            window.available_monitors().find(|m| {
                let s = m.scale_factor().max(1.0);
                let cx = (rect.position.x + rect.size.width as f64 * 0.5) / s;
                let cy = (rect.position.y + rect.size.height as f64 * 0.5) / s;
                let (left, top, width, height) = monitor_logical_rect(m);
                cx >= left && cx < left + width && cy >= top && cy < top + height
            })
        })
        .or_else(|| window.current_monitor())
        .or_else(|| window.primary_monitor());

    let scale = monitor
        .as_ref()
        .map(|m| m.scale_factor().max(1.0))
        .unwrap_or_else(|| window.scale_factor().max(1.0));

    let rect_logical = (
        rect.position.x / scale,
        rect.position.y / scale,
        rect.size.width as f64 / scale,
        rect.size.height as f64 / scale,
    );
    let mon_logical = monitor.as_ref().map(monitor_logical_rect);

    popup_logical_position(
        rect_logical,
        mon_logical,
        ui::WINDOW_WIDTH,
        POPUP_SCREEN_MARGIN_PT,
    )
}

fn upper_third_logical_position(
    monitor_logical: (f64, f64, f64, f64),
    win_size: (f64, f64),
) -> (f64, f64) {
    let (mon_left, mon_top, mon_w, mon_h) = monitor_logical;
    let (win_w, win_h) = win_size;
    let x = mon_left + (mon_w - win_w) * 0.5;
    let y = mon_top + (mon_h - win_h) * 0.32;
    (x, y)
}

fn center_window_upper_third(window: &Window) {
    let Some(monitor) = monitor_under_cursor(window)
        .or_else(|| window.current_monitor())
        .or_else(|| window.primary_monitor())
    else {
        return;
    };
    let win_scale = window.scale_factor().max(1.0);
    let win_outer = window.outer_size();
    let win_size = (
        win_outer.width as f64 / win_scale,
        win_outer.height as f64 / win_scale,
    );
    let (x, y) = upper_third_logical_position(monitor_logical_rect(&monitor), win_size);
    window.set_outer_position(LogicalPosition::new(x, y));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_logical_position_centers_and_clamps_mixed_dpi() {
        // Secondary 1x monitor placed to the right of a 2x primary: logical [1440, 3360) x [0, 1080).
        // Clicking tray icon at logical x=1800, y=0, w=24, h=24 (which would have overlapped
        // primary's physical [0, 2880) range under physical-coord matching).
        let (x, y) = popup_logical_position(
            (1800.0, 0.0, 24.0, 24.0),
            Some((1440.0, 0.0, 1920.0, 1080.0)),
            ui::WINDOW_WIDTH,
            POPUP_SCREEN_MARGIN_PT,
        );
        assert!((x - (1812.0 - ui::WINDOW_WIDTH * 0.5)).abs() < 1e-6);
        assert!((y - 24.0).abs() < 1e-6);

        // Right-edge clamp on primary display [0, 1440)
        let (x_right, _) = popup_logical_position(
            (1410.0, 0.0, 24.0, 24.0),
            Some((0.0, 0.0, 1440.0, 900.0)),
            ui::WINDOW_WIDTH,
            POPUP_SCREEN_MARGIN_PT,
        );
        assert!((x_right - (1440.0 - ui::WINDOW_WIDTH - POPUP_SCREEN_MARGIN_PT)).abs() < 1e-6);

        // Left-edge clamp on monitor with negative origin [-1920, 0)
        let (x_left, _) = popup_logical_position(
            (-1915.0, 0.0, 20.0, 24.0),
            Some((-1920.0, 0.0, 1920.0, 1080.0)),
            ui::WINDOW_WIDTH,
            POPUP_SCREEN_MARGIN_PT,
        );
        assert!((x_left - (-1920.0 + POPUP_SCREEN_MARGIN_PT)).abs() < 1e-6);
    }

    #[test]
    fn upper_third_logical_position_centers_on_secondary_display() {
        let (x, y) = upper_third_logical_position(
            (1440.0, 0.0, 1920.0, 1080.0),
            (settings_ui::SETTINGS_WIDTH, settings_ui::SETTINGS_HEIGHT),
        );
        assert!((x - (1440.0 + (1920.0 - settings_ui::SETTINGS_WIDTH) * 0.5)).abs() < 1e-6);
        assert!((y - (1080.0 - settings_ui::SETTINGS_HEIGHT) * 0.32).abs() < 1e-6);
    }

    #[test]
    fn top_anchored_frame_keeps_top_edge_fixed_across_week_counts() {
        let h5 = ui::window_height(5);
        let h6 = ui::window_height(6);
        let h4 = ui::window_height(4);

        let initial = CGRect {
            origin: CGPoint {
                x: 1100.0,
                y: 650.0,
            },
            size: CGSize {
                width: ui::WINDOW_WIDTH,
                height: h5,
            },
        };
        let initial_top = initial.origin.y + initial.size.height;

        let grown = top_anchored_frame(initial, ui::WINDOW_WIDTH, h6);
        assert_eq!(grown.origin.x, initial.origin.x);
        assert!(((grown.origin.y + grown.size.height) - initial_top).abs() < 1e-9);
        assert!((grown.origin.y - (initial.origin.y - (h6 - h5))).abs() < 1e-9);

        let shrunk = top_anchored_frame(grown, ui::WINDOW_WIDTH, h4);
        assert_eq!(shrunk.origin.x, initial.origin.x);
        assert!(((shrunk.origin.y + shrunk.size.height) - initial_top).abs() < 1e-9);
        assert!((shrunk.origin.y - (initial.origin.y + (h5 - h4))).abs() < 1e-9);
    }

    #[test]
    fn sleep_duration_aligns_to_minute_and_dst_midnight() {
        // Minute tracking: 14:23:45.250 -> ~14.75s + 50ms = 14.80s
        let t = jiff::civil::date(2026, 5, 10)
            .at(14, 23, 45, 250_000_000)
            .in_tz("America/New_York")
            .unwrap();
        let d_min = sleep_duration_until_next_tick(&t, true);
        assert_eq!(d_min, Duration::from_millis(14_800));

        // Midnight tracking on a normal 24h day at 23:00:00 -> 1h + 100ms
        let late = jiff::civil::date(2026, 5, 10)
            .at(23, 0, 0, 0)
            .in_tz("America/New_York")
            .unwrap();
        let d_mid = sleep_duration_until_next_tick(&late, false);
        assert_eq!(
            d_mid,
            Duration::from_secs(3600) + Duration::from_millis(100)
        );

        // DST spring-forward day (2026-03-08 in New_York is 23 hours long):
        // 00:00:00 -> next midnight is 23h away, not 24h!
        let dst_spring = jiff::civil::date(2026, 3, 8)
            .at(0, 0, 0, 0)
            .in_tz("America/New_York")
            .unwrap();
        let d_spring = sleep_duration_until_next_tick(&dst_spring, false);
        assert_eq!(
            d_spring,
            Duration::from_secs(23 * 3600) + Duration::from_millis(100)
        );

        // DST fall-back day (2026-11-01 in New_York is 25 hours long):
        let dst_fall = jiff::civil::date(2026, 11, 1)
            .at(0, 0, 0, 0)
            .in_tz("America/New_York")
            .unwrap();
        let d_fall = sleep_duration_until_next_tick(&dst_fall, false);
        assert_eq!(
            d_fall,
            Duration::from_secs(25 * 3600) + Duration::from_millis(100)
        );
    }

    #[test]
    fn cg_rect_encoding_matches_appkit() {
        assert_eq!(
            CGRect::ENCODING.to_string(),
            "{CGRect={CGPoint=dd}{CGSize=dd}}"
        );
    }
}
