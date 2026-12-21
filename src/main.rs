use core::time;
use jiff::ZonedDateTime;
use jiff::civil::Date;
use std::sync::Arc;
use std::thread;
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{
    ControlFlow, EventLoop, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget,
};
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS, WindowBuilderExtMacOS};
use tao::window::{Window, WindowBuilder};
use tray_icon::{
    MouseButton::{Left, Right},
    MouseButtonState::Up,
};
use tray_icon::{Rect, TrayIcon, TrayIconBuilder, TrayIconEvent};

mod calendar;
mod renderer;
mod ui;

use calendar::CalendarMonth;
use renderer::EguiRenderer;

enum AppEvent {
    DateChanged(ZonedDateTime),
    LeftClick(Rect),
    RightClick(Rect),
}
struct App {
    tray_icon: Option<TrayIcon>,
    window: Arc<Window>,
    renderer: EguiRenderer,
    month: CalendarMonth,
    today: Date,
    selected: Option<Date>,
}

impl App {
    fn new(event_loop: &EventLoop<AppEvent>) -> Self {
        let month = CalendarMonth::new();
        let today = ZonedDateTime::now().date();
        let window = Arc::new(build_window(event_loop, month.week_count()));
        let mut renderer = EguiRenderer::new(Arc::clone(&window), ui::CORNER_RADIUS);
        let mut warmup_month = month;
        let mut warmup_selected = None;
        renderer
            .warmup(|ui| ui::render_calendar(ui, &mut warmup_month, today, &mut warmup_selected));

        Self {
            window,
            renderer,
            month,
            today,
            selected: None,
            tray_icon: None,
        }
    }

    fn handle_event(&mut self, cf: &mut ControlFlow, event: Event<'_, AppEvent>) {
        match event {
            Event::NewEvents(StartCause::Init) => {
                let title = ZonedDateTime::now().strftime("%a %b %d").to_string();
                self.tray_icon = Some(TrayIconBuilder::new().with_title(title).build().unwrap());
            }
            Event::WindowEvent { event, .. } => {
                self.renderer.handle_window_event(&event);
                match event {
                    WindowEvent::CloseRequested => {
                        println!("The close button was pressed, stopping");
                        *cf = ControlFlow::Exit;
                    }
                    WindowEvent::Focused(false) => {
                        self.window.set_visible(false);
                    }
                    _ => {
                        self.window.request_redraw();
                    }
                }
            }
            Event::RedrawRequested(_) => {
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
            }
            Event::UserEvent(AppEvent::DateChanged(new_date)) => {
                println!("New tick: {new_date}");
                self.today = new_date.date();
                if let Some(tray) = &self.tray_icon {
                    tray.set_title(Some(new_date.strftime("%a %b %d").to_string()));
                }
                self.window.request_redraw();
            }
            Event::UserEvent(AppEvent::LeftClick(tray_icon_event)) => {
                println!("Left Click: {tray_icon_event:?}");
                if self.window.is_visible() {
                    self.window.set_visible(false);
                } else {
                    let win_width = self.window.outer_size().width as f64;
                    let x = tray_icon_event.position.x + (tray_icon_event.size.width as f64 / 2.0)
                        - (win_width / 2.0);
                    let y = tray_icon_event.position.y + tray_icon_event.size.height as f64;

                    self.window.set_outer_position(PhysicalPosition::new(x, y));
                    self.window.set_visible(true);
                    self.window.set_focus();
                    self.window.request_redraw();
                }
            }
            Event::UserEvent(AppEvent::RightClick(tray_icon_event)) => {
                println!("Right Click: {tray_icon_event:?}");
            }
            _ => (),
        }
    }
}

fn main() {
    run_app();
}

fn run_app() {
    let mut event_loop = EventLoopBuilder::<AppEvent>::with_user_event().build();

    let proxy = event_loop.create_proxy();
    let tray_proxy = event_loop.create_proxy();

    day_change_check(proxy);
    tray_clicks(tray_proxy);
    event_loop.set_activation_policy(ActivationPolicy::Accessory);
    let mut app = App::new(&event_loop);
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        app.handle_event(control_flow, event);
    });
}

fn tray_clicks(t_proxy: EventLoopProxy<AppEvent>) {
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| match event {
        TrayIconEvent::Click {
            button: Left,
            button_state: Up,
            rect,
            ..
        } => {
            let _ = t_proxy.send_event(AppEvent::LeftClick(rect));
        }
        TrayIconEvent::Click {
            button: Right,
            button_state: Up,
            rect,
            ..
        } => {
            let _ = t_proxy.send_event(AppEvent::RightClick(rect));
        }
        _ => (),
    }))
}

fn day_change_check(proxy: EventLoopProxy<AppEvent>) {
    thread::spawn(move || {
        let mut curr_date = ZonedDateTime::now();
        loop {
            let now = ZonedDateTime::now();
            if now.date() > curr_date.date() {
                curr_date = now;
                if proxy
                    .send_event(AppEvent::DateChanged(curr_date.clone()))
                    .is_err()
                {
                    break;
                }
            }
            std::thread::sleep(time::Duration::from_secs(1));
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
