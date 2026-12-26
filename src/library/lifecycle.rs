//! Library window startup bootstrap, periodic server/transfer polling, and user-id caching.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;

use crate::app_context::AppContext;

use super::album_wiring::connect_albums_create;
use super::content_state::{update_footer, update_transfer_ui};
use super::controls::refresh_library_after_mutation;
use super::source_loading::{load_albums, load_status};
use super::{LibraryWindowUi, account, admin, features, inbox, navigation, offline_ui};

/// Bootstrap initial data loading and background tasks for the library window.
pub(super) fn bootstrap_window(ui: Rc<LibraryWindowUi>) {
    load_albums(ui.clone());
    load_status(ui.clone());
    features::load(&ui);
    fetch_current_user(ui.clone());
    connect_albums_create(ui.clone());
    account::connect(&ui);
    admin::connect(&ui);
    let timers = vec![
        spawn_server_ping_loop(ui.clone()),
        spawn_transfer_poll_loop(ui.clone()),
        inbox::connect(&ui),
    ];
    stop_timers_on_close(&ui.window, timers);
    navigation::restore(&ui);
}

fn stop_timers_on_close(window: &libadwaita::ApplicationWindow, timers: Vec<glib::SourceId>) {
    let timers = RefCell::new(timers);
    window.connect_close_request(move |_| {
        for timer in timers.borrow_mut().drain(..) {
            timer.remove();
        }
        glib::Propagation::Proceed
    });
}

fn spawn_server_ping_loop(ui: Rc<LibraryWindowUi>) -> glib::SourceId {
    let weak = Rc::downgrade(&ui);
    glib::timeout_add_seconds_local(5, move || {
        let Some(ui_for_tick) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        glib::MainContext::default().spawn_local(async move {
            poll_server_connection(&ui_for_tick).await;
        });
        glib::ControlFlow::Continue
    })
}

async fn poll_server_connection(ui: &Rc<LibraryWindowUi>) {
    if ui.ctx.offline.is_manual_offline() {
        update_footer(ui, None);
        return;
    }
    let was_offline = ui.ctx.offline.is_offline();
    let connected = ui.ctx.api_client.check_connection().await;
    ui.ctx.offline.set_auto_offline(!connected);
    let route = ui.ctx.api_client.active_route_label().await;
    if was_offline && connected {
        offline_ui::on_reconnected(ui);
    } else if route.is_some() {
        refetch_missing_stats(ui).await;
    }
    update_footer(ui, route);
}

async fn refetch_missing_stats(ui: &LibraryWindowUi) {
    let missing_stats = {
        let state = ui.ctx.library_state.lock();
        state.status.stats.is_none() || state.status.about.is_none()
    };
    if !missing_stats {
        return;
    }
    let api = &ui.ctx.api_client;
    let (stats, about) = tokio::join!(api.fetch_server_stats(), api.fetch_server_about());
    let (stats, about) = (stats.ok(), about.ok());
    if stats.is_some() || about.is_some() {
        let mut state = ui.ctx.library_state.lock();
        state.set_status(stats, about);
    }
}

/// Start a quick periodic polling loop updating the transfer progress bar UI.
fn spawn_transfer_poll_loop(ui: Rc<LibraryWindowUi>) -> glib::SourceId {
    let weak = Rc::downgrade(&ui);
    glib::timeout_add_local(std::time::Duration::from_millis(250), move || {
        let Some(ui) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        let completed_batches = ui.ctx.state.lock().completed_upload_batches;
        if completed_batches != ui.interaction.last_seen_upload_batch.get() {
            ui.interaction.last_seen_upload_batch.set(completed_batches);
            refresh_library_after_mutation(ui.clone(), true);
        }
        update_transfer_ui(&ui);
        glib::ControlFlow::Continue
    })
}

/// Fetch current logged-in API user ID and store it in app context.
fn fetch_current_user(ui: Rc<LibraryWindowUi>) {
    glib::MainContext::default().spawn_local(async move {
        if let Ok(account) = ui.ctx.api_client.fetch_account().await {
            crate::offline_cache::metadata::save_current_user_id(&account.id);
            *ui.ctx.current_user_id.lock() = Some(account.id);
            admin::set_enabled(&ui, account.is_admin);
            if !ui.ctx.offline.is_offline() {
                ui.ctx.offline.trigger_background_refresh(ui.ctx.clone());
            }
        } else {
            ensure_current_user_id(&ui.ctx).await;
        }
    });
}

/// The API key's user id, fetched and cached on first use (falls back to disk offline).
pub(super) async fn ensure_current_user_id(ctx: &AppContext) -> Option<String> {
    if let Some(id) = ctx.current_user_id.lock().clone() {
        return Some(id);
    }
    match ctx.api_client.fetch_current_user_id().await {
        Ok(id) => {
            crate::offline_cache::metadata::save_current_user_id(&id);
            *ctx.current_user_id.lock() = Some(id.clone());
            Some(id)
        }
        Err(err) => {
            log::warn!("Could not fetch current user id: {}", err);
            let cached = crate::offline_cache::metadata::load_current_user_id().await;
            if let Some(id) = cached.clone() {
                *ctx.current_user_id.lock() = Some(id);
            }
            cached
        }
    }
}
