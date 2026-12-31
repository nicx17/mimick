//! Selection-bar actions beyond the basics: Favorite, Edit Description, and Immich's refresh
//! jobs. They act on the selected photos this user owns; Immich refuses anyone else's.

use crate::i18n::{fill, plural_n};
use gettextrs::{gettext, ngettext};
use std::rc::Rc;

use glib::clone;
use gtk::prelude::*;

use super::LibraryWindowUi;
use super::actions::{is_mine, owned_selection_ids, selected_items};
use super::asset_jobs;
use super::asset_object::AssetObject;
use super::context_menu::show_error_toast;
use super::dialogs::{TextPrompt, prompt_text};
use super::favorites;

pub(super) fn connect(ui: &Rc<LibraryWindowUi>) {
    connect_favorite(ui);
    connect_metadata_buttons(ui);
    connect_utility_buttons(ui);
    for (job, button) in &ui.bulk.jobs {
        let job = *job;
        button.connect_clicked(clone!(
            #[weak]
            ui,
            move |_| {
                if let Some(ids) = owned_ids_or_explain(&ui) {
                    asset_jobs::run_bulk(&ui, job, ids);
                }
            }
        ));
    }
}

fn connect_metadata_buttons(ui: &Rc<LibraryWindowUi>) {
    ui.bulk.description.connect_clicked(clone!(
        #[weak]
        ui,
        move |_| edit_description(&ui)
    ));
    ui.bulk.tags.connect_clicked(clone!(
        #[weak]
        ui,
        move |_| {
            if let Some(ids) = owned_ids_or_explain(&ui) {
                super::bulk_tags::present(&ui, ids);
            }
        }
    ));
    ui.bulk.rating.connect_clicked(clone!(
        #[weak]
        ui,
        move |_| {
            if let Some(ids) = owned_ids_or_explain(&ui) {
                super::bulk_rating::present(&ui, ids);
            }
        }
    ));
}

fn connect_utility_buttons(ui: &Rc<LibraryWindowUi>) {
    ui.bulk.link_live.connect_clicked(clone!(
        #[weak]
        ui,
        move |_| link_selected_live_pair(&ui)
    ));
    ui.bulk.export.connect_clicked(clone!(
        #[weak]
        ui,
        move |_| export_selected_images(&ui)
    ));
    ui.bulk.geotag_track.connect_clicked(clone!(
        #[weak]
        ui,
        move |_| geotag_selected_from_track(&ui)
    ));
}

/// The selected photos' server ids, or `None` after a toast when none of them are yours.
fn owned_ids_or_explain(ui: &Rc<LibraryWindowUi>) -> Option<Vec<String>> {
    let ids = owned_selection_ids(ui);
    if ids.is_empty() {
        ui.toasts.add_toast(libadwaita::Toast::new(&gettext(
            "Only the owner can change these photos",
        )));
        return None;
    }
    Some(ids)
}

/// Whether every selected photo you own is already a favorite, so the button unfavorites.
fn all_favorite(ui: &Rc<LibraryWindowUi>) -> bool {
    let owned: Vec<_> = selected_items(ui)
        .into_iter()
        .filter(|item| is_mine(ui, item))
        .collect();
    !owned.is_empty() && owned.iter().all(AssetObject::is_favorite)
}

fn connect_favorite(ui: &Rc<LibraryWindowUi>) {
    ui.grid.selection.connect_selection_changed(clone!(
        #[weak]
        ui,
        move |_, _, _| sync_favorite(&ui)
    ));
    ui.bulk.favorite.connect_clicked(clone!(
        #[weak]
        ui,
        move |_| toggle_favorite(&ui)
    ));
}

/// A filled heart when the selection is all favorites already, an outline otherwise.
fn sync_favorite(ui: &Rc<LibraryWindowUi>) {
    let (icon, tooltip) = if all_favorite(ui) {
        (
            "mimick-heart-filled-symbolic",
            gettext("Unfavorite selected"),
        )
    } else {
        (
            "mimick-heart-outline-symbolic",
            gettext("Favorite selected"),
        )
    };
    ui.bulk.favorite.set_icon_name(icon);
    ui.bulk.favorite.set_tooltip_text(Some(&tooltip));
}

fn toggle_favorite(ui: &Rc<LibraryWindowUi>) {
    let Some(ids) = owned_ids_or_explain(ui) else {
        return;
    };
    let favorite = !all_favorite(ui);
    let ui = ui.clone();
    glib::MainContext::default().spawn_local(async move {
        if let Err(err) = ui.ctx.api_client.set_assets_favorite(&ids, favorite).await {
            show_error_toast(&ui, &gettext("Couldn't update favorites"), &err);
            return;
        }
        for id in &ids {
            favorites::apply_saved_favorite(&ui, id, favorite);
            if !favorite {
                favorites::drop_from_favorites_view(&ui, id);
            }
        }
        sync_favorite(&ui);
        let message = if favorite {
            ngettext(
                "Added {n} photo to favorites",
                "Added {n} photos to favorites",
                plural_n(ids.len()),
            )
        } else {
            ngettext(
                "Removed {n} photo from favorites",
                "Removed {n} photos from favorites",
                plural_n(ids.len()),
            )
        };
        let message = fill(message, &[("n", &ids.len().to_string())]);
        ui.toasts.add_toast(libadwaita::Toast::new(&message));
    });
}

fn edit_description(ui: &Rc<LibraryWindowUi>) {
    let Some(ids) = owned_ids_or_explain(ui) else {
        return;
    };
    let heading = fill(
        ngettext(
            "Describe {n} Photo",
            "Describe {n} Photos",
            plural_n(ids.len()),
        ),
        &[("n", &ids.len().to_string())],
    );
    let ui_save = ui.clone();
    prompt_text(
        ui,
        TextPrompt {
            heading: &heading,
            body: &gettext("Each photo gets this description in place of its own."),
            initial: "",
            placeholder: &gettext("Description"),
            accept: &gettext("Save"),
        },
        move |text| save_description(&ui_save, ids.clone(), text),
    );
}

fn link_selected_live_pair(ui: &Rc<LibraryWindowUi>) {
    let owned: Vec<AssetObject> = selected_items(ui)
        .into_iter()
        .filter(|item| is_mine(ui, item))
        .collect();
    if let Some((img_id, vid_id)) = find_live_pair(&owned) {
        super::lightbox::link_live_photo(ui, img_id, vid_id);
        return;
    }
    ui.toasts.add_toast(libadwaita::Toast::new(&gettext(
        "Select one photo and one video to link",
    )));
}

fn export_selected_images(ui: &Rc<LibraryWindowUi>) {
    let images: Vec<_> = selected_items(ui)
        .into_iter()
        .filter(|item| {
            item.property::<String>("asset-type")
                .eq_ignore_ascii_case("IMAGE")
        })
        .map(|item| super::context_menu::MenuAsset::from_item(&item))
        .collect();
    if images.is_empty() {
        ui.toasts.add_toast(libadwaita::Toast::new(&gettext(
            "Select at least one photo to export",
        )));
        return;
    }
    super::export_dialog::present(ui.clone(), images);
}

fn find_live_pair(items: &[AssetObject]) -> Option<(String, String)> {
    if items.len() != 2 {
        return None;
    }
    let is_img = |a: &AssetObject| {
        a.property::<String>("asset-type")
            .eq_ignore_ascii_case("IMAGE")
    };
    let is_vid = |a: &AssetObject| {
        a.property::<String>("asset-type")
            .eq_ignore_ascii_case("VIDEO")
    };
    if is_img(&items[0]) && is_vid(&items[1]) {
        Some((items[0].id(), items[1].id()))
    } else if is_img(&items[1]) && is_vid(&items[0]) {
        Some((items[1].id(), items[0].id()))
    } else {
        None
    }
}

fn save_description(ui: &Rc<LibraryWindowUi>, ids: Vec<String>, text: String) {
    let ui = ui.clone();
    glib::MainContext::default().spawn_local(async move {
        match ui.ctx.api_client.set_assets_description(&ids, &text).await {
            Ok(()) => ui
                .toasts
                .add_toast(libadwaita::Toast::new(&gettext("Description saved"))),
            Err(err) => show_error_toast(&ui, &gettext("Couldn't save the description"), &err),
        }
    });
}

pub(super) fn geotag_selected_from_track(ui: &Rc<LibraryWindowUi>) {
    let owned: Vec<AssetObject> = selected_items(ui)
        .into_iter()
        .filter(|item| is_mine(ui, item) && !item.remote_id().is_empty())
        .collect();
    if owned.is_empty() {
        ui.toasts.add_toast(libadwaita::Toast::new(&gettext(
            "Only the owner can change these photos",
        )));
        return;
    }
    open_track_geotagger(ui, owned, true);
}

pub(super) fn open_track_geotagger(
    ui: &Rc<LibraryWindowUi>,
    owned: Vec<AssetObject>,
    clear_selection: bool,
) {
    let subtitle = fill(
        ngettext("{n} photo", "{n} photos", plural_n(owned.len())),
        &[("n", &owned.len().to_string())],
    );
    let ui_done = ui.clone();
    super::map::geotag_from_track(
        ui.clone(),
        owned,
        subtitle,
        Rc::new(move |applied_ids| {
            if clear_selection {
                ui_done.grid.selection.unselect_all();
                ui_done.select_toggle.set_active(false);
            }
            super::utilities::remove_fixed_if_utility(&ui_done, &applied_ids);
        }),
    );
}
