//! Implements the GTK4/Libadwaita settings window and status dashboard.
//!
//! Builds the tabbed preferences interface covering server configuration,
//! watch-folder management, behaviour toggles, and a live health dashboard.
//! Changes are validated and persisted to the JSON config file on save.

use crate::config::{Config, FolderRules, WatchPathEntry};
use crate::i18n::{fill, plural_n};
use adw::prelude::*;
use gettextrs::{gettext, ngettext};
use gtk::prelude::*;
use libadwaita as adw;
use std::cell::Cell;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use crate::app_context::AppContext;

mod actions_ui;
mod appearance;
mod apply;
mod behavior;
mod connectivity;
mod form;
mod library;
mod queue_inspector;
mod status;
mod status_poll;
mod watch_folders;
mod wiring;

pub use queue_inspector::show_queue_inspector;
pub(crate) use watch_folders::{RulesTarget, show_folder_rules_dialog};

/// Holds GTK widgets for a single watch-folder row in the settings list.
struct FolderRowData {
    /// Absolute local file path.
    path: String,
    /// Picker label: an album name, `default_album_label()`, or `library_album_label()`.
    album_name: Rc<RefCell<String>>,
    /// Whether this folder explicitly uploads directly to the library.
    uploads_to_library: Rc<Cell<bool>>,
    /// Custom path filtering rules.
    rules: Rc<RefCell<FolderRules>>,
    /// Libadwaita row widget representing this watched folder.
    action_row: adw::ExpanderRow,
}

fn default_album_label() -> String {
    gettext("Default (Folder Name)")
}

fn library_album_label() -> String {
    gettext("Library (No Album)")
}

/// Display a standard Libadwaita modal alert message dialog to the user.
fn show_alert(parent: &impl gtk::prelude::IsA<gtk::Widget>, heading: &str, body: &str) {
    let dialog = adw::AlertDialog::builder()
        .heading(heading)
        .body(body)
        .build();
    dialog.add_response("ok", &gettext("OK"));
    dialog.present(Some(parent));
}

/// Saved watch-path entry for one Settings folder row.
/// Library targets get no album; unnamed folders fall back to a folder-name album.
fn watch_path_entry(
    folder: String,
    album_name: &str,
    uploads_to_library: bool,
    mut rules: FolderRules,
    albums: &HashMap<String, String>,
) -> WatchPathEntry {
    let has_rules = rules != FolderRules::default();
    let is_default = album_name.is_empty() || album_name == default_album_label();
    let resolved_album_name = if uploads_to_library {
        None
    } else if is_default {
        Path::new(&folder)
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .map(ToString::to_string)
    } else {
        Some(album_name.to_string())
    };

    if uploads_to_library {
        rules.restrict_to_library_uploads();
    }
    if is_default && !has_rules && resolved_album_name.is_none() {
        return WatchPathEntry::Simple(folder);
    }
    let album_id = resolved_album_name
        .as_ref()
        .and_then(|n| albums.get(n).cloned());
    let stored_album_name = if uploads_to_library {
        None
    } else {
        resolved_album_name.or_else(|| {
            Some(Path::new(&folder).file_name().map_or_else(
                || "Mimick".to_string(),
                |n| n.to_string_lossy().into_owned(),
            ))
        })
    };
    WatchPathEntry::WithConfig {
        path: folder,
        album_id,
        album_name: stored_album_name,
        rules,
    }
}

/// Alert text shown when the API key had to be stored in the fallback file.
pub(super) fn api_key_file_notice(path: &Path) -> String {
    fill(
        gettext(
            "Settings were saved, but the system keyring is unavailable, so the API key \
             was stored in {path}.\n\nThe file is readable only by your user account but is \
             not encrypted.\n\nSee: {url}",
        ),
        &[
            ("path", &path.display().to_string()),
            ("url", "https://github.com/nicx17/mimick/wiki/Keyring-Setup"),
        ],
    )
}

/// Alert text shown when custom proxy headers had to be stored in the fallback file.
pub(super) fn custom_headers_file_notice(path: &Path) -> String {
    fill(
        gettext(
            "Settings were saved, but the system keyring is unavailable, so custom proxy headers \
             were stored in {path}.\n\nThe file is readable only by your user account but is \
             not encrypted.\n\nSee: {url}",
        ),
        &[
            ("path", &path.display().to_string()),
            ("url", "https://github.com/nicx17/mimick/wiki/Keyring-Setup"),
        ],
    )
}

/// Alert text shown when the mTLS certificate passphrase had to be stored in the fallback file.
pub(super) fn mtls_passphrase_file_notice(path: &Path) -> String {
    fill(
        gettext(
            "Settings were saved, but the system keyring is unavailable, so the client certificate \
             password was stored in {path}.\n\nThe file is readable only by your user account but is \
             not encrypted.\n\nSee: {url}",
        ),
        &[
            ("path", &path.display().to_string()),
            ("url", "https://github.com/nicx17/mimick/wiki/Keyring-Setup"),
        ],
    )
}

/// Format a Unix timestamp representing the last sync time into a relative display string.
fn format_sync_age(timestamp: Option<f64>) -> String {
    let Some(timestamp) = timestamp else {
        return gettext("No successful sync yet");
    };

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64();
    let elapsed = (now - timestamp).max(0.0);

    if elapsed < 60.0 {
        return gettext("Less than a minute ago");
    }
    let (n, text) = if elapsed < 3600.0 {
        let n = (elapsed / 60.0) as u64;
        (
            n,
            ngettext("{n} minute ago", "{n} minutes ago", plural_n(n)),
        )
    } else if elapsed < 86_400.0 {
        let n = (elapsed / 3600.0) as u64;
        (n, ngettext("{n} hour ago", "{n} hours ago", plural_n(n)))
    } else {
        let n = (elapsed / 86_400.0) as u64;
        (n, ngettext("{n} day ago", "{n} days ago", plural_n(n)))
    };
    fill(text, &[("n", &n.to_string())])
}

/// Construct and present the settings window as a top-level window.
pub fn build_settings_window_with_token(
    app: &adw::Application,
    ctx: Arc<AppContext>,
    startup_id: Option<&str>,
) {
    build_settings_window_full(app, ctx, None, startup_id);
}

pub fn build_settings_window_with_parent(
    app: &adw::Application,
    ctx: Arc<AppContext>,
    parent: Option<&adw::ApplicationWindow>,
) {
    build_settings_window_full(app, ctx, parent, None);
}

/// Construct and present the settings window, optionally transient for a parent window.
struct SettingsGroups {
    status_widgets: status::StatusWidgets,
    conn: connectivity::ConnectivityWidgets,
    behavior: behavior::BehaviorWidgets,
    library: library::LibraryWidgets,
    troubleshooting: actions_ui::TroubleshootingWidgets,
    folders_group: adw::PreferencesGroup,
}

fn build_settings_groups(
    settings_page: &adw::PreferencesPage,
    status_page: &adw::PreferencesPage,
    window: &adw::ApplicationWindow,
    ctx: &Arc<AppContext>,
    config: &Config,
) -> SettingsGroups {
    let status_widgets = status::build_status_group(status_page);
    let conn = connectivity::build_connectivity_group(
        settings_page,
        window,
        config.get_custom_headers(),
        config.get_mtls_credentials(),
    );
    wiring::connect_test_button(window, &conn, ctx.api_client.clone());
    let folders_group = wiring::folders_group(settings_page);
    let behavior = behavior::build_behavior_group(settings_page);
    wiring::connect_quiet_hours_sensitivity(&behavior);
    appearance::build_appearance_group(settings_page, ctx);
    let library = library::build_library_group(settings_page);
    let troubleshooting = actions_ui::build_troubleshooting_group(settings_page);
    wiring::connect_library_rows(ctx, &library, &behavior.library_view_row);
    wiring::connect_download_folder(ctx, &library, window);
    SettingsGroups {
        status_widgets,
        conn,
        behavior,
        library,
        troubleshooting,
        folders_group,
    }
}

fn wire_settings_interactions(
    window: &adw::ApplicationWindow,
    ctx: &Arc<AppContext>,
    groups: &SettingsGroups,
    state: &apply::ApplyState,
    auto_apply: Rc<dyn Fn()>,
    config: &Config,
) {
    wiring::fetch_albums_for_picker(window, state);
    wiring::add_folders_group(&groups.folders_group, window, config, state, auto_apply);
    wiring::connect_action_buttons(
        window,
        ctx,
        &groups.status_widgets,
        &groups.troubleshooting.export_btn,
    );
    wiring::connect_detailed_logs_row(ctx, &groups.troubleshooting.detailed_logs_row);
}

fn build_settings_window_full(
    app: &adw::Application,
    ctx: Arc<AppContext>,
    parent: Option<&adw::ApplicationWindow>,
    startup_id: Option<&str>,
) {
    let config = ctx.config.read().clone();
    let (window, status_page, settings_page) = open_shell(app, parent, &config);
    let groups = build_settings_groups(&settings_page, &status_page, &window, &ctx, &config);

    let form = form::SettingsForm::new(&window, &groups.conn, &groups.behavior, &groups.library);
    let state = apply::ApplyState::new(
        &ctx,
        config.data.run_on_startup,
        config.data.background_sync_enabled,
    );
    let apply_settings = apply::make_apply_settings(&form, state.clone());
    let auto_apply = without_connectivity_apply(apply_settings.clone());
    wire_settings_interactions(&window, &ctx, &groups, &state, auto_apply.clone(), &config);
    groups
        .conn
        .save_btn
        .connect_clicked(move |_| apply_settings(true, true));

    // Populate before connecting auto-apply so loading saved values doesn't trigger a save.
    form.populate(&config);
    connect_open_library(&form, &groups.conn, &ctx);
    wiring::connect_url_switches(&window, &groups.conn);
    wiring::connect_auto_apply(&form, auto_apply);
    wiring::connect_close_request(&window, app, &ctx);
    status_poll::start_status_poller(
        groups.status_widgets,
        state.tracked_rows.clone(),
        ctx.state.clone(),
        ctx.config.clone(),
    );
    if let Some(id) = startup_id {
        window.set_startup_id(id);
    }
    window.present();
}

fn without_connectivity_apply(apply_settings: Rc<dyn Fn(bool, bool)>) -> Rc<dyn Fn()> {
    Rc::new(move || apply_settings(false, false))
}

/// The window shell. Until a key is saved there's nothing to show on Status,
/// so it starts on the setup steps.
fn open_shell(
    app: &adw::Application,
    parent: Option<&adw::ApplicationWindow>,
    config: &Config,
) -> (
    adw::ApplicationWindow,
    adw::PreferencesPage,
    adw::PreferencesPage,
) {
    let needs_setup = config.get_api_key().unwrap_or_default().is_empty();
    let start_page = if needs_setup { "settings" } else { "status" };
    let (window, status_page, settings_page) = wiring::build_window_shell(app, parent, start_page);
    crate::debug_width::install(&window);
    if needs_setup {
        wiring::add_welcome_group(&settings_page);
    }
    (window, status_page, settings_page)
}

/// Open Library follows the saved connection and opens the library window.
fn connect_open_library(
    form: &form::SettingsForm,
    conn: &connectivity::ConnectivityWidgets,
    ctx: &Arc<AppContext>,
) {
    apply::sync_open_library(form, ctx);
    let (weak_form, ctx_open) = (form.downgrade(), ctx.clone());
    conn.open_library_btn.connect_clicked(move |_| {
        if let Some(form) = weak_form.upgrade() {
            apply::open_library(&form, &ctx_open);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{default_album_label, format_sync_age, library_album_label, watch_path_entry};
    use crate::config::{FolderRules, FolderSyncMethod, WatchPathEntry};
    use std::collections::HashMap;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn albums() -> HashMap<String, String> {
        HashMap::from([
            ("Camera".to_string(), "camera-id".to_string()),
            ("Trips".to_string(), "trips-id".to_string()),
        ])
    }

    #[test]
    fn test_watch_path_entry_library_target_has_no_album_and_restricted_rules() {
        let rules = FolderRules {
            sync_method: FolderSyncMethod::Full,
            delete_folder_to_album: true,
            ..FolderRules::default()
        };
        let entry = watch_path_entry(
            "/home/user/Camera".into(),
            &library_album_label(),
            true,
            rules,
            &albums(),
        );

        assert!(entry.uploads_to_library());
        assert_eq!(entry.rules().sync_method, FolderSyncMethod::UploadOnly);
        assert!(!entry.rules().delete_folder_to_album);
    }

    #[test]
    fn test_watch_path_entry_default_uses_folder_name_album() {
        let entry = watch_path_entry(
            "/home/user/Camera".into(),
            &default_album_label(),
            false,
            FolderRules::default(),
            &albums(),
        );

        let WatchPathEntry::WithConfig { album_id, .. } = &entry else {
            panic!("expected WithConfig, got {entry:?}");
        };
        assert_eq!(entry.album_name(), Some("Camera"));
        assert_eq!(album_id.as_deref(), Some("camera-id"));
    }

    #[test]
    fn test_watch_path_entry_explicit_album_resolves_id() {
        let entry = watch_path_entry(
            "/home/user/Camera".into(),
            "Trips",
            false,
            FolderRules::default(),
            &albums(),
        );

        let WatchPathEntry::WithConfig { album_id, .. } = &entry else {
            panic!("expected WithConfig, got {entry:?}");
        };
        assert_eq!(entry.album_name(), Some("Trips"));
        assert_eq!(album_id.as_deref(), Some("trips-id"));
    }

    #[test]
    fn test_watch_path_entry_unnamed_folder_never_becomes_library_target() {
        let simple = watch_path_entry(
            "/".into(),
            &default_album_label(),
            false,
            FolderRules::default(),
            &albums(),
        );
        assert!(matches!(simple, WatchPathEntry::Simple(ref path) if path == "/"));

        let with_rules = watch_path_entry(
            "/".into(),
            &default_album_label(),
            false,
            FolderRules {
                ignore_hidden: true,
                ..FolderRules::default()
            },
            &albums(),
        );
        assert!(!with_rules.uploads_to_library());
        assert_eq!(with_rules.album_name(), Some("Mimick"));
    }

    #[test]
    fn test_format_sync_age_for_missing_timestamp() {
        assert_eq!(format_sync_age(None), "No successful sync yet");
    }

    #[test]
    fn test_format_sync_age_for_recent_timestamp() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64();
        assert_eq!(format_sync_age(Some(now - 30.0)), "Less than a minute ago");
        assert_eq!(format_sync_age(Some(now - 61.0)), "1 minute ago");
        assert_eq!(format_sync_age(Some(now - 660.0)), "11 minutes ago");
    }
}
