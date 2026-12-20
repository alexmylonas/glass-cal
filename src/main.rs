use core::time;
use jiff::ZonedDateTime;
use jiff::civil::Date;
use std::sync::Arc;
use std::thread;
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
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

fn main() {
    run_app();
}

fn run_app() {
    let mut tray_icon: Option<TrayIcon> = None;
    let mut event_loop = EventLoopBuilder::<AppEvent>::with_user_event().build();

    let proxy = event_loop.create_proxy();
    let tray_proxy = event_loop.create_proxy();

    let mut month = CalendarMonth::new();
    let mut today = ZonedDateTime::now().date();

    let window = Arc::new(build_window(&event_loop, month.week_count()));
    let mut renderer = EguiRenderer::new(Arc::clone(&window), ui::CORNER_RADIUS);
    let mut warmup_month = month;
    renderer.warmup(|ui| ui::render_calendar(ui, &mut warmup_month, today));

    day_change_check(proxy);
    tray_clicks(tray_proxy);
    event_loop.set_activation_policy(ActivationPolicy::Accessory);

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        handle_event(
            control_flow,
            event,
            &mut tray_icon,
            &window,
            &mut renderer,
            &mut month,
            &mut today,
        );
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

fn handle_event(
    cf: &mut ControlFlow,
    event: Event<'_, AppEvent>,
    tray_icon: &mut Option<TrayIcon>,
    window: &Window,
    renderer: &mut EguiRenderer,
    month: &mut CalendarMonth,
    today: &mut Date,
) {
    match event {
        Event::NewEvents(StartCause::Init) => {
            let title = ZonedDateTime::now().strftime("%a %b %d").to_string();
            *tray_icon = Some(TrayIconBuilder::new().with_title(title).build().unwrap());
        }
        Event::WindowEvent { event, .. } => {
            renderer.handle_window_event(&event);
            match event {
                WindowEvent::CloseRequested => {
                    println!("The close button was pressed, stopping");
                    *cf = ControlFlow::Exit;
                }
                WindowEvent::Focused(false) => {
                    window.set_visible(false);
                }
                _ => {
                    window.request_redraw();
                }
            }
        }
        Event::RedrawRequested(_) => {
            let prev_month = *month;
            renderer.render(|ui| ui::render_calendar(ui, month, *today));
            if *month != prev_month {
                if month.week_count() != prev_month.week_count() {
                    window.set_inner_size(LogicalSize::new(
                        ui::WINDOW_WIDTH,
                        ui::window_height(month.week_count()),
                    ));
                }
                window.request_redraw();
            }
        }
        Event::UserEvent(AppEvent::DateChanged(new_date)) => {
            println!("New tick: {new_date}");
            *today = new_date.date();
            if let Some(tray) = tray_icon {
                tray.set_title(Some(new_date.strftime("%a %b %d").to_string()));
            }
            window.request_redraw();
        }
        Event::UserEvent(AppEvent::LeftClick(tray_icon_event)) => {
            println!("Left Click: {tray_icon_event:?}");
            if window.is_visible() {
                window.set_visible(false);
            } else {
                let win_width = window.outer_size().width as f64;
                let x = tray_icon_event.position.x + (tray_icon_event.size.width as f64 / 2.0)
                    - (win_width / 2.0);
                let y = tray_icon_event.position.y + tray_icon_event.size.height as f64;

                window.set_outer_position(PhysicalPosition::new(x, y));
                window.set_visible(true);
                window.set_focus();
                window.request_redraw();
            }
        }
        Event::UserEvent(AppEvent::RightClick(tray_icon_event)) => {
            println!("Right Click: {tray_icon_event:?}");
        }
        _ => (),
    }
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
