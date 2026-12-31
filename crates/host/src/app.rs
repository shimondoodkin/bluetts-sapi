//! The tray icon and the settings window. Speech does not depend on either.

use std::{
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Instant,
};

use bluetts_host::{preview, server::Service};
use tauri::{
    AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};

use crate::commands::{self, Helper};
use bluetts_host::take;

const WINDOW: &str = "settings";

/// Asks for the window, before or after the app is up.
#[derive(Default)]
pub struct Window {
    app: OnceLock<AppHandle>,
    wanted: AtomicBool,
}

impl Window {
    pub fn show(&self, service: &Service) {
        match self.app.get() {
            Some(app) => open(app.clone(), service.clone()),
            None => {
                self.wanted.store(true, Ordering::SeqCst);
                // The app may have come up meanwhile and not seen the wish.
                if let Some(app) = self.app.get()
                    && self.wanted.swap(false, Ordering::SeqCst)
                {
                    open(app.clone(), service.clone());
                }
            }
        }
    }
}

/// Opens the window, or brings the open one forward. On its own thread:
/// Windows deadlocks when a window is made from inside an event.
fn open(app: AppHandle, service: Service) {
    thread::spawn(move || {
        if let Some(window) = app.get_webview_window(WINDOW) {
            let _ = window.unminimize();
            let _ = window.set_focus();
            return;
        }
        let built = WebviewWindowBuilder::new(&app, WINDOW, WebviewUrl::App("index.html".into()))
            .title("BlueTTS SAPI")
            .inner_size(760.0, 680.0)
            .center()
            .visible(false)
            .build();
        match built {
            Ok(window) => {
                near_top(&window);
                let _ = window.show();
                let _ = window.set_focus();
                // The helper stays while the window is open.
                service.lifetime.lock().unwrap_or_else(std::sync::PoisonError::into_inner).busy();
                window.on_window_event(move |event| {
                    if let WindowEvent::Destroyed = event {
                        preview::stop();
                        // The user's voice is not left behind.
                        let _ = take::drop_take(&service.home);
                        service
                            .lifetime
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .idle(Instant::now());
                    }
                });
            }
            Err(e) => eprintln!("cannot open the settings window: {e}"),
        }
    });
}

/// Keeps the window's place across the screen and moves it up: centred, it
/// opens too low.
fn near_top(window: &tauri::WebviewWindow) {
    const BELOW_THE_EDGE: i32 = 20;
    if let (Ok(Some(monitor)), Ok(at)) = (window.current_monitor(), window.outer_position()) {
        let top = monitor.position().y + BELOW_THE_EDGE;
        let _ = window.set_position(tauri::PhysicalPosition::new(at.x, top));
    }
}

fn tray(app: &AppHandle, service: &Service) -> tauri::Result<()> {
    let settings = MenuItem::with_id(app, "settings", "Settings", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&settings, &quit])?;
    let (on_menu, on_click) = (service.clone(), service.clone());
    let mut tray = TrayIconBuilder::new()
        .tooltip("BlueTTS SAPI")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| match event.id.as_ref() {
            "settings" => open(app.clone(), on_menu.clone()),
            "quit" => {
                let _ = take::drop_take(&on_menu.home);
                app.exit(0)
            }
            _ => {}
        })
        .on_tray_icon_event(move |tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                open(tray.app_handle().clone(), on_click.clone());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

/// Runs the tray until Quit, or until `serving` returns. An error means there
/// is no app, and the caller goes on serving without one.
pub fn run(
    window: Arc<Window>,
    helper: Helper,
    serving: thread::JoinHandle<()>,
) -> Result<(), (tauri::Error, thread::JoinHandle<()>)> {
    let service = helper.service.clone();
    let builder = tauri::Builder::default().manage(helper).invoke_handler(tauri::generate_handler![
        commands::voices,
        commands::notice,
        commands::built_in,
        commands::set_enabled,
        commands::rename,
        commands::set_speed,
        commands::set_latin,
        commands::delete,
        commands::pick_recording,
        commands::add_voice,
        commands::preview_voice,
        commands::stop_preview,
        commands::save_take,
        commands::play_take,
        commands::drop_take,
        commands::get_settings,
        commands::set_settings,
        commands::run_modes,
        commands::test_speed,
        commands::run_trouble,
    ]);
    let app = match builder.build(tauri::generate_context!()) {
        Ok(app) => app,
        Err(e) => return Err((e, serving)),
    };
    let handle = app.handle().clone();
    if let Err(e) = tray(&handle, &service) {
        eprintln!("no tray icon: {e}");
    }
    let _ = window.app.set(handle.clone());
    if window.wanted.swap(false, Ordering::SeqCst) {
        open(handle.clone(), service);
    }
    thread::spawn(move || {
        let _ = serving.join();
        handle.exit(0);
    });
    app.run(|_, event| {
        // Closing the window leaves the helper running.
        if let RunEvent::ExitRequested { code: None, api, .. } = event {
            api.prevent_exit();
        }
    });
    Ok(())
}
