//! Stateful actions for the Upload Staging window: adding, removing, selecting,
//! choosing album/location, queuing uploads, and tile context menus.

use crate::i18n::{fill, plural_n};
use gettextrs::{gettext, ngettext};
use std::path::PathBuf;
use std::rc::Rc;

use gtk::gio;
use gtk::prelude::*;
use libadwaita as adw;

use crate::config::FixedLocation;
use crate::library::album_picker;
use crate::library::asset_object::AssetObject;
use crate::library::context_menu::Menu;
use crate::library::download::open_with_chooser;
use crate::library::{GeoPoint, pick_location, upload_picker};
use crate::upload_location::UploadLocation;

use super::StagingUi;
use super::model_helpers::{
    active_upload_targets, build_staging_assets, compact_location, count_selected,
    done_description, existing_local_paths, header_subtitle, partition_incoming, selected_ids,
    sum_bytes, upload_button_label, upload_toast_text,
};
use super::preview::present_preview;

/// Refresh header subtitle, selection buttons, destination/location pills,
/// CTA upload button, and visible stack page from live model state.
pub(super) fn sync_ui_state(ui: &StagingUi) {
    let total = ui.content.grid.model.n_items();
    let selected = count_selected(&ui.content.grid.selection);
    let total_bytes = sum_bytes(&ui.content.grid.model, None);
    let sel_bytes = if selected > 0 {
        sum_bytes(&ui.content.grid.model, Some(&ui.content.grid.selection))
    } else {
        total_bytes
    };

    ui.header
        .title
        .set_subtitle(&header_subtitle(selected, total, sel_bytes));

    sync_selection_controls(ui, selected, total);
    sync_footer_controls(ui, selected, total);
    sync_stack_page(ui, total);
}

fn sync_selection_controls(ui: &StagingUi, selected: u32, total: u32) {
    let has_items = total > 0;
    ui.header.select_toggle.set_sensitive(has_items);
    if !has_items && ui.header.select_toggle.is_active() {
        ui.header.select_toggle.set_active(false);
    }
    let in_select = ui.header.select_toggle.is_active();
    ui.header.select_all_btn.set_visible(in_select && has_items);
    let all_selected = has_items && selected == total;
    ui.header.select_all_btn.set_icon_name(if all_selected {
        "edit-clear-all-symbolic"
    } else {
        "edit-select-all-symbolic"
    });
    ui.header
        .select_all_btn
        .set_tooltip_text(Some(&if all_selected {
            gettext("Deselect all")
        } else {
            gettext("Select all")
        }));
    ui.header.remove_btn.set_visible(selected > 0);
}

fn sync_footer_controls(ui: &StagingUi, selected: u32, total: u32) {
    let album = ui.target_album.borrow().clone();
    match album {
        Some((_, name)) => {
            ui.footer
                .album_content
                .set_icon_name("folder-pictures-symbolic");
            ui.footer.album_content.set_label(&name);
            ui.footer.album_clear_btn.set_visible(true);
        }
        None => {
            ui.footer
                .album_content
                .set_icon_name("mimick-library-symbolic");
            ui.footer.album_content.set_label(&gettext("Library"));
            ui.footer.album_clear_btn.set_visible(false);
        }
    }

    let loc = ui.target_location.borrow().clone();
    match loc {
        Some(fixed) => {
            ui.footer
                .location_content
                .set_label(&compact_location(&fixed));
            ui.footer.location_clear_btn.set_visible(true);
        }
        None => {
            ui.footer.location_content.set_label(&gettext("Location"));
            ui.footer.location_clear_btn.set_visible(false);
        }
    }

    let uploading = ui.uploading.get();
    ui.footer.upload_spinner.set_visible(uploading);
    ui.footer.upload_spinner.set_spinning(uploading);
    ui.footer.upload_btn.set_sensitive(!uploading && total > 0);
    ui.footer
        .upload_label
        .set_label(&upload_button_label(selected, total, uploading));
    ui.footer.root.set_visible(total > 0);
}

fn sync_stack_page(ui: &StagingUi, total: u32) {
    let visible = ui.content.stack.visible_child_name();
    if total > 0 {
        ui.content.stack.set_visible_child_name("grid");
    } else if visible.as_deref() != Some("done") {
        ui.content.stack.set_visible_child_name("empty");
    }
}

/// Filter, deduplicate, and append `paths` into the staging grid.
pub(super) fn append_paths(ui: &StagingUi, paths: Vec<PathBuf>, show_toast: bool) {
    let existing = existing_local_paths(&ui.content.grid.model);
    let (accepted, unsupported, duplicates) = partition_incoming(paths, &existing);
    if !accepted.is_empty() {
        let assets = build_staging_assets(&accepted);
        ui.content.grid.model.append_objects(&assets);
        ui.content.stack.set_visible_child_name("grid");
    }
    sync_ui_state(ui);
    if show_toast {
        show_add_feedback(ui, accepted.len(), unsupported, duplicates);
    }
}

fn show_add_feedback(ui: &StagingUi, added: usize, unsupported: usize, duplicates: usize) {
    let msg = if added == 0 && unsupported > 0 {
        gettext("No supported media files to add")
    } else if added == 0 && duplicates > 0 {
        gettext("Already staged for upload")
    } else if unsupported > 0 {
        fill(
            ngettext(
                "Added {n} file ({skipped} unsupported skipped)",
                "Added {n} files ({skipped} unsupported skipped)",
                plural_n(added),
            ),
            &[
                ("n", &added.to_string()),
                ("skipped", &unsupported.to_string()),
            ],
        )
    } else {
        return;
    };
    ui.content.toasts.add_toast(adw::Toast::new(&msg));
}

pub(super) fn open_add_files_dialog(ui: &Rc<StagingUi>) {
    let dialog = gtk::FileDialog::builder()
        .title(gettext("Add Files to Upload"))
        .modal(true)
        .build();
    let (ui_add, win) = (ui.clone(), ui.window.clone());
    dialog.open_multiple(Some(&win), gio::Cancellable::NONE, move |res| {
        let Ok(files) = res else {
            return;
        };
        let paths = upload_picker::picked_paths(&files);
        if !paths.is_empty() {
            append_paths(&ui_add, paths, true);
        }
    });
}

pub(super) fn toggle_select_all(ui: &StagingUi) {
    let sel = &ui.content.grid.selection;
    let total = sel.n_items();
    if total == 0 {
        return;
    }
    if !ui.header.select_toggle.is_active() {
        ui.header.select_toggle.set_active(true);
    }
    if count_selected(sel) == total {
        sel.unselect_all();
    } else {
        sel.select_all();
    }
    sync_ui_state(ui);
}

pub(super) fn remove_selected(ui: &StagingUi) {
    let ids = selected_ids(&ui.content.grid.selection);
    if ids.is_empty() {
        return;
    }
    ui.content.grid.selection.unselect_all();
    ui.content.grid.model.remove_ids(&ids);
    sync_ui_state(ui);
}

pub(super) fn remove_single(ui: &StagingUi, asset_id: &str) {
    ui.content.grid.model.remove_ids(&[asset_id.to_string()]);
    sync_ui_state(ui);
}

pub(super) fn pick_destination_album(ui: &Rc<StagingUi>) {
    let total = ui.content.grid.model.n_items();
    let selected = count_selected(&ui.content.grid.selection);
    let count = if selected > 0 { selected } else { total } as usize;
    let ui_pick = ui.clone();
    album_picker::choose(
        ui.window.upcast_ref(),
        ui.ctx.clone(),
        gettext("Choose Destination Album"),
        count,
        Rc::new(move |id, name| {
            *ui_pick.target_album.borrow_mut() = Some((id, name));
            sync_ui_state(&ui_pick);
        }),
    );
}

pub(super) fn pick_staging_location(ui: &Rc<StagingUi>) {
    let initial = ui
        .target_location
        .borrow()
        .as_ref()
        .and_then(|loc| GeoPoint::new(loc.latitude, loc.longitude));
    let cfg = ui.ctx.config.read().data.clone();
    let subtitle = gettext("Optional location for staged uploads");
    let ui_pick = ui.clone();
    pick_location(
        &ui.window,
        ui.ctx.api_client.clone(),
        &cfg,
        &subtitle,
        initial,
        Rc::new(move |point, label| {
            *ui_pick.target_location.borrow_mut() = FixedLocation::new(point.lat, point.lon, label);
            sync_ui_state(&ui_pick);
        }),
    );
}

pub(super) fn run_upload(ui: &Rc<StagingUi>) {
    if ui.uploading.get() {
        return;
    }
    let targets = active_upload_targets(&ui.content.grid.selection);
    if targets.is_empty() {
        return;
    }
    let ids: Vec<String> = targets.iter().map(|(id, _)| id.clone()).collect();
    let paths: Vec<PathBuf> = targets.into_iter().map(|(_, path)| path).collect();
    let album = ui.target_album.borrow().clone();
    let album_label = album.as_ref().map(|(_, name)| name.clone());
    let location = ui
        .target_location
        .borrow()
        .as_ref()
        .and_then(|loc| GeoPoint::new(loc.latitude, loc.longitude))
        .map(|pt| UploadLocation::from_point(pt, false));

    ui.uploading.set(true);
    sync_ui_state(ui);

    let ui_done = ui.clone();
    upload_picker::spawn_enqueue_with_options(
        ui.ctx.clone(),
        album,
        location,
        paths,
        move |queued, skipped| finish_upload(&ui_done, &ids, album_label, queued, skipped),
    );
}

fn finish_upload(
    ui: &StagingUi,
    ids: &[String],
    album_label: Option<String>,
    queued: usize,
    skipped: usize,
) {
    ui.uploading.set(false);
    if queued > 0 {
        ui.content.grid.selection.unselect_all();
        ui.content.grid.model.remove_ids(ids);
    }
    let remaining = ui.content.grid.model.n_items();
    if remaining == 0 && queued > 0 {
        let desc = done_description(queued, skipped, album_label.as_deref());
        ui.content.done_page.set_description(Some(&desc));
        ui.content.stack.set_visible_child_name("done");
    } else {
        let msg = upload_toast_text(queued, skipped, album_label.as_deref());
        ui.content.toasts.add_toast(adw::Toast::new(&msg));
    }
    sync_ui_state(ui);
}

pub(super) fn show_tile_menu(ui: &Rc<StagingUi>, index: u32, x: f64, y: f64) {
    let Some(item) = ui
        .content
        .grid
        .model
        .item(index)
        .and_downcast::<AssetObject>()
    else {
        return;
    };
    let menu = Menu::new(&ui.content.grid.canvas, x, y);
    menu.heading(&item.filename());
    populate_tile_menu(&menu, ui, &item, index);
    if ui.narrow.get() {
        menu.present_sheet(&ui.window);
    } else {
        menu.popup();
    }
}

fn populate_tile_menu(menu: &Menu, ui: &Rc<StagingUi>, item: &AssetObject, index: u32) {
    let ui_prev = ui.clone();
    menu.add_with_icon(
        "view-reveal-symbolic",
        &gettext("Preview"),
        false,
        move || {
            present_preview(&ui_prev, index);
        },
    );
    add_select_menu_item(menu, ui, index);
    let path = PathBuf::from(item.local_path());
    let win = ui.window.clone();
    menu.add_with_icon(
        "document-open-symbolic",
        &gettext("Open in External App"),
        false,
        move || open_with_chooser(&win, &path),
    );
    let (ui_rm, id) = (ui.clone(), item.id());
    menu.add_with_icon(
        "user-trash-symbolic",
        &gettext("Remove from Upload"),
        true,
        move || remove_single(&ui_rm, &id),
    );
}

fn add_select_menu_item(menu: &Menu, ui: &Rc<StagingUi>, index: u32) {
    let selected = ui.content.grid.selection.is_selected(index);
    let label = if selected {
        gettext("Deselect")
    } else {
        gettext("Select")
    };
    let ui_sel = ui.clone();
    menu.add_with_icon("object-select-symbolic", &label, false, move || {
        if selected {
            ui_sel.content.grid.selection.unselect_item(index);
        } else {
            ui_sel.header.select_toggle.set_active(true);
            ui_sel.content.grid.selection.select_item(index, false);
        }
        sync_ui_state(&ui_sel);
    });
}
