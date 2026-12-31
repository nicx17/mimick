//! Saving settings: validate, write config, then push the changes into the running app.

use gettextrs::gettext;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use crate::app_context::AppContext;
use crate::autostart;
use crate::config::{ApiKeyStorage, Config, WatchPathEntry};

use super::form::{
    ConnectionValues, SettingsForm, SettingsValues, apply_to_config, validate_connection,
};
use super::{
    FolderRowData, api_key_file_notice, custom_headers_file_notice, mtls_passphrase_file_notice,
    show_alert, watch_path_entry,
};

/// Non-widget state shared by the save path and the watch-folder rows.
#[derive(Clone)]
pub(super) struct ApplyState {
    pub ctx: Arc<AppContext>,
    pub tracked_rows: Rc<RefCell<Vec<FolderRowData>>>,
    /// `(name, id)` pairs for the album picker; refreshed after a connection change.
    pub albums: Rc<RefCell<Vec<(String, String)>>>,
    /// Last applied startup / background-sync values, to detect changes.
    startup: Rc<Cell<bool>>,
    background_sync: Rc<Cell<bool>>,
    /// Auto-apply fires on every control change; one save runs at a time.
    in_flight: Rc<Cell<bool>>,
    /// A change arrived during a save; save again once it finishes.
    rerun: Rc<Cell<bool>>,
}

impl ApplyState {
    pub(super) fn new(ctx: &Arc<AppContext>, run_on_startup: bool, background_sync: bool) -> Self {
        Self {
            ctx: ctx.clone(),
            tracked_rows: Rc::default(),
            albums: Rc::default(),
            startup: Rc::new(Cell::new(run_on_startup)),
            background_sync: Rc::new(Cell::new(background_sync)),
            in_flight: Rc::default(),
            rerun: Rc::default(),
        }
    }

    fn watch_paths(&self) -> Vec<WatchPathEntry> {
        let albums: HashMap<String, String> = self.albums.borrow().iter().cloned().collect();
        self.tracked_rows
            .borrow()
            .iter()
            .map(|row| {
                watch_path_entry(
                    row.path.clone(),
                    &row.album_name.borrow(),
                    row.uploads_to_library.get(),
                    row.rules.borrow().clone(),
                    &albums,
                )
            })
            .collect()
    }
}

/// Everything one save needs, captured before the async part starts.
struct ApplyRequest {
    conn: ConnectionValues,
    values: SettingsValues,
    watch_paths: Vec<WatchPathEntry>,
    include_connectivity: bool,
    show_success_ack: bool,
    previous_startup: bool,
    previous_background_sync: bool,
}

struct SaveNotices {
    key_file: Option<String>,
    headers_file: Option<String>,
    mtls_file: Option<String>,
}

/// `apply(include_connectivity, show_success_ack)`. Connection fields are only saved from
/// the explicit Save button; auto-apply keeps the stored connection.
pub(super) fn make_apply_settings(
    form: &SettingsForm,
    state: ApplyState,
) -> Rc<dyn Fn(bool, bool)> {
    let weak = form.downgrade();
    Rc::new(move |include_connectivity, show_success_ack| {
        if let Some(form) = weak.upgrade() {
            apply_settings(&form, &state, include_connectivity, show_success_ack);
        }
    })
}

fn apply_settings(
    form: &SettingsForm,
    state: &ApplyState,
    include_connectivity: bool,
    show_success_ack: bool,
) {
    if state.in_flight.replace(true) {
        state.rerun.set(true);
        return;
    }
    let conn = if include_connectivity {
        form.connection_values()
    } else {
        ConnectionValues::from_config(&state.ctx.config.read())
    };
    if include_connectivity && let Err((heading, err)) = validate_connection(&conn) {
        show_alert(&form.window, &heading, &err);
        state.in_flight.set(false);
        return;
    }
    let request = ApplyRequest {
        conn,
        values: form.values(),
        watch_paths: state.watch_paths(),
        include_connectivity,
        show_success_ack,
        previous_startup: state.startup.get(),
        previous_background_sync: state.background_sync.get(),
    };
    let weak = form.downgrade();
    let state = state.clone();
    glib::MainContext::default().spawn_local(async move {
        let Some(form) = weak.upgrade() else {
            state.in_flight.set(false);
            return;
        };
        save_and_apply(&form, &state, request).await;
        state.in_flight.set(false);
        if state.rerun.replace(false) {
            apply_settings(&form, &state, false, false);
        }
    });
}

async fn save_and_apply(form: &SettingsForm, state: &ApplyState, request: ApplyRequest) {
    if !update_autostart(form, &request).await {
        state.in_flight.set(false);
        return;
    }
    let first_setup = request.include_connectivity
        && !request.conn.api_key.is_empty()
        && state
            .ctx
            .config
            .read()
            .get_api_key()
            .unwrap_or_default()
            .is_empty();
    let Some(notices) = write_config(form, state, &request) else {
        state.in_flight.set(false);
        return;
    };
    state.ctx.publish_grid_style();
    state.startup.set(request.values.run_on_startup);
    state
        .background_sync
        .set(request.values.background_sync_enabled);
    update_api_client(state, &request).await;
    apply_sync_runtime(state, &request);

    state.in_flight.set(false);
    sync_open_library(form, &state.ctx);
    show_save_result(form, &state.ctx, &request, first_setup, notices);
}

fn show_save_result(
    form: &SettingsForm,
    ctx: &Arc<AppContext>,
    request: &ApplyRequest,
    first_setup: bool,
    notices: SaveNotices,
) {
    let fallback_msgs: Vec<&str> = [
        notices.key_file.as_deref(),
        notices.headers_file.as_deref(),
        notices.mtls_file.as_deref(),
    ]
    .into_iter()
    .flatten()
    .collect();
    if !fallback_msgs.is_empty() {
        let heading = if fallback_msgs.len() > 1 {
            gettext("Secrets Stored in Files")
        } else if notices.key_file.is_some() {
            gettext("API Key Stored in a File")
        } else if notices.headers_file.is_some() {
            gettext("Custom Proxy Headers Stored in a File")
        } else {
            gettext("Certificate Password Stored in a File")
        };
        show_alert(&form.window, &heading, &fallback_msgs.join("\n\n"));
    } else if first_setup && request.values.library_view_enabled {
        open_library(form, ctx);
    } else if request.show_success_ack {
        show_alert(
            &form.window,
            &gettext("Settings Saved"),
            &gettext("Mimick saved the updated settings successfully."),
        );
    }
}

/// Show the library and close Settings, which its main menu reopens. Runs once the first
/// key connects, and from Open Library.
pub(super) fn open_library(form: &SettingsForm, ctx: &Arc<AppContext>) {
    let Some(app) = form
        .window
        .application()
        .and_downcast::<libadwaita::Application>()
    else {
        return;
    };
    crate::ui_lifecycle::open_library_window_now(&app, ctx.clone());
    form.window.close();
}

/// Open Library shows once there's a saved key to browse with and the library view is on.
pub(super) fn sync_open_library(form: &SettingsForm, ctx: &AppContext) {
    let config = ctx.config.read();
    let ready =
        config.data.library_view_enabled && !config.get_api_key().unwrap_or_default().is_empty();
    form.open_library_btn.set_visible(ready);
}

/// Apply a changed "Run on Startup" choice; on refusal or error, revert the switch and say why.
async fn update_autostart(form: &SettingsForm, request: &ApplyRequest) -> bool {
    let wanted = request.values.run_on_startup;
    if wanted == request.previous_startup {
        return true;
    }
    let failure = match autostart::apply(&form.window, wanted).await {
        Ok(granted) if granted == wanted => return true,
        Ok(_) => (
            &gettext("Startup Permission Needed"),
            gettext("Mimick was not allowed to start automatically at login."),
        ),
        Err(err) => (&gettext("Could Not Update Startup Setting"), err),
    };
    form.startup_row.set_active(request.previous_startup);
    show_alert(&form.window, failure.0, &failure.1);
    false
}

/// Write the current form values and return any secret-storage fallback notices.
fn write_config(
    form: &SettingsForm,
    state: &ApplyState,
    request: &ApplyRequest,
) -> Option<SaveNotices> {
    let values = &request.values;
    let mut config = state.ctx.config.write();
    apply_to_config(
        &mut config.data,
        &request.conn,
        values,
        request.watch_paths.clone(),
    );
    crate::cache_manager::set_enabled(values.disk_cache_enabled);
    state
        .ctx
        .thumbnail_cache
        .set_disk_cache_enabled(values.disk_cache_enabled);
    crate::library::set_raw_cache_enabled(
        values.disk_cache_enabled && values.raw_decode_cache_enabled,
    );
    crate::library::set_raw_full_decode(values.raw_full_decode);

    let notices = save_connection_secrets(form, &config, request)?;
    if !config.save() {
        show_alert(
            &form.window,
            &gettext("Could Not Save Settings"),
            &gettext("Mimick could not write the updated configuration to disk."),
        );
        return None;
    }
    Some(notices)
}

fn save_connection_secrets(
    form: &SettingsForm,
    config: &Config,
    request: &ApplyRequest,
) -> Option<SaveNotices> {
    if !request.include_connectivity {
        return Some(SaveNotices {
            key_file: None,
            headers_file: None,
            mtls_file: None,
        });
    }
    Some(SaveNotices {
        key_file: store_api_key(form, config, &request.conn.api_key)?,
        headers_file: store_custom_headers(form, config, &request.conn.custom_headers)?,
        mtls_file: store_mtls_credentials(form, config, &request.conn.mtls)?,
    })
}

fn store_api_key(form: &SettingsForm, config: &Config, api_key: &str) -> Option<Option<String>> {
    if api_key.is_empty() {
        return Some(None);
    }
    match config.set_api_key(api_key) {
        Ok(ApiKeyStorage::File(path)) => Some(Some(api_key_file_notice(&path))),
        Ok(ApiKeyStorage::Keyring) => Some(None),
        Err(detail) => {
            show_alert(&form.window, &gettext("Could Not Save API Key"), &detail);
            None
        }
    }
}

fn store_custom_headers(
    form: &SettingsForm,
    config: &Config,
    headers: &[crate::config::CustomHeader],
) -> Option<Option<String>> {
    match config.set_custom_headers(headers) {
        Ok(ApiKeyStorage::File(path)) if !headers.is_empty() => {
            Some(Some(custom_headers_file_notice(&path)))
        }
        Ok(_) => Some(None),
        Err(detail) => {
            show_alert(
                &form.window,
                &gettext("Could Not Save Custom Headers"),
                &detail,
            );
            None
        }
    }
}

fn store_mtls_credentials(
    form: &SettingsForm,
    config: &Config,
    creds: &crate::config::MtlsCredentials,
) -> Option<Option<String>> {
    let has_pass = creds.config.has_client_identity() && !creds.passphrase.is_empty();
    match config.set_mtls_credentials(creds) {
        Ok(ApiKeyStorage::File(path)) if has_pass => Some(Some(mtls_passphrase_file_notice(&path))),
        Ok(_) => Some(None),
        Err(detail) => {
            show_alert(
                &form.window,
                &gettext("Could Not Save Client Certificate"),
                &detail,
            );
            None
        }
    }
}

/// Point the API client at the new addresses; after a connection change, check it again so
/// the Status page shows the new route or problem, and refresh the album list.
async fn update_api_client(state: &ApplyState, request: &ApplyRequest) {
    let (internal, external) = request.conn.runtime_urls();
    let api_client = &state.ctx.api_client;
    if request.include_connectivity {
        api_client.set_mtls_credentials(&request.conn.mtls);
    }
    api_client
        .update_settings(
            internal,
            external,
            request.conn.api_key.clone(),
            request.conn.custom_headers.clone(),
        )
        .await;
    if request.include_connectivity {
        // Startup is otherwise the only check, so Status kept the old result until a restart.
        crate::file_events::refresh_connection_status(state.ctx.clone()).await;
    }
    if request.include_connectivity && !request.conn.api_key.is_empty() {
        match api_client.get_all_albums().await {
            Ok(fetched) => *state.albums.borrow_mut() = fetched,
            Err(err) => log::warn!("Could not fetch albums after saving settings: {}", err),
        }
    }
}

/// Queue limits and pause policy, notifications, folder watches, and status bookkeeping.
fn apply_sync_runtime(state: &ApplyState, request: &ApplyRequest) {
    let ctx = &state.ctx;
    let values = &request.values;
    ctx.queue_manager
        .set_worker_limit(values.upload_concurrency);
    ctx.queue_manager
        .update_environment_policy(crate::queue_manager::EnvironmentPolicy {
            pause_on_metered_network: values.pause_on_metered_network,
            pause_on_battery_power: values.pause_on_battery_power,
            quiet_hours_start: values.quiet_hours_start,
            quiet_hours_end: values.quiet_hours_end,
        });
    crate::notifications::set_enabled(values.notifications_enabled);

    let background_sync = values.background_sync_enabled;
    let background_sync_changed = request.previous_background_sync != background_sync;
    if background_sync_changed && !background_sync {
        let mut app_state = ctx.state.lock();
        if app_state.status != "uploading" && !app_state.paused {
            app_state.status = "idle".to_string();
            app_state.pause_reason = None;
        }
    }

    let monitor_paths = if background_sync {
        request.watch_paths.clone()
    } else {
        Vec::new()
    };
    ctx.monitor_handle
        .replace_watch_paths(monitor_paths, background_sync);
    *ctx.live_watch_paths.lock() = request.watch_paths.clone();
    // Turning background sync on catches up on anything missed while it was off.
    if background_sync && background_sync_changed {
        let _ = ctx.sync_now_tx.send(());
    }
    forget_removed_folders(state, &request.watch_paths);
}

/// Update the folder count and drop status entries for folders that were removed.
fn forget_removed_folders(state: &ApplyState, watch_paths: &[WatchPathEntry]) {
    let mut app_state = state.ctx.state.lock();
    app_state.watched_folder_count = watch_paths.len();
    let current_paths = watch_paths
        .iter()
        .map(|entry| entry.path().to_string())
        .collect::<std::collections::HashSet<_>>();
    app_state
        .folder_statuses
        .retain(|path, _| current_paths.contains(path));
}
