use gettextrs::gettext;
use gtk::prelude::*;
use libadwaita as adw;
use parking_lot::Mutex;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::app_context::AppContext;
use crate::library;
use crate::settings_window::build_settings_window_with_token;
use crate::state_manager::{AppState, StateManager};
use crate::tray_icon::{TrayStatus, build_tray};

use super::{APP_CONTEXT, UiFlags, consume_flag};

pub(super) fn listen_for_ui_flags(app: adw::Application, flags: UiFlags) {
    glib::MainContext::default().spawn_local(async move {
        loop {
            flags.wake.notified().await;
            if matches!(handle_ui_flags(&app, &flags), glib::ControlFlow::Break) {
                break;
            }
        }
    });
}

/// Act on pending tray requests; returns `Break` after quitting to stop listening.
fn handle_ui_flags(app: &adw::Application, flags: &UiFlags) -> glib::ControlFlow {
    if consume_flag(&flags.settings) {
        let ctx = APP_CONTEXT
            .get()
            .cloned()
            .expect("App context should be initialized before opening settings");
        open_settings_window_now(app, ctx);
    }

    if consume_flag(&flags.library) {
        let ctx = APP_CONTEXT
            .get()
            .cloned()
            .expect("App context should be initialized before opening library");
        open_library_window_now(app, ctx);
    }

    if consume_flag(&flags.quit) {
        app.quit();
        return glib::ControlFlow::Break;
    }

    if consume_flag(&flags.pause) {
        let qm = &APP_CONTEXT
            .get()
            .expect("App context should be initialized before pause handling")
            .queue_manager;
        let paused = !qm.is_paused();
        qm.set_paused(paused, paused.then(|| gettext("Paused by user")));
    }

    if consume_flag(&flags.sync_now) {
        let tx = &APP_CONTEXT
            .get()
            .expect("App context should be initialized before manual sync handling")
            .sync_now_tx;
        let _ = tx.send(());
    }

    glib::ControlFlow::Continue
}

/// Tokio-side: build the tray, forward its menu signals, and sync live status badges.
pub(super) async fn run_tray(
    library_enabled: bool,
    flags: UiFlags,
    shared_state: Arc<Mutex<AppState>>,
) {
    log::info!("Starting system tray");
    let mut last_status = TrayStatus::from_app_state(&shared_state.lock());
    let mut handles = match build_tray(library_enabled, last_status.clone()).await {
        Ok(handles) => handles,
        Err(e) => {
            log::warn!("System tray failed to start: {:?}", e);
            return;
        }
    };
    let mut poll = tokio::time::interval(std::time::Duration::from_millis(1500));
    poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    while step_tray_loop(
        &mut handles,
        &flags,
        &shared_state,
        &mut last_status,
        &mut poll,
    )
    .await
    {}
}

async fn step_tray_loop(
    h: &mut crate::tray_icon::TrayHandles,
    flags: &UiFlags,
    shared_state: &Arc<Mutex<AppState>>,
    last_status: &mut TrayStatus,
    poll: &mut tokio::time::Interval,
) -> bool {
    let wake = tokio::select! {
        res = h.settings_rx.changed() => forward_tray_signal(res, &h.settings_rx, &flags.settings),
        res = h.library_rx.changed() => forward_tray_signal(res, &h.library_rx, &flags.library),
        res = h.quit_rx.changed() => forward_tray_signal(res, &h.quit_rx, &flags.quit),
        res = h.pause_rx.changed() => forward_tray_signal(res, &h.pause_rx, &flags.pause),
        res = h.sync_now_rx.changed() => forward_tray_signal(res, &h.sync_now_rx, &flags.sync_now),
        _ = poll.tick() => {
            sync_tray_status(&h.handle, shared_state, last_status).await;
            return true;
        }
    };
    if wake {
        flags.wake.notify_one();
    }
    wake
}

async fn sync_tray_status(
    handle: &ksni::Handle<crate::tray_icon::MimickTray>,
    shared_state: &Arc<Mutex<AppState>>,
    last_status: &mut TrayStatus,
) {
    let next = TrayStatus::from_app_state(&shared_state.lock());
    if next != *last_status {
        *last_status = next.clone();
        let _ = handle.update(move |tray| tray.status = next).await;
    }
}

/// Raise `flag` when the tray signal fired; `false` once the tray channel is closed.
fn forward_tray_signal(
    changed: Result<(), tokio::sync::watch::error::RecvError>,
    rx: &tokio::sync::watch::Receiver<bool>,
    flag: &Mutex<bool>,
) -> bool {
    if changed.is_err() {
        return false;
    }
    if *rx.borrow() {
        *flag.lock() = true;
    }
    true
}

/// Handle command line from both the primary and secondary instances.
pub(super) fn handle_command_line(
    app: &adw::Application,
    cmdline: &gtk::gio::ApplicationCommandLine,
) -> glib::ExitCode {
    let argv: Vec<String> = cmdline
        .arguments()
        .iter()
        .filter_map(|a| a.to_str().map(ToString::to_string))
        .collect();
    let token = startup_token(cmdline);
    log::debug!(
        "Command line activation: remote={} has_startup_token={}",
        cmdline.is_remote(),
        token.is_some()
    );

    if argv.iter().any(|a| a == "--quit") {
        app.quit();
        return 0.into();
    }

    dispatch_command_window(app, cmdline.is_remote(), &argv, token.as_deref());
    0.into()
}

fn dispatch_command_window(
    app: &adw::Application,
    secondary: bool,
    argv: &[String],
    token: Option<&str>,
) -> bool {
    let ctx_early = APP_CONTEXT.get().cloned();
    let want_settings = argv.iter().any(|a| a == "--settings");
    let want_library = argv.iter().any(|a| a == "--library");
    let want_upload = argv.iter().any(|a| a == "--upload");
    let want_background = argv.iter().any(|a| a == "--background");
    let setup_required = api_key_missing(ctx_early.as_deref());
    let bg_sync = ctx_early
        .as_ref()
        .is_some_and(|c| c.config.read().data.background_sync_enabled);
    let file_args = media_file_arguments(argv);

    if !file_args.is_empty() && !setup_required {
        crate::library::staging_view::build_staging_window(
            app,
            command_line_context(),
            file_args,
            want_upload,
            token,
        );
        true
    } else if want_settings || (setup_required && !want_background) {
        open_settings_with_token(app, command_line_context(), token);
        true
    } else if want_library {
        open_library_with_token(app, command_line_context(), token);
        true
    } else if should_open_on_launch(secondary, want_background, bg_sync, token.is_some()) {
        open_default_with_token(app, command_line_context(), token);
        true
    } else {
        false
    }
}

/// Whether an icon/CLI invocation without explicit window flags should present a window.
fn should_open_on_launch(
    secondary: bool,
    background_flag: bool,
    background_sync: bool,
    has_startup_token: bool,
) -> bool {
    !background_flag && (secondary || !background_sync || has_startup_token)
}

/// Extract the XDG/X11 startup notification token forwarded with `cmdline`, if any.
fn startup_token(cmdline: &gtk::gio::ApplicationCommandLine) -> Option<String> {
    let from_platform = cmdline
        .platform_data()
        .filter(|d| d.is_type(glib::VariantTy::VARDICT))
        .and_then(|d| {
            glib::VariantDict::new(Some(&d))
                .lookup::<String>("desktop-startup-id")
                .ok()
                .flatten()
        });
    let from_env = |key: &str| cmdline.getenv(key).map(|val| val.to_string());
    from_platform
        .or_else(|| from_env("XDG_ACTIVATION_TOKEN"))
        .or_else(|| from_env("DESKTOP_STARTUP_ID"))
        .or_else(|| local_display_startup_token(cmdline.is_remote()))
        .filter(|s| !s.trim().is_empty())
}

fn local_display_startup_token(is_remote: bool) -> Option<String> {
    if is_remote {
        None
    } else {
        crate::take_initial_startup_token()
    }
}

fn present_window_with_token(win: &gtk::Window, token: Option<&str>) {
    if let Some(token) = token {
        win.set_startup_id(token);
    }
    win.present();
}

/// True until an API key is configured (or before the app context exists).
fn api_key_missing(ctx: Option<&AppContext>) -> bool {
    ctx.map(|c| c.config.read().get_api_key().unwrap_or_default().is_empty())
        .unwrap_or(true)
}

fn command_line_context() -> Arc<AppContext> {
    APP_CONTEXT
        .get()
        .cloned()
        .expect("App context should be initialized before command-line activation")
}

/// Collect file path arguments (positional args that are not flags) that Mimick can upload.
fn media_file_arguments(argv: &[String]) -> Vec<std::path::PathBuf> {
    argv.iter()
        .skip(1) // skip binary name
        .filter(|a| !a.starts_with("--"))
        .map(std::path::PathBuf::from)
        .filter(|p| crate::media_kinds::is_supported_path(p))
        .collect()
}

/// Quit gracefully on SIGINT/SIGTERM, polling the signal flag from the GTK loop.
pub(super) fn install_termination_handler(app: &adw::Application) {
    let quit_requested = Arc::new(AtomicBool::new(false));
    let qr_signal = quit_requested.clone();
    tokio::spawn(async move {
        if wait_for_termination_signal().await {
            qr_signal.store(true, Ordering::SeqCst);
        }
    });

    let app_for_quit = app.clone();
    glib::timeout_add_local(std::time::Duration::from_millis(200), move || {
        if quit_requested.load(Ordering::SeqCst) {
            app_for_quit.quit();
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });
}

/// Wait for SIGINT or SIGTERM; `false` if a handler couldn't be installed.
async fn wait_for_termination_signal() -> bool {
    let mut sigterm = match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        Ok(s) => s,
        Err(err) => {
            log::warn!("Could not install SIGTERM handler: {}", err);
            return false;
        }
    };
    tokio::select! {
        res = tokio::signal::ctrl_c() => {
            if let Err(err) = res {
                log::warn!("SIGINT handler error: {}", err);
                return false;
            }
            log::info!("Received SIGINT; requesting graceful shutdown.");
        }
        _ = sigterm.recv() => {
            log::info!("Received SIGTERM; requesting graceful shutdown.");
        }
    }
    true
}

/// Persist final state and any pending retries on graceful shutdown.
pub(super) async fn persist_on_shutdown(shared_state: &Arc<Mutex<AppState>>) {
    if let Some(ctx) = APP_CONTEXT.get() {
        ctx.queue_manager
            .shutdown(std::time::Duration::from_secs(5))
            .await;
        ctx.queue_manager.flush_retries();
        if let Err(err) = ctx.sync_index.flush() {
            log::warn!("Failed to flush sync index on shutdown: {}", err);
        }
    }
    let state = APP_CONTEXT
        .get()
        .map(|ctx| ctx.state.lock().clone())
        .unwrap_or_else(|| shared_state.lock().clone());
    StateManager::new().write_state(state);
    crate::cache_manager::cleanup_ephemeral_blocking();
    log::info!("Mimick exiting");
}

/// Whether closing this window should quit Mimick: background sync is off, so nothing needs
/// the tray, and it's the last window. Call from a close handler, where the closing window
/// still counts in `app.windows()`.
pub(super) fn quits_on_close(app: &adw::Application, ctx: &AppContext) -> bool {
    !ctx.config.read().data.background_sync_enabled && app.windows().len() <= 1
}

/// Open whichever window the user prefers, presenting an existing instance if available.
fn open_default_with_token(app: &adw::Application, ctx: Arc<AppContext>, token: Option<&str>) {
    if let Some(win) = find_window(app, "mimick-library-window")
        .or_else(|| find_window(app, "mimick-settings-window"))
    {
        present_window_with_token(&win, token);
        return;
    }
    // Until a server is set up there's no library to show: Settings walks through setup,
    // and opens the library once it connects.
    let (library, set_up) = {
        let config = ctx.config.read();
        let has_key = !config.get_api_key().unwrap_or_default().is_empty();
        (config.data.library_view_enabled, has_key)
    };
    if library && set_up {
        open_library_with_token(app, ctx, token);
    } else {
        open_settings_with_token(app, ctx, token);
    }
}

/// Open Settings window or present existing settings instance.
pub(super) fn open_settings_window_now(app: &adw::Application, ctx: Arc<AppContext>) {
    open_settings_with_token(app, ctx, None);
}

fn open_settings_with_token(app: &adw::Application, ctx: Arc<AppContext>, token: Option<&str>) {
    if let Some(win) = find_window(app, "mimick-settings-window") {
        present_window_with_token(&win, token);
        return;
    }
    log::debug!("Opening settings window");
    build_settings_window_with_token(app, ctx, token);
}

/// Open Library window, falling back to Settings if disabled.
pub(super) fn open_library_window_now(app: &adw::Application, ctx: Arc<AppContext>) {
    open_library_with_token(app, ctx, None);
}

fn open_library_with_token(app: &adw::Application, ctx: Arc<AppContext>, token: Option<&str>) {
    if let Some(win) = find_window(app, "mimick-library-window") {
        present_window_with_token(&win, token);
        return;
    }
    if !ctx.config.read().data.library_view_enabled {
        log::info!("Library view is disabled in settings; opening Settings instead");
        open_settings_with_token(app, ctx, token);
        return;
    }
    log::debug!("Opening library window");
    library::build_library_window(app, ctx, token);
}

/// Helper to look up active GTK window instances by widget name.
fn find_window(app: &adw::Application, name: &str) -> Option<gtk::Window> {
    app.windows().into_iter().find(|w| w.widget_name() == name)
}

#[cfg(test)]
mod tests {
    use super::should_open_on_launch;
    use crate::config::{self, FolderRules, WatchPathEntry, best_matching_watch_entry};

    #[test]
    fn desktop_icon_launch_opens_window_even_with_background_sync_enabled() {
        // Primary launch from desktop icon carries a startup token -> opens window.
        assert!(should_open_on_launch(false, false, true, true));
        // Secondary launch while running in tray -> opens window.
        assert!(should_open_on_launch(true, false, true, false));
        // Autostart with --background -> stays in tray, even if a token was present.
        assert!(!should_open_on_launch(false, true, true, true));
        // Legacy autostart without --background and no startup token -> stays in tray.
        assert!(!should_open_on_launch(false, false, true, false));
        // CLI launch when background sync is off -> opens window.
        assert!(should_open_on_launch(false, false, false, false));
    }

    #[test]
    fn test_live_queue_matching_prefers_most_specific_watch_path() {
        let entries = vec![
            WatchPathEntry::WithConfig {
                path: "/home/user/Pictures".into(),
                album_id: Some("root-album".into()),
                album_name: Some("Pictures".into()),
                rules: FolderRules::default(),
            },
            WatchPathEntry::WithConfig {
                path: "/home/user/Pictures/Trips".into(),
                album_id: Some("trips-album".into()),
                album_name: Some("Trips".into()),
                rules: FolderRules::default(),
            },
        ];

        let matched = best_matching_watch_entry(
            std::path::Path::new("/home/user/Pictures/Trips/day1/photo.jpg"),
            &entries,
        )
        .unwrap();

        let config::WatchPathEntry::WithConfig { album_id, .. } = matched else {
            panic!("expected configured watch entry");
        };
        assert_eq!(album_id.as_deref(), Some("trips-album"));
        assert_eq!(matched.album_name(), Some("Trips"));
    }
}
