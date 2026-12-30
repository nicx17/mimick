//! Library window Offline Mode banner, main menu toggle, and sensitivity gating.

use std::rc::Rc;

use gettextrs::gettext;
use glib::clone;
use gtk::prelude::*;
use libadwaita as adw;

use crate::api_client::LibraryAlbum;
use crate::i18n::fill;
use crate::offline_cache::{OfflineAlbumStatus, OfflineSnapshot};

use super::{LibraryWindowUi, album_wiring, content_state, navigation, source_header};

pub(super) fn build_banner() -> adw::Banner {
    adw::Banner::builder()
        .title(gettext("Offline — showing cached library"))
        .button_label(gettext("Retry"))
        .revealed(false)
        .build()
}

pub(super) fn connect(ui: &Rc<LibraryWindowUi>) {
    let action = register_offline_action(ui);
    connect_banner_button(ui);
    apply_snapshot(ui, &action, ui.ctx.offline.snapshot());
    watch_offline_state(ui, action);
    watch_pinned_albums(ui);
}

fn register_offline_action(ui: &Rc<LibraryWindowUi>) -> gtk::gio::SimpleAction {
    let initial = ui.ctx.offline.is_manual_offline();
    let action = gtk::gio::SimpleAction::new_stateful("offline-mode", None, &initial.to_variant());
    let weak = Rc::downgrade(ui);
    action.connect_change_state(move |action, value| {
        let Some(enabled) = value.and_then(glib::Variant::get::<bool>) else {
            return;
        };
        action.set_state(&enabled.to_variant());
        if let Some(ui) = weak.upgrade() {
            toggle_manual_offline(&ui, enabled);
        }
    });
    ui.window.add_action(&action);
    action
}

fn toggle_manual_offline(ui: &Rc<LibraryWindowUi>, enabled: bool) {
    ui.ctx
        .offline
        .set_manual_offline(enabled, &ui.ctx.api_client, &ui.ctx.queue_manager);
    if !enabled {
        on_reconnected(ui);
    } else {
        content_state::update_footer(ui, None);
        super::load_albums(ui.clone());
        super::map::reload_map(ui);
        navigation::reload_current(ui);
    }
}

fn connect_banner_button(ui: &Rc<LibraryWindowUi>) {
    ui.controls.offline_banner.connect_button_clicked(clone!(
        #[weak]
        ui,
        move |_| {
            if ui.ctx.offline.is_manual_offline() {
                toggle_manual_offline(&ui, false);
                return;
            }
            retry_connection(ui.clone());
        }
    ));
}

fn retry_connection(ui: Rc<LibraryWindowUi>) {
    ui.controls.offline_banner.set_sensitive(false);
    glib::MainContext::default().spawn_local(async move {
        let connected = ui.ctx.api_client.check_connection().await;
        ui.controls.offline_banner.set_sensitive(true);
        if connected {
            ui.ctx.offline.set_auto_offline(false);
            on_reconnected(&ui);
        } else {
            ui.toasts.add_toast(adw::Toast::new(&gettext(
                "Still unable to reach the Immich server",
            )));
        }
    });
}

/// Called after coming back online (manually or automatically) to refresh views and pinned albums.
pub(super) fn on_reconnected(ui: &Rc<LibraryWindowUi>) {
    super::load_albums(ui.clone());
    super::load_status(ui.clone());
    ui.map.tiles.retry_failed();
    super::map::reload_map(ui);
    navigation::reload_current(ui);
    ui.ctx.offline.trigger_background_refresh(ui.ctx.clone());
}

fn watch_offline_state(ui: &Rc<LibraryWindowUi>, action: gtk::gio::SimpleAction) {
    let mut rx = ui.ctx.offline.subscribe();
    let mut was_offline = ui.ctx.offline.is_offline();
    let weak = Rc::downgrade(ui);
    glib::MainContext::default().spawn_local(async move {
        while rx.changed().await.is_ok() {
            let snap = *rx.borrow_and_update();
            let Some(ui) = weak.upgrade() else {
                break;
            };
            apply_snapshot(&ui, &action, snap);
            let now_offline = snap.is_offline();
            if now_offline && !was_offline {
                super::load_albums(ui.clone());
                super::map::reload_map(&ui);
                if album_wiring::on_albums_page(&ui) {
                    album_wiring::refresh_albums_view(ui.clone());
                }
            }
            was_offline = now_offline;
        }
    });
}

fn watch_pinned_albums(ui: &Rc<LibraryWindowUi>) {
    let mut rx = ui.ctx.offline.subscribe_albums();
    let weak = Rc::downgrade(ui);
    glib::MainContext::default().spawn_local(async move {
        while rx.changed().await.is_ok() {
            let _ = *rx.borrow_and_update();
            let Some(ui) = weak.upgrade() else {
                break;
            };
            if ui.content_stack.visible_child_name().as_deref() == Some("albums") {
                album_wiring::refresh_albums_view(ui.clone());
            }
            if ui.ctx.offline.is_offline() {
                super::load_albums(ui.clone());
                super::map::reload_map(&ui);
            }
            source_header::refresh(&ui);
        }
    });
}

fn apply_snapshot(
    ui: &Rc<LibraryWindowUi>,
    action: &gtk::gio::SimpleAction,
    snap: OfflineSnapshot,
) {
    if action.state().as_ref().and_then(glib::Variant::get::<bool>) != Some(snap.manual) {
        action.set_state(&snap.manual.to_variant());
    }
    let banner = &ui.controls.offline_banner;
    banner.set_revealed(snap.is_offline());
    let cache_on = crate::cache_manager::is_enabled();
    if snap.manual {
        banner.set_title(&if cache_on {
            gettext("Offline Mode — showing cached library")
        } else {
            gettext("Offline Mode — disk caching is off")
        });
        banner.set_button_label(Some(&gettext("Go Online")));
    } else if snap.auto_offline {
        banner.set_title(&if cache_on {
            gettext("Server unreachable — showing cached library")
        } else {
            gettext("Server unreachable — disk caching is off")
        });
        banner.set_button_label(Some(&gettext("Retry")));
    }
    apply_offline_sensitivity(ui, snap.is_offline());
}

/// Disable search and server-mutating controls while offline.
pub(super) fn apply_offline_sensitivity(ui: &LibraryWindowUi, offline: bool) {
    let online = !offline;
    ui.search_button.set_sensitive(online);
    ui.search_view.search_entry.set_sensitive(online);
    ui.search_view.search_button.set_sensitive(online);
    ui.search_view.filters_toggle.set_sensitive(online);
    ui.search_view.save_button.set_sensitive(online);
    ui.search_view.panel_search.set_sensitive(online);
    ui.albums.create_button.set_sensitive(online);
    ui.controls.upload_button.set_sensitive(online);
    set_bulk_mutations_sensitive(&ui.bulk, online);
}

fn set_bulk_mutations_sensitive(bulk: &super::window_layout::BulkParts, online: bool) {
    let buttons = [
        &bulk.delete,
        &bulk.share_link,
        &bulk.location,
        &bulk.date,
        &bulk.add_to_album,
        &bulk.remove_from_album,
        &bulk.archive,
        &bulk.stack,
        &bulk.favorite,
        &bulk.description,
        &bulk.tags,
        &bulk.rating,
        &bulk.link_live,
    ];
    for button in buttons {
        button.set_sensitive(online);
    }
    for (_, button) in &bulk.jobs {
        button.set_sensitive(online);
    }
}

/// Pin or unpin an album for offline access, showing a toast with status.
pub(super) fn toggle_album_offline(ui: &Rc<LibraryWindowUi>, album: LibraryAlbum) {
    if ui.ctx.offline.is_album_pinned(&album.id) {
        ui.ctx.offline.unpin_album(&album.id);
        ui.toasts.add_toast(adw::Toast::new(&fill(
            gettext("Removed offline copy of '{name}'"),
            &[("name", &album.album_name)],
        )));
        return;
    }
    if !crate::cache_manager::is_enabled() {
        ui.toasts.add_toast(adw::Toast::new(&gettext(
            "Enable Cache Files on Disk in Settings to save albums offline",
        )));
        return;
    }
    if ui.ctx.offline.is_offline() {
        ui.toasts.add_toast(adw::Toast::new(&gettext(
            "Connect to the server to make this album available offline",
        )));
        return;
    }
    let name = album.album_name.clone();
    ui.ctx.offline.start_pin_album(ui.ctx.clone(), album);
    ui.toasts.add_toast(adw::Toast::new(&fill(
        gettext("Downloading '{name}' for offline use…"),
        &[("name", &name)],
    )));
}

/// Human-readable status text for a pinned offline album, or `None` when not pinned.
pub(super) fn album_offline_detail(
    ctx: &crate::app_context::AppContext,
    album_id: &str,
) -> Option<String> {
    if !ctx.offline.is_album_pinned(album_id) {
        return None;
    }
    match ctx.offline.album_status(album_id) {
        OfflineAlbumStatus::Syncing { done, total } if total > 0 => Some(fill(
            gettext("Downloading offline ({done}/{total})…"),
            &[("done", &done.to_string()), ("total", &total.to_string())],
        )),
        OfflineAlbumStatus::Syncing { .. } => Some(gettext("Downloading for offline use…")),
        OfflineAlbumStatus::Ready { .. } => Some(gettext("Available offline")),
        OfflineAlbumStatus::Error(_) => Some(gettext("Offline sync incomplete")),
        OfflineAlbumStatus::NotPinned => None,
    }
}

/// Fill an empty-state `StatusPage` for a view that requires a server connection.
pub(super) fn show_offline_status(status: &adw::StatusPage) {
    status.set_icon_name(Some("network-offline-symbolic"));
    status.set_title(&gettext("Unavailable Offline"));
    status.set_description(Some(&gettext(
        "Connect to the Immich server or turn off Offline Mode to view this page.",
    )));
    status.set_visible(true);
}

/// Format a page-load error, adding the API-key permission hint only on HTTP 401/403.
pub(super) fn format_page_error(err: &str, permission: Option<&str>) -> String {
    let is_auth = err.contains("HTTP 401") || err.contains("HTTP 403");
    match permission.filter(|_| is_auth) {
        Some(perm) => fill(
            gettext("{err}\n\nYour API key needs the '{permission}' permission."),
            &[("err", err), ("permission", perm)],
        ),
        None => err.to_string(),
    }
}

/// Report a page-load error as an alert dialog when online; stay silent when offline.
pub(super) fn show_page_load_error(
    ui: &LibraryWindowUi,
    heading: &str,
    err: &str,
    permission: Option<&str>,
) {
    if !crate::cache_manager::is_enabled() {
        ui.toasts.add_toast(adw::Toast::new(&gettext(
            "Enable Cache Files on Disk in Settings to save albums offline",
        )));
        return;
    }
    if ui.ctx.offline.is_offline() {
        return;
    }
    let body = format_page_error(err, permission);
    super::context_menu::show_alert_dialog(ui, heading, &body);
}
