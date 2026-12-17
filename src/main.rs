use core::time;
use jiff::ZonedDateTime;
use std::thread::{self};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
use tray_icon::{TrayIcon, TrayIconBuilder};

enum SystemEvent {
    DateChanged(ZonedDateTime),
}

fn main() {
    let now = ZonedDateTime::now();
    let day = now.day();
    let month = now.month();
    let year = now.year();
    let hour = now.hour();
    //  let tz = get_timezone();
    println!("Today is {day} of {month:?}, {year}. Time is {hour} ");

    run_app();
}

fn run_app() {
    let mut now = ZonedDateTime::now();
    //    let (tx, rx) = channel();
    //    day_change_check(tx);

    let mut tray_icon: Option<TrayIcon> = None;
    let mut event_loop = EventLoopBuilder::<SystemEvent>::with_user_event().build();

    let proxy = event_loop.create_proxy();

    day_change_check(proxy);
    event_loop.set_activation_policy(ActivationPolicy::Accessory);
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        handle_event(control_flow, event, &mut tray_icon);
    });
}

fn handle_event(
    cf: &mut ControlFlow,
    event: Event<'_, SystemEvent>,
    tray_icon: &mut Option<TrayIcon>,
) {
    match event {
        Event::NewEvents(StartCause::Init) => {
            let title = ZonedDateTime::now().strftime("%a %b %d").to_string();
            *tray_icon = Some(TrayIconBuilder::new().with_title(title).build().unwrap());
        }

        Event::WindowEvent {
            event: WindowEvent::CloseRequested,
            ..
        } => {
            println!("The close button was pressed, stopping");
            *cf = ControlFlow::Exit
        }
        // Event::MainEventsCleared => {
        // Application update code.
        //
        //
        // Queue a redrawRequested Event
        //    window.request_redraw();
        //}
        Event::RedrawRequested(_) => {
            // Redraw the application
        }
        Event::UserEvent(SystemEvent::DateChanged(new_date)) => {
            println!("New tick: {new_date}");
            if let Some(tray) = tray_icon {
                tray.set_title(Some(new_date.strftime("%a %b %d").to_string()))
            }
        }
        _ => (),
    }
}

fn day_change_check(proxy: EventLoopProxy<SystemEvent>) {
    thread::spawn(move || {
        let mut curr_date = ZonedDateTime::now();
        loop {
            println!("check");
            let now = ZonedDateTime::now();
            if now.date() > curr_date.date() || true {
                curr_date = now;
                if proxy
                    .send_event(SystemEvent::DateChanged(curr_date.clone()))
                    .is_err()
                {
                    break;
                }
            }
            std::thread::sleep(time::Duration::from_secs(1));
        }
    });
}
