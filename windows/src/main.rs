//! Airtwine for Windows: lives in the tray and keeps the link to the phone.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod board;
mod browsing;
mod calling;
mod clipboard;
mod clips;
mod commands;
mod control;
mod copying;
mod finding;
mod focus;
mod health;
mod input;
mod items;
mod laser;
mod listening;
mod media;
mod notices;
mod photos;
mod pictures;
mod playing;
mod quiet;
mod shelf;
mod slides;
mod store;
mod system;
mod text;
mod typed;
mod windows;

use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use airtwine_core::{Config, DeviceKind, Node, Reach};
use anyhow::{Context, Result, bail};
use tauri::{
    RunEvent, async_runtime,
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use tracing_subscriber::{filter::Targets, layer::SubscriberExt, util::SubscriberInitExt};

use crate::{
    app::App,
    store::{Choices, Language, Settings, Store, Theme},
    system::Signal,
};

struct Options {
    data: PathBuf,
    /// With its own data, so nothing is changed in Windows for it.
    trial: bool,
    /// Start in the tray, without a window.
    hidden: bool,
    /// What a copy that already runs should do. `--panel` is meant for a keyboard shortcut.
    wish: Signal,
}

fn main() -> Result<()> {
    let options = options()?;
    let data = std::path::absolute(&options.data)?;
    let store = Store::open(data.clone())?;
    if !system::claim_single_instance(&data, &options.wish) {
        return Ok(());
    }
    start_log(&store)?;
    // At the very first start, and again whenever the program has moved.
    if !options.trial
        && (store.settings().is_none() || system::is_in_explorer())
        && let Err(err) = system::set_in_explorer(true)
    {
        tracing::warn!("explorer menu: {err:#}");
    }
    let files = match options.wish {
        Signal::Files(files) => files,
        _ => Vec::new(),
    };
    if let Err(err) = run(store, &data, options.hidden, files) {
        tracing::error!("{err:#}");
        return Err(err);
    }
    Ok(())
}

fn options() -> Result<Options> {
    let local = std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA is not set")?;
    let mut options = Options {
        data: PathBuf::from(local).join("Airtwine"),
        trial: false,
        hidden: false,
        wish: Signal::Show,
    };
    let mut files = Vec::new();
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--hidden") => options.hidden = true,
            Some("--panel") => options.wish = Signal::Panel,
            Some("--data") => {
                options.data = args.next().context("--data needs a folder")?.into();
                options.trial = true;
            }
            Some(other) if other.starts_with("--") => {
                bail!("airtwine [--hidden | --panel] [--data FOLDER] [FILES]")
            }
            // From "Send to" in the Explorer.
            _ => files.push(std::path::absolute(arg)?),
        }
    }
    if !files.is_empty() {
        options.hidden = true;
        options.wish = Signal::Files(files);
    }
    Ok(options)
}

/// Starts over every time, so that the file never grows without end.
fn start_log(store: &Store) -> Result<()> {
    let filter = std::env::var("AIRTWINE_LOG").unwrap_or_else(|_| "airtwine=info,warn".to_owned());
    let old = store.log();
    let _ = std::fs::rename(&old, old.with_extension("old.txt"));
    let file = Arc::new(File::create(store.log())?);
    let layer = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_target(false)
        .with_writer(file);
    tracing_subscriber::registry()
        .with(layer)
        .with(filter.parse::<Targets>()?)
        .init();
    Ok(())
}

fn run(store: Store, data: &Path, hidden: bool, files: Vec<PathBuf>) -> Result<()> {
    system::register_for_toasts(data);
    let (secret, peers) = store.identity()?;
    let settings = store.settings().unwrap_or_else(|| {
        let settings = Settings {
            name: std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows".to_owned()),
            downloads: system::downloads().join("Airtwine"),
            theme: Theme::Dark,
            language: Language::System,
            // Any free number works. Keeping it lets the phone find the way back at once.
            port: rand::random_range(49_152..=65_535),
            controllers: Vec::new(),
            shared: Vec::new(),
            choices: Choices::default(),
        };
        store.save_settings(&settings);
        settings
    });
    text::speak(settings.language);

    let tauri = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            app::state,
            app::select,
            app::pair_start,
            app::pair_stop,
            app::pair_answer,
            app::send_text,
            app::send_clipboard,
            app::pick_files,
            app::ring,
            app::forget,
            app::cancel,
            app::allow_relay,
            app::open_item,
            app::copy_item,
            app::remove_item,
            app::rename,
            app::set_theme,
            windows::set_language,
            app::set_autostart,
            app::pick_downloads,
            app::add_shared,
            app::remove_shared,
            finding::found,
            focus::focus,
            typed::type_out,
            browsing::phone_folder,
            browsing::fetch_file,
            browsing::look_at_folder,
            browsing::put_files,
            browsing::rename_file,
            browsing::delete_file,
            calling::answer_call,
            photos::photos,
            photos::photo,
            photos::fetch_photos,
            app::notices,
            app::open_notice,
            app::show_notice,
            app::dismiss_notice,
            app::tidy_notices,
            app::reply_notice,
            app::mute,
            app::unmute,
            app::remove_mute,
            app::mute_word,
            app::choose,
            app::set_explorer,
            board::board,
            board::save_board,
            board::try_tile,
            board::stop_test,
            board::pick_program,
            board::open_programs,
            board::allow_control,
            copying::clips,
            copying::clip_picture,
            copying::use_clip,
            copying::pin_clip,
            copying::remove_clip,
            copying::clear_clips,
            playing::playing,
            shelf::shelf,
            shelf::look_at_shelf,
            shelf::shelve_text,
            shelf::shelve_picked,
            shelf::open_shelved,
            shelf::save_shelved,
            shelf::copy_shelved,
            shelf::pin_shelved,
            shelf::remove_shelved,
            playing::media_command,
            windows::pin_panel,
            windows::open_history,
            windows::ready,
            windows::window_action,
            windows::open_main,
        ])
        .build(tauri::generate_context!())?;

    let config = Config {
        secret,
        name: settings.name.clone(),
        kind: DeviceKind::Computer,
        app: env!("CARGO_PKG_VERSION").to_owned(),
        downloads: settings.downloads.clone(),
        clipboard: store.arriving(),
        shelf: store.shelf_files(),
        shelf_items: store.shelf(),
        peers,
        port: Some(settings.port),
        reach: Reach::Everywhere,
    };
    let app = App::new(tauri.handle().clone(), store, settings);
    tauri::Manager::manage(&tauri, app.clone());
    async_runtime::spawn(app.clone().publish());
    async_runtime::spawn(app.clone().keep_history());
    async_runtime::spawn(app.clone().watch_use());
    async_runtime::spawn(app.clone().keep_clips());
    async_runtime::spawn(app.clone().show_shelf());
    {
        let events = app.clone();
        let wishes = media::start(move |media| events.on_my_media(media));
        let _ = app.media.set(wishes);
    }
    app.watch_keys();
    app.end_old_silence();
    {
        let app = app.clone();
        async_runtime::spawn(async move {
            let events = app.clone();
            let on_event = Arc::new(move |event| events.on_event(event));
            match Node::start(config, on_event).await {
                Ok(node) => {
                    app.set_node(node);
                    app.shelf_changed.notify_one();
                    app.restore_controllers();
                    app.share_folders();
                    app.send_to_target(files);
                }
                Err(err) => tracing::error!("no network: {err:#}"),
            }
        });
    }
    {
        let app = app.clone();
        system::listen(data, move |signal| match signal {
            Signal::Show => windows::show_main(&app),
            Signal::Panel => windows::toggle_panel(&app, None),
            Signal::Files(paths) => app.send_to_target(paths),
            Signal::Power => app.report_battery(),
            Signal::Copied => app.on_copied(),
            Signal::History => windows::toggle_history(&app),
            Signal::Front => app.on_front(),
            Signal::Resumed => {
                let app = app.clone();
                async_runtime::spawn(async move {
                    if let Some(node) = app.node() {
                        node.network_changed(true).await;
                    }
                });
            }
        });
    }
    add_tray(&tauri, &app)?;
    if !hidden {
        windows::show_main(&app);
    }

    tauri.run(move |_, event| match event {
        // Without a code it only means that the last window is gone.
        RunEvent::ExitRequested {
            code: None, api, ..
        } => api.prevent_exit(),
        RunEvent::Exit => {
            app.stop_recording();
            app.save_history();
            app.save_clips();
            async_runtime::block_on(async {
                if let Some(node) = app.node() {
                    let _ = tokio::time::timeout(Duration::from_secs(2), node.close()).await;
                }
            });
        }
        _ => {}
    });
    Ok(())
}

fn add_tray(tauri: &tauri::App, app: &Arc<App>) -> tauri::Result<()> {
    let mut tray = TrayIconBuilder::with_id(windows::TRAY)
        .tooltip("Airtwine")
        .menu(&windows::tray_menu(tauri.handle())?)
        .show_menu_on_left_click(false);
    if let Some(icon) = tauri.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    let menu_app = app.clone();
    let tray = tray.on_menu_event(move |handle, event| {
        if event.id() == "open" {
            windows::show_main(&menu_app);
        } else {
            handle.exit(0);
        }
    });
    let click_app = app.clone();
    tray.on_tray_icon_event(move |_, event| {
        if let TrayIconEvent::Click {
            position,
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            windows::toggle_panel(&click_app, Some(position));
        }
    })
    .build(tauri)?;
    Ok(())
}
