use core::time;
use jiff::ZonedDateTime;
use jiff::civil::Date;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{
    ControlFlow, EventLoop, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget,
};
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS, WindowBuilderExtMacOS};
use tao::window::{Window, WindowBuilder};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{
    MouseButton::Left, MouseButtonState::Up, Rect, TrayIcon, TrayIconBuilder, TrayIconEvent,
};

mod calendar;
mod config;
mod icon;
mod renderer;
mod ui;

use calendar::{CalendarMonth, WeekStart};
use config::{Config, TopBarTitle};
use renderer::EguiRenderer;

const MENU_SHOW_ICON: &str = "show_icon";
const MENU_TITLE_NONE: &str = "title_none";
const MENU_TITLE_DATE: &str = "title_date";
const MENU_TITLE_DATETIME: &str = "title_datetime";
const MENU_WEEK_MONDAY: &str = "week_monday";
const MENU_QUIT: &str = "quit";

enum AppEvent {
    ClockTick {
        now: ZonedDateTime,
        day_changed: bool,
    },
    LeftClick(Rect),
    Menu(MenuId),
}

struct TrayMenuItems {
    show_icon: CheckMenuItem,
    title_none: CheckMenuItem,
    title_date: CheckMenuItem,
    title_datetime: CheckMenuItem,
    week_monday: CheckMenuItem,
}

impl TrayMenuItems {
    fn sync(&self, config: &Config) {
        self.show_icon.set_checked(config.show_icon);
        self.title_none
            .set_checked(config.title == TopBarTitle::None);
        self.title_date
            .set_checked(config.title == TopBarTitle::Date);
        self.title_datetime
            .set_checked(config.title == TopBarTitle::DateTime);
        self.week_monday
            .set_checked(config.week_start == WeekStart::Monday);
    }
}

struct App {
    config: Config,
    tray_icon: Option<TrayIcon>,
    menu_items: Option<TrayMenuItems>,
    window: Arc<Window>,
    renderer: EguiRenderer,
    month: CalendarMonth,
    today: Date,
    selected: Option<Date>,
    last_hidden: Option<Instant>,
}

impl App {
    fn new(event_loop: &EventLoop<AppEvent>) -> Self {
        let config = Config::load();
        let month = CalendarMonth::with_week_start(config.week_start);
        let today = ZonedDateTime::now().date();
        let window = Arc::new(build_window(event_loop, month.week_count()));
        let mut renderer = EguiRenderer::new(Arc::clone(&window), ui::CORNER_RADIUS);
        renderer.warmup(|ui| {
            ui::render_calendar(ui, &mut { month }, today, &mut None);
        });

        Self {
            config,
            tray_icon: None,
            menu_items: None,
            window,
            renderer,
            month,
            today,
            selected: None,
            last_hidden: None,
        }
    }

    fn handle_event(&mut self, cf: &mut ControlFlow, event: Event<'_, AppEvent>) {
        match event {
            Event::NewEvents(StartCause::Init) => self.init_tray(),
            Event::WindowEvent { event, .. } => self.handle_window_event(event, cf),
            Event::RedrawRequested(_) => self.redraw(),
            Event::UserEvent(AppEvent::ClockTick { now, day_changed }) => {
                self.on_clock_tick(now, day_changed)
            }
            Event::UserEvent(AppEvent::LeftClick(rect)) => self.toggle_popup(rect),
            Event::UserEvent(AppEvent::Menu(id)) => self.handle_menu_event(&id, cf),
            _ => (),
        }
    }

    fn init_tray(&mut self) {
        let now = ZonedDateTime::now();
        let (menu, items) = build_tray_menu(&self.config);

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
        self.menu_items = Some(items);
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

    fn handle_menu_event(&mut self, id: &MenuId, cf: &mut ControlFlow) {
        let mut icon_changed = false;
        let mut week_start_changed = false;

        match id.as_ref() {
            MENU_QUIT => {
                *cf = ControlFlow::Exit;
                return;
            }
            MENU_SHOW_ICON => {
                self.config.show_icon = !self.config.show_icon;
                self.config.ensure_visible();
                icon_changed = true;
            }
            MENU_TITLE_NONE => {
                self.config.title = TopBarTitle::None;
                if !self.config.show_icon {
                    self.config.show_icon = true;
                    icon_changed = true;
                }
            }
            MENU_TITLE_DATE => {
                self.config.title = TopBarTitle::Date;
            }
            MENU_TITLE_DATETIME => {
                self.config.title = TopBarTitle::DateTime;
            }
            MENU_WEEK_MONDAY => {
                self.config.week_start = match self.config.week_start {
                    WeekStart::Monday => WeekStart::Sunday,
                    WeekStart::Sunday => WeekStart::Monday,
                };
                week_start_changed = true;
            }
            _ => return,
        }

        self.config.save();
        if let Some(items) = &self.menu_items {
            items.sync(&self.config);
        }

        let now = ZonedDateTime::now();
        self.apply_tray_appearance(&now, icon_changed);

        if week_start_changed {
            let prev_weeks = self.month.week_count();
            self.month = self.month.set_week_start(self.config.week_start);
            if self.month.week_count() != prev_weeks {
                self.window.set_inner_size(LogicalSize::new(
                    ui::WINDOW_WIDTH,
                    ui::window_height(self.month.week_count()),
                ));
            }
            self.window.request_redraw();
        }
    }

    fn handle_window_event(&mut self, event: WindowEvent<'_>, cf: &mut ControlFlow) {
        self.renderer.handle_window_event(&event);
        match event {
            WindowEvent::CloseRequested => {
                println!("The close button was pressed, stopping");
                *cf = ControlFlow::Exit;
            }
            WindowEvent::Focused(false) => {
                self.last_hidden = Some(Instant::now());
                self.window.set_visible(false);
            }
            _ => {
                self.window.request_redraw();
            }
        }
    }

    fn redraw(&mut self) {
        let prev_month = self.month;
        let prev_selected = self.selected;
        self.renderer
            .render(|ui| ui::render_calendar(ui, &mut self.month, self.today, &mut self.selected));
        if self.month != prev_month || self.selected != prev_selected {
            if self.month.week_count() != prev_month.week_count() {
                self.window.set_inner_size(LogicalSize::new(
                    ui::WINDOW_WIDTH,
                    ui::window_height(self.month.week_count()),
                ));
            }
            self.window.request_redraw();
        }
    }

    fn on_clock_tick(&mut self, now: ZonedDateTime, day_changed: bool) {
        if day_changed {
            self.today = now.date();
            self.apply_tray_appearance(&now, true);
            self.window.request_redraw();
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
            // Debouncing visibility, as left click on icon triggers unfocus which sets visibility
            // false, forcing the else
            self.last_hidden = None;
        } else {
            let win_width = self.window.outer_size().width as f64;
            let x = rect.position.x + (rect.size.width as f64 / 2.0) - (win_width / 2.0);
            let y = rect.position.y + rect.size.height as f64;

            self.window.set_outer_position(PhysicalPosition::new(x, y));
            self.window.set_visible(true);
            self.window.set_focus();
            self.window.request_redraw();
        }
    }
}

fn build_tray_menu(config: &Config) -> (Menu, TrayMenuItems) {
    let menu = Menu::new();
    let show_icon = CheckMenuItem::with_id(
        MENU_SHOW_ICON,
        "Show Calendar Icon",
        true,
        config.show_icon,
        None,
    );
    let title_none = CheckMenuItem::with_id(
        MENU_TITLE_NONE,
        "Icon Only",
        true,
        config.title == TopBarTitle::None,
        None,
    );
    let title_date = CheckMenuItem::with_id(
        MENU_TITLE_DATE,
        "Show Date",
        true,
        config.title == TopBarTitle::Date,
        None,
    );
    let title_datetime = CheckMenuItem::with_id(
        MENU_TITLE_DATETIME,
        "Show Date & Time",
        true,
        config.title == TopBarTitle::DateTime,
        None,
    );
    let week_monday = CheckMenuItem::with_id(
        MENU_WEEK_MONDAY,
        "Start Week on Monday",
        true,
        config.week_start == WeekStart::Monday,
        None,
    );
    let quit = MenuItem::with_id(MENU_QUIT, "Quit", true, None);

    let _ = menu.append_items(&[
        &show_icon,
        &PredefinedMenuItem::separator(),
        &title_none,
        &title_date,
        &title_datetime,
        &PredefinedMenuItem::separator(),
        &week_monday,
        &PredefinedMenuItem::separator(),
        &quit,
    ]);

    let items = TrayMenuItems {
        show_icon,
        title_none,
        title_date,
        title_datetime,
        week_monday,
    };
    (menu, items)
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
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        app.handle_event(control_flow, event);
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

fn build_window(event_loop: &EventLoopWindowTarget<AppEvent>, weeks: usize) -> Window {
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
