//! The main window and the small panel above the tray icon.
//!
//! Both are thrown away when they close, because an open page takes over 100 MB of memory.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use tauri::{
    AppHandle, DragDropEvent, Emitter, LogicalSize, Manager, PhysicalPosition, State, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder, WindowEvent,
    menu::{Menu, MenuItem},
    window::Color,
};

use crate::{
    app::{App, Shared},
    store::{Language, Theme},
    system,
    text::{self, TEXT},
};

pub const TRAY: &str = "tray";
const MAIN: &str = "main";
const PANEL: &str = "panel";
const HISTORY: &str = "clips";
const PANEL_WIDTH: f64 = 340.0;
/// Between the panel and the edge of the screen, like the flyouts of Windows.
const GAP: f64 = 12.0;
const HISTORY_SIZE: (f64, f64) = (400.0, 520.0);

/// Where the tray icon is, and when the panel closed by itself.
static ANCHOR: Mutex<Option<PhysicalPosition<f64>>> = Mutex::new(None);
static CLOSED: Mutex<Option<Instant>> = Mutex::new(None);
/// The panel stays open, so that files can be dropped on it.
static PINNED: AtomicBool = AtomicBool::new(false);

pub fn any_open(app: &AppHandle) -> bool {
    !app.webview_windows().is_empty()
}

/// Whether the person has this notification in front of them.
pub fn is_reading(handle: &AppHandle, id: &str, app: &App) -> bool {
    let window = handle.get_webview_window(MAIN);
    window.is_some_and(|window| window.is_focused().unwrap_or(false)) && app.has_open(id)
}

pub fn show_main(app: &Arc<App>) {
    let app = app.clone();
    // Windows may only be made on the main thread, and never from inside an event handler.
    let handle = app.handle.clone();
    let _ = handle.run_on_main_thread(move || {
        if let Some(window) = app.handle.get_webview_window(MAIN) {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
            return;
        }
        tauri::async_runtime::spawn_blocking(move || {
            if let Err(err) = build_main(&app) {
                tracing::error!("no window: {err}");
            }
        });
    });
}

fn build_main(app: &Arc<App>) -> tauri::Result<()> {
    let window = builder(app, MAIN, "index.html")
        .inner_size(1010.0, 708.0)
        .min_inner_size(720.0, 520.0)
        .center()
        .build()?;
    let app = app.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            app.nobody_reads();
            app.shelf_open.store(false, Ordering::Relaxed);
            app.folder_open.lock().unwrap().take();
        }
        take_files(&app, event, true);
    });
    Ok(())
}

fn take_files(app: &Arc<App>, event: &WindowEvent, main: bool) {
    if let WindowEvent::DragDrop(drop) = event {
        let over = matches!(
            drop,
            DragDropEvent::Enter { .. } | DragDropEvent::Over { .. }
        );
        if !matches!(drop, DragDropEvent::Over { .. }) {
            let _ = app.handle.emit("drag", over);
        }
        if let DragDropEvent::Drop { paths, .. } = drop {
            let folder = app.folder_open.lock().unwrap().clone();
            if main && app.shelf_open.load(Ordering::Relaxed) {
                app.shelve_files(paths.clone());
            } else if let Some((device, folder)) = folder.filter(|_| main) {
                app.send_files_into(device, paths.clone(), &folder);
            } else {
                app.send_to_target(paths.clone());
            }
        }
    }
}

/// Next to the tray icon, or where that usually is.
pub fn toggle_panel(app: &Arc<App>, icon: Option<PhysicalPosition<f64>>) {
    *ANCHOR.lock().unwrap() = icon;
    if let Some(panel) = app.handle.get_webview_window(PANEL) {
        let _ = panel.destroy();
        return;
    }
    // The click that closed it by taking the focus away must not open it again.
    let closed = CLOSED.lock().unwrap().take();
    if closed.is_some_and(|at| at.elapsed() < Duration::from_millis(400)) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(err) = build_panel(&app) {
            tracing::error!("no panel: {err}");
        }
    });
}

fn build_panel(app: &Arc<App>) -> tauri::Result<()> {
    let window = builder(app, PANEL, "panel.html")
        .inner_size(PANEL_WIDTH, 300.0)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .build()?;
    PINNED.store(false, Ordering::Relaxed);
    let drops = app.clone();
    window.on_window_event(move |event| take_files(&drops, event, false));
    close_when_left(&window);
    Ok(())
}

#[tauri::command]
pub fn pin_panel(on: bool) {
    PINNED.store(on, Ordering::Relaxed);
}

/// Like the flyouts of Windows.
fn close_when_left(window: &WebviewWindow) {
    let panel = window.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Focused(false) = event {
            let panel = panel.clone();
            tauri::async_runtime::spawn(async move {
                // The page inside takes the focus from its own window, which is no reason to go.
                tokio::time::sleep(Duration::from_millis(80)).await;
                let visible = panel.is_visible().unwrap_or(false);
                let front = panel
                    .hwnd()
                    .is_ok_and(|window| system::is_in_front(window.0));
                let stays = panel.label() == PANEL && PINNED.load(Ordering::Relaxed);
                if visible && !front && !stays {
                    if panel.label() == PANEL {
                        *CLOSED.lock().unwrap() = Some(Instant::now());
                    }
                    let _ = panel.destroy();
                }
            });
        }
    });
}

// ---- The clipboard history ----

pub fn toggle_history(app: &Arc<App>) {
    if app.handle.get_webview_window(HISTORY).is_some() {
        return close_history(app);
    }
    app.before
        .store(system::window_in_front(), Ordering::Relaxed);
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let built = builder(&app, HISTORY, "clips.html")
            .inner_size(HISTORY_SIZE.0, HISTORY_SIZE.1)
            .resizable(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .build();
        match built {
            Ok(window) => close_when_left(&window),
            Err(err) => tracing::error!("no history: {err}"),
        }
    });
}

#[tauri::command]
pub fn open_history(app: Shared<'_>) {
    toggle_history(&app);
}

pub fn close_history(app: &App) {
    if let Some(window) = app.handle.get_webview_window(HISTORY) {
        let _ = window.destroy();
    }
}

pub fn tray_menu(handle: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let open = MenuItem::with_id(handle, "open", TEXT.open, true, None::<&str>)?;
    let quit = MenuItem::with_id(handle, "quit", TEXT.quit, true, None::<&str>)?;
    Menu::with_items(handle, &[&open, &quit])
}

/// The pages get their language when they open, so all of them open anew.
#[tauri::command]
pub async fn set_language(app: Shared<'_>, language: Language) -> Result<(), ()> {
    app.change(|settings| settings.language = language);
    text::speak(language);
    if system::is_in_explorer()
        && let Err(err) = system::set_in_explorer(true)
    {
        tracing::warn!("explorer keeps its words: {err:#}");
    }
    let app = app.inner().clone();
    let handle = app.handle.clone();
    let _ = handle.run_on_main_thread(move || {
        let menu = tray_menu(&app.handle);
        if let (Some(tray), Ok(menu)) = (app.handle.tray_by_id(TRAY), menu) {
            let _ = tray.set_menu(Some(menu));
        }
        for window in app.handle.webview_windows().values() {
            let _ = window.destroy();
        }
        tauri::async_runtime::spawn(async move {
            // The old one has to be gone before there can be another of the same name.
            for _ in 0..50 {
                if !any_open(&app.handle) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
            show_main(&app);
        });
    });
    Ok(())
}

/// Where the mouse is, but never over the edge of the screen.
fn place_history(window: &WebviewWindow) -> tauri::Result<()> {
    let mouse = window.cursor_position()?;
    let monitor = match window.monitor_from_point(mouse.x, mouse.y)? {
        Some(monitor) => monitor,
        None => return window.center(),
    };
    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    let (left, top) = (f64::from(area.position.x), f64::from(area.position.y));
    let (width, height) = (f64::from(area.size.width), f64::from(area.size.height));
    let (w, h, gap) = (HISTORY_SIZE.0 * scale, HISTORY_SIZE.1 * scale, GAP * scale);
    let x = mouse.x.min(left + width - w - gap).max(left + gap);
    let y = mouse.y.min(top + height - h - gap).max(top + gap);
    window.set_position(PhysicalPosition::new(x, y))
}

fn builder<'a>(
    app: &'a Arc<App>,
    label: &str,
    page: &str,
) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    let ground = match app.theme() {
        Theme::Light => Color(0xeb, 0xea, 0xe6, 0xff),
        Theme::Dark | Theme::System => Color(0x13, 0x13, 0x12, 0xff),
    };
    WebviewWindowBuilder::new(&app.handle, label, WebviewUrl::App(page.into()))
        .title("Airtwine")
        .decorations(false)
        .shadow(true)
        .background_color(ground)
        // Shown by `ready` once there is something to see.
        .visible(false)
        .initialization_script(format!("window.TURKISH = {};", text::is_turkish()))
        .data_directory(app.store.web_data())
}

#[tauri::command]
pub fn ready(window: WebviewWindow, height: Option<f64>) -> tauri::Result<()> {
    if let Some(height) = height {
        place_panel(&window, height)?;
    }
    if window.label() == HISTORY {
        place_history(&window)?;
    }
    if !window.is_visible()? {
        window.show()?;
        window.set_focus()?;
    }
    Ok(())
}

fn place_panel(window: &WebviewWindow, height: f64) -> tauri::Result<()> {
    let anchor = *ANCHOR.lock().unwrap();
    let under = match anchor {
        Some(at) => window.monitor_from_point(at.x, at.y)?,
        None => None,
    };
    let monitor = match under {
        Some(monitor) => Some(monitor),
        None => window.primary_monitor()?,
    };
    let Some(monitor) = monitor else {
        return Ok(());
    };
    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    let (left, top) = (f64::from(area.position.x), f64::from(area.position.y));
    let (width, room) = (f64::from(area.size.width), f64::from(area.size.height));
    let height = height.min(room / scale - 2.0 * GAP).max(120.0);
    let (w, h, gap) = (PANEL_WIDTH * scale, height * scale, GAP * scale);
    let anchor = anchor.unwrap_or(PhysicalPosition::new(f64::MAX, f64::MAX));
    // The taskbar can be at any edge, so stay next to the icon but inside the free area.
    let x = (anchor.x - w / 2.0)
        .min(left + width - w - gap)
        .max(left + gap);
    let y = (anchor.y - h / 2.0)
        .min(top + room - h - gap)
        .max(top + gap);
    window.set_size(LogicalSize::new(PANEL_WIDTH, height))?;
    window.set_position(PhysicalPosition::new(x, y))
}

#[tauri::command]
pub fn window_action(window: WebviewWindow, action: &str) -> tauri::Result<()> {
    match action {
        "minimize" => window.minimize(),
        "maximize" if window.is_maximized()? => window.unmaximize(),
        "maximize" => window.maximize(),
        _ => window.destroy(),
    }
}

#[tauri::command]
pub fn open_main(app: State<'_, Arc<App>>) {
    show_main(&app);
}
