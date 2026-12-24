//! Download flow, video handoff, and transfer-tracking helpers.
//!
//! Streams the original-quality asset from the server into a local file,
//! updating the progress bar and transfer rate display. Video files can
//! be handed off to an app the user picks after download.

use crate::i18n::{fill, plural_n};
use gettextrs::{gettext, ngettext};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use glib::clone;
use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::api_client::TransferProgressCallback;
use crate::app_context::AppContext;
use crate::library::state::LibrarySource;
use crate::state_manager::TransferDirection;

use super::LibraryWindowUi;

pub(super) fn begin_download_session(ctx: &Arc<AppContext>, item_label: String) {
    let state_ref = ctx.state.clone();
    let mut state = state_ref.lock();
    let route = state.active_server_route.clone();
    state
        .transfer
        .begin_group(TransferDirection::Download, Some(item_label), route);
}

pub(super) fn track_download_item(
    ctx: &Arc<AppContext>,
    item_id: String,
    item_label: Option<String>,
    total_bytes: Option<u64>,
) -> TransferProgressCallback {
    let state_ref = ctx.state.clone();
    {
        let mut state = state_ref.lock();
        let route = state.active_server_route.clone();
        state.transfer.register_item(
            TransferDirection::Download,
            item_id.clone(),
            total_bytes,
            item_label,
            route,
        );
    }
    Arc::new(move |bytes_done, total_bytes| {
        let mut state = state_ref.lock();
        if let Some(total_bytes) = total_bytes {
            let current = state
                .transfer
                .active_item_totals
                .get(&item_id)
                .copied()
                .unwrap_or(0);
            if current == 0 {
                state.transfer.update_item_total(&item_id, total_bytes);
            }
        }
        let route = state.active_server_route.clone();
        state
            .transfer
            .update_item_bytes(TransferDirection::Download, &item_id, bytes_done, route);
    })
}

pub(super) fn finish_download_item(ctx: &Arc<AppContext>, item_id: &str) {
    let mut state = ctx.state.lock();
    let route = state.active_server_route.clone();
    state
        .transfer
        .finish_item(TransferDirection::Download, item_id, route);
}

/// Hand a local file off to the user's default app via `xdg-open`/equivalent.
pub(super) fn open_local_with_default_app(path: &str) {
    let uri = format!("file://{}", path);
    if let Err(err) =
        gtk::gio::AppInfo::launch_default_for_uri(&uri, None::<&gtk::gio::AppLaunchContext>)
    {
        log::warn!("Failed to open {}: {}", uri, err);
    }
}

pub(super) fn spawn_video_handoff(ui: Rc<LibraryWindowUi>, asset_id: String, filename: String) {
    glib::MainContext::default().spawn_local(async move {
        let Some(cache_dir) = crate::profile::cache_dir().map(|p| p.join("video")) else {
            return;
        };
        let _ = tokio::fs::create_dir_all(&cache_dir).await;
        let safe_name =
            crate::sanitize::safe_filename(&filename).unwrap_or_else(|| asset_id.clone());
        let path = cache_dir.join(&safe_name);
        if !path.exists()
            && let Err(err) = {
                begin_download_session(&ui.ctx, filename.clone());
                let progress =
                    track_download_item(&ui.ctx, asset_id.clone(), Some(filename.clone()), None);
                let result = ui
                    .ctx
                    .api_client
                    .download_original_to_file(&asset_id, &path, Some(progress))
                    .await;
                finish_download_item(&ui.ctx, &asset_id);
                result
            }
        {
            log::warn!("Video handoff failed for {}: {}", asset_id, err);
            return;
        }
        open_with_chooser(&ui.window, &path);
    });
}

pub(super) fn open_with_chooser(window: &impl IsA<gtk::Window>, path: &Path) {
    let launcher = gtk::FileLauncher::new(Some(&gtk::gio::File::for_path(path)));
    launcher.set_always_ask(true);
    let shown = path.display().to_string();
    launcher.launch(
        Some(window),
        None::<&gtk::gio::Cancellable>,
        move |result| {
            if let Err(err) = result {
                log::debug!("Open with for {} ended: {}", shown, err);
            }
        },
    );
}

fn is_asset_offline(ui: &LibraryWindowUi, asset_id: &str) -> bool {
    let model = &ui.grid.model;
    (0..model.n_items()).any(|i| {
        model
            .item(i)
            .and_downcast::<super::asset_object::AssetObject>()
            .is_some_and(|obj| obj.id() == asset_id && obj.is_offline())
    })
}

pub(super) fn start_download(ui: Rc<LibraryWindowUi>, asset_id: String, filename: String) {
    if is_asset_offline(&ui, &asset_id) {
        ui.toasts.add_toast(libadwaita::Toast::new(&gettext(
            "This file is offline on the Immich server.",
        )));
        return;
    }
    begin_download_session(&ui.ctx, filename.clone());
    glib::MainContext::default().spawn_local(clone!(
        #[strong]
        ui,
        async move {
            let Some(target_dir) = ensure_download_target(&ui).await else {
                return;
            };
            let safe_name =
                crate::sanitize::safe_filename(&filename).unwrap_or_else(|| asset_id.clone());
            let output_path = target_dir.join(&safe_name);
            if output_path.exists() && !show_overwrite_dialog(&ui, &safe_name).await {
                return;
            }
            match do_download(&ui, &asset_id, &output_path).await {
                Ok(()) => toast_saved(
                    &ui,
                    &fill(
                        gettext("Saved {safe_name}"),
                        &[("safe_name", &safe_name.to_string())],
                    ),
                    &target_dir,
                ),
                Err(err) => {
                    super::context_menu::show_error_toast(&ui, &gettext("Download failed"), &err)
                }
            }
        }
    ));
}

#[derive(Clone, Copy)]
enum ConflictAction {
    Skip,
    Overwrite,
    Rename,
}

pub(super) fn start_download_group(ui: Rc<LibraryWindowUi>, downloads: Vec<(String, String)>) {
    let online = filter_online_downloads(&ui, downloads);
    if online.is_empty() {
        return;
    }
    begin_download_session(
        &ui.ctx,
        fill(
            ngettext("{n} item", "{n} items", plural_n(online.len())),
            &[("n", &online.len().to_string())],
        ),
    );
    glib::MainContext::default().spawn_local(clone!(
        #[strong]
        ui,
        async move { run_download_batch(ui, online).await }
    ));
}

fn filter_online_downloads(
    ui: &LibraryWindowUi,
    downloads: Vec<(String, String)>,
) -> Vec<(String, String)> {
    let total = downloads.len();
    let online: Vec<(String, String)> = downloads
        .into_iter()
        .filter(|(id, _)| !is_asset_offline(ui, id))
        .collect();
    if online.is_empty() {
        ui.toasts.add_toast(libadwaita::Toast::new(&gettext(
            "Selected files are offline on the Immich server.",
        )));
        return online;
    }
    let skipped = total - online.len();
    if skipped > 0 {
        let msg = fill(
            ngettext(
                "Skipped {n} offline file",
                "Skipped {n} offline files",
                plural_n(skipped),
            ),
            &[("n", &skipped.to_string())],
        );
        ui.toasts.add_toast(libadwaita::Toast::new(&msg));
    }
    online
}

async fn run_download_batch(ui: Rc<LibraryWindowUi>, downloads: Vec<(String, String)>) {
    let Some(target_dir) = ensure_download_target(&ui).await else {
        return;
    };
    let (mut succeeded, mut failed, mut skipped) = (0_u32, 0_u32, 0_u32);
    let mut conflict_policy: Option<ConflictAction> = None;
    for (asset_id, filename) in &downloads {
        let safe_name =
            crate::sanitize::safe_filename(filename).unwrap_or_else(|| asset_id.clone());
        let mut output_path = target_dir.join(&safe_name);
        if output_path.exists() {
            match resolve_conflict(&ui, &safe_name, &mut conflict_policy).await {
                ConflictAction::Skip => {
                    skipped += 1;
                    continue;
                }
                ConflictAction::Overwrite => {}
                ConflictAction::Rename => output_path = unique_path(&target_dir, &safe_name),
            }
        }
        match do_download(&ui, asset_id, &output_path).await {
            Ok(()) => succeeded += 1,
            Err(_) => failed += 1,
        }
    }
    ui.grid.selection.unselect_all();
    ui.select_toggle.set_active(false);
    show_batch_summary(&ui, succeeded, failed, skipped, &target_dir);
}

async fn resolve_conflict(
    ui: &LibraryWindowUi,
    filename: &str,
    policy: &mut Option<ConflictAction>,
) -> ConflictAction {
    if let Some(a) = *policy {
        return a;
    }
    let (action, apply_all) = show_batch_conflict_dialog(ui, filename).await;
    if apply_all {
        *policy = Some(action);
    }
    action
}

fn show_batch_summary(
    ui: &LibraryWindowUi,
    succeeded: u32,
    failed: u32,
    skipped: u32,
    target_dir: &Path,
) {
    let message = batch_summary(succeeded, failed, skipped);
    if succeeded == 0 {
        ui.toasts.add_toast(libadwaita::Toast::new(&message));
    } else {
        toast_saved(ui, &message, target_dir);
    }
}

/// One line for a finished batch, e.g. "Downloaded 12 items · 2 skipped".
fn batch_summary(succeeded: u32, failed: u32, skipped: u32) -> String {
    let mut parts = vec![if succeeded == 0 {
        gettext("Nothing downloaded")
    } else {
        fill(
            gettext("Downloaded {items}"),
            &[(
                "items",
                &super::header_format::count_label(succeeded.into()),
            )],
        )
    }];
    if skipped > 0 {
        parts.push(fill(
            ngettext("{n} skipped", "{n} skipped", plural_n(skipped)),
            &[("n", &skipped.to_string())],
        ));
    }
    if failed > 0 {
        parts.push(fill(
            ngettext("{n} failed", "{n} failed", plural_n(failed)),
            &[("n", &failed.to_string())],
        ));
    }
    parts.join(" · ")
}

fn toast_saved(ui: &LibraryWindowUi, message: &str, dir: &Path) {
    let dir = dir.display().to_string();
    ui.toasts.add_toast(super::dialogs::toast_with_action(
        message,
        &gettext("Open Folder"),
        move || open_local_with_default_app(&dir),
    ));
}

async fn do_download(
    ui: &Rc<LibraryWindowUi>,
    asset_id: &str,
    output_path: &Path,
) -> Result<(), String> {
    let item_label = output_path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| output_path.display().to_string());
    let progress = track_download_item(&ui.ctx, asset_id.to_string(), Some(item_label), None);
    let result = ui
        .ctx
        .api_client
        .download_original_to_file(asset_id, output_path, Some(progress))
        .await;
    finish_download_item(&ui.ctx, asset_id);
    if result.is_ok() {
        let session_finished = !ui.ctx.state.lock().transfer.active;
        if should_refresh_after_download(ui) && session_finished {
            super::refresh_library_after_mutation(ui.clone(), true);
        }
    }
    result
}

async fn show_overwrite_dialog(ui: &LibraryWindowUi, filename: &str) -> bool {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx = std::cell::Cell::new(Some(tx));
    let dialog = libadwaita::AlertDialog::builder()
        .heading(gettext("File already exists"))
        .body(fill(
            gettext("\"{name}\" already exists. Overwrite?"),
            &[("name", filename)],
        ))
        .build();
    dialog.add_response("skip", &gettext("Skip"));
    dialog.add_response("overwrite", &gettext("Overwrite"));
    dialog.set_response_appearance("overwrite", libadwaita::ResponseAppearance::Destructive);
    dialog.connect_response(None, move |_, response| {
        if let Some(tx) = tx.take() {
            let _ = tx.send(response == "overwrite");
        }
    });
    dialog.present(Some(&ui.window));
    rx.await.unwrap_or(false)
}

async fn show_batch_conflict_dialog(
    ui: &LibraryWindowUi,
    filename: &str,
) -> (ConflictAction, bool) {
    let (tx, rx) = tokio::sync::oneshot::channel::<(ConflictAction, bool)>();
    let tx = std::cell::Cell::new(Some(tx));
    let dialog = libadwaita::AlertDialog::builder()
        .heading(gettext("File already exists"))
        .body(fill(
            gettext("\"{name}\" already exists in the download folder."),
            &[("name", filename)],
        ))
        .build();
    let apply_all = gtk::CheckButton::builder()
        .label(gettext("Apply to all remaining conflicts"))
        .build();
    dialog.set_extra_child(Some(&apply_all));
    dialog.add_response("skip", &gettext("Skip"));
    dialog.add_response("rename", &gettext("Rename"));
    dialog.add_response("overwrite", &gettext("Overwrite"));
    dialog.set_response_appearance("overwrite", libadwaita::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("rename"));
    dialog.connect_response(
        None,
        clone!(
            #[weak]
            apply_all,
            move |_, response| {
                let all = apply_all.is_active();
                let action = match response {
                    "rename" => ConflictAction::Rename,
                    "overwrite" => ConflictAction::Overwrite,
                    _ => ConflictAction::Skip,
                };
                if let Some(tx) = tx.take() {
                    let _ = tx.send((action, all));
                }
            }
        ),
    );
    dialog.present(Some(&ui.window));
    rx.await.unwrap_or((ConflictAction::Skip, false))
}

pub(super) fn unique_path(dir: &Path, filename: &str) -> PathBuf {
    let name = Path::new(filename);
    let stem = name
        .file_stem()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or(filename);
    let ext = name.extension().and_then(std::ffi::OsStr::to_str);
    for i in 1..1000 {
        let candidate = match ext {
            Some(e) => dir.join(format!("{} ({}).{}", stem, i, e)),
            None => dir.join(format!("{} ({})", stem, i)),
        };
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{}_copy", filename))
}

pub(super) async fn ensure_download_target(ui: &LibraryWindowUi) -> Option<PathBuf> {
    if let Some(path) = ui.ctx.config.read().data.download_target_path.clone() {
        return Some(PathBuf::from(path));
    }

    let (tx, rx) = tokio::sync::oneshot::channel();
    let dialog = gtk::FileDialog::builder()
        .title(gettext("Choose Download Folder"))
        .build();
    dialog.select_folder(Some(&ui.window), gtk::gio::Cancellable::NONE, move |res| {
        let _ = tx.send(
            res.ok()
                .and_then(|folder| folder.path())
                .map(|path| path.to_path_buf()),
        );
    });
    let path = rx.await.ok().flatten()?;

    let (save_tx, save_rx) = tokio::sync::oneshot::channel::<bool>();
    let save_tx = std::cell::Cell::new(Some(save_tx));
    let confirm = libadwaita::AlertDialog::builder()
        .heading(gettext("Save as default?"))
        .body(fill(
            gettext("Always download to {path}?"),
            &[("path", &path.display().to_string())],
        ))
        .build();
    confirm.add_response("once", &gettext("Just Once"));
    confirm.add_response("always", &gettext("Always"));
    confirm.set_default_response(Some("always"));
    confirm.connect_response(None, move |dlg, response| {
        if let Some(tx) = save_tx.take() {
            let _ = tx.send(response == "always");
        }
        dlg.close();
    });
    confirm.present(Some(&ui.window));

    if save_rx.await.unwrap_or(false) {
        let mut config = ui.ctx.config.write();
        config.data.download_target_path = Some(path.to_string_lossy().to_string());
        let _ = config.save();
    }
    Some(path)
}

pub(super) fn should_refresh_after_download(ui: &LibraryWindowUi) -> bool {
    matches!(
        ui.ctx.library_state.lock().source,
        LibrarySource::LocalAll
            | LibrarySource::LocalSearch { .. }
            | LibrarySource::Unified
            | LibrarySource::UnifiedSearch { .. }
            | LibrarySource::AlbumLocal { .. }
            | LibrarySource::AlbumUnified { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::batch_summary;

    #[test]
    fn batch_summary_reads_as_one_line() {
        assert_eq!(batch_summary(12, 0, 0), "Downloaded 12 items");
        assert_eq!(
            batch_summary(1, 1, 2),
            "Downloaded 1 item · 2 skipped · 1 failed"
        );
        assert_eq!(batch_summary(0, 0, 3), "Nothing downloaded · 3 skipped");
    }
}
