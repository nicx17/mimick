//! Album-folder link/unlink actions and sync execution helpers.

use crate::i18n::fill;
use gettextrs::gettext;
use std::rc::Rc;

use gtk::prelude::*;

use crate::library::LibraryWindowUi;
use crate::library::state::LibrarySource;

use super::refresh_album_link_row;

pub(super) async fn execute_sync_selections(
    ui: Rc<LibraryWindowUi>,
    album_id: String,
    album_name: String,
    watch_path: std::path::PathBuf,
    diff: crate::library::album_sync::AlbumDiff,
) {
    let queued =
        execute_selected_uploads(&ui, &album_id, &album_name, &watch_path, diff.to_upload).await;
    let (downloaded, failed) =
        execute_selected_downloads(&ui, &album_id, &album_name, watch_path, diff.to_download).await;
    let remote_deleted =
        execute_selected_remote_deletes(&ui, &album_id, diff.to_delete_remote).await;
    let (local_deleted, local_delete_failed) =
        execute_selected_local_deletes(&ui, diff.to_delete_local).await;

    log::info!(
        "Album sync done: {} queued for upload, {} downloaded, {} download failures, {} moved to Immich trash, {} local trashed, {} local trash failures",
        queued,
        downloaded,
        failed,
        remote_deleted,
        local_deleted,
        local_delete_failed
    );
    if queued > 0 || downloaded > 0 || remote_deleted > 0 || local_deleted > 0 {
        crate::library::controls::refresh_library_after_mutation(ui.clone(), true);
    }
}

async fn execute_selected_uploads(
    ui: &Rc<LibraryWindowUi>,
    album_id: &str,
    album_name: &str,
    watch_path: &std::path::Path,
    assets: Vec<crate::library::album_sync::LocalEntry>,
) -> usize {
    if assets.is_empty() {
        return 0;
    }
    crate::library::album_sync::execute_uploads(
        ui.ctx.clone(),
        album_id.to_string(),
        album_name.to_string(),
        watch_path.to_path_buf(),
        assets,
    )
    .await
}

async fn execute_selected_downloads(
    ui: &Rc<LibraryWindowUi>,
    album_id: &str,
    album_name: &str,
    watch_path: std::path::PathBuf,
    assets: Vec<crate::api_client::LibraryAsset>,
) -> (usize, usize) {
    if assets.is_empty() {
        return (0, 0);
    }
    crate::library::album_sync::execute_downloads(
        ui.ctx.clone(),
        watch_path,
        Some(album_id.to_string()),
        Some(album_name.to_string()),
        assets,
    )
    .await
}

async fn execute_selected_remote_deletes(
    ui: &Rc<LibraryWindowUi>,
    album_id: &str,
    assets: Vec<crate::api_client::LibraryAsset>,
) -> usize {
    if assets.is_empty() {
        return 0;
    }
    crate::library::album_sync::execute_remote_deletions(ui.ctx.clone(), album_id, assets).await
}

async fn execute_selected_local_deletes(
    ui: &Rc<LibraryWindowUi>,
    assets: Vec<crate::library::album_sync::LocalEntry>,
) -> (usize, usize) {
    if assets.is_empty() {
        return (0, 0);
    }
    crate::library::album_sync::execute_local_deletions(ui.ctx.clone(), assets).await
}

pub(super) fn handle_album_link_click(ui: Rc<LibraryWindowUi>) {
    let source = ui.ctx.library_state.lock().source.clone();
    let LibrarySource::Album {
        id: album_id,
        name: album_name,
    } = source
    else {
        return;
    };

    let entries = ui.ctx.live_watch_paths.lock().clone();
    let already_linked = crate::config::watch_entry_for_album(&album_name, &entries).is_some();

    if already_linked {
        unlink_album(ui.clone(), &album_name);
        return;
    }

    let dialog = gtk::FileDialog::builder()
        .title(fill(
            gettext("Link folder for album '{album_name}'"),
            &[("album_name", &album_name.to_string())],
        ))
        .build();
    let ui_for_pick = ui.clone();
    let album_name_for_pick = album_name.clone();
    let album_id_for_pick = album_id.clone();
    dialog.select_folder(Some(&ui.window), gtk::gio::Cancellable::NONE, move |res| {
        let Ok(folder) = res else { return };
        let Some(path) = folder.path() else { return };
        link_album_to_path(
            ui_for_pick.clone(),
            album_id_for_pick.clone(),
            album_name_for_pick.clone(),
            path,
        );
    });
}

fn unlink_album(ui: Rc<LibraryWindowUi>, album_name: &str) {
    {
        let mut config = ui.ctx.config.write();
        config
            .data
            .watch_paths
            .retain(|entry| entry.album_name() != Some(album_name));
        if !config.save() {
            log::error!("Failed to save config after unlink");
            return;
        }
        *ui.ctx.live_watch_paths.lock() = config.data.watch_paths.clone();
    }
    let source_after = ui.ctx.library_state.lock().source.clone();
    refresh_album_link_row(&ui, &source_after);
}

fn link_album_to_path(
    ui: Rc<LibraryWindowUi>,
    album_id: String,
    album_name: String,
    path: std::path::PathBuf,
) {
    let path_string = path.to_string_lossy().to_string();
    {
        let mut config = ui.ctx.config.write();
        config
            .data
            .watch_paths
            .retain(|entry| entry.album_name() != Some(album_name.as_str()));
        config
            .data
            .watch_paths
            .push(crate::config::WatchPathEntry::WithConfig {
                path: path_string,
                album_id: Some(album_id),
                album_name: Some(album_name),
                rules: crate::config::FolderRules::default(),
            });
        if !config.save() {
            log::error!("Failed to save config after link");
            return;
        }
        *ui.ctx.live_watch_paths.lock() = config.data.watch_paths.clone();
    }
    let source_after = ui.ctx.library_state.lock().source.clone();
    refresh_album_link_row(&ui, &source_after);
}
