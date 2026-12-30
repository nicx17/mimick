//! "Set Location" dialog: search a place, click the map, type coordinates, or clear location.

mod picker;

use crate::i18n::fill;
use gettextrs::gettext;
use std::rc::Rc;
use std::sync::Arc;

use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::api_client::ImmichApiClient;
use crate::library::LibraryWindowUi;
use crate::library::context_menu::show_alert_dialog;

use super::coords::GeoPoint;
use super::location_dialog_widgets::{dialog_shell, remove_location_list};
use super::place_search::PlaceSearch;
use super::styles::{MapAppearance, MapStyle};
use super::tiles::Tiles;
use picker::{Origin, Picker};

/// The assets to move and where the pin starts.
pub struct LocationTarget {
    pub ids: Vec<String>,
    /// Dialog subtitle: a filename, or "3 photos".
    pub title: String,
    pub initial: Option<GeoPoint>,
    /// When the photos were taken, earliest and latest, to suggest places from then.
    pub around: Option<(String, String)>,
}

/// Look up one asset's current position, then open the dialog for it.
pub fn set_location_for_asset(
    ui: Rc<LibraryWindowUi>,
    asset_id: String,
    filename: String,
    on_saved: Rc<dyn Fn()>,
) {
    glib::MainContext::default().spawn_local(async move {
        let details = match ui.ctx.api_client.fetch_asset_details(&asset_id).await {
            Ok(details) => details,
            Err(err) => return show_alert_dialog(&ui, &gettext("Could Not Load Info"), &err),
        };
        let initial = details
            .exif_info
            .and_then(|exif| GeoPoint::new(exif.latitude?, exif.longitude?));
        let target = LocationTarget {
            ids: vec![asset_id],
            title: filename,
            initial,
            around: None,
        };
        set_location(ui, target, on_saved);
    });
}

fn picker_tiles(style: MapStyle, appearance: MapAppearance) -> Rc<Tiles> {
    let tiles = Tiles::new();
    tiles.preset(style, appearance);
    tiles
}

pub fn set_location(ui: Rc<LibraryWindowUi>, target: LocationTarget, on_saved: Rc<dyn Fn()>) {
    let save = gtk::Button::builder()
        .label(gettext("Save"))
        .sensitive(false)
        .css_classes(["suggested-action"])
        .build();
    let tiles = picker_tiles(ui.map.tiles.style(), ui.map.tiles.appearance());
    let picker = Picker::new(save.clone(), ui.ctx.api_client.clone());
    picker.connect(
        tiles,
        super::search::searcher(&ui),
        ui.ctx.api_client.clone(),
    );
    if let Some(point) = target.initial {
        picker.set_point(point, Origin::Place);
    }
    if let Some(around) = target.around.clone() {
        let weak = Rc::downgrade(&picker);
        let pick = move |point| {
            if let Some(picker) = weak.upgrade() {
                picker.set_point(point, Origin::Place);
            }
        };
        super::nearby::offer(&ui, &picker.content, around, &target.ids, pick);
    }
    let has_initial = target.initial.is_some();
    let dialog = dialog_shell(&target.title, &picker.content, &save);
    if has_initial {
        attach_remove_row(&ui, &picker.content, &dialog, &save, &target.ids, &on_saved);
    }
    wire_save(&ui, &picker, &dialog, &save, target.ids, on_saved);
    dialog.present(Some(&ui.window));
}

fn wire_save(
    ui: &Rc<LibraryWindowUi>,
    picker: &Rc<Picker>,
    dialog: &libadwaita::Dialog,
    save: &gtk::Button,
    ids: Vec<String>,
    on_saved: Rc<dyn Fn()>,
) {
    let (ui_save, picker, dialog_ref) = (ui.clone(), picker.clone(), dialog.clone());
    save.connect_clicked(move |button| {
        if let Some(point) = picker.point.get() {
            let req = MutationRequest {
                ui: ui_save.clone(),
                ids: ids.clone(),
                dialog: dialog_ref.clone(),
                button: button.clone(),
                on_saved: on_saved.clone(),
            };
            req.send(Some(point));
        }
    });
}

fn attach_remove_row(
    ui: &Rc<LibraryWindowUi>,
    content: &gtk::Box,
    dialog: &libadwaita::Dialog,
    save: &gtk::Button,
    ids: &[String],
    on_saved: &Rc<dyn Fn()>,
) {
    let (list, row) = remove_location_list();
    content.append(&list);
    let (ui_rm, dialog_ref, save_btn, ids, on_saved) = (
        ui.clone(),
        dialog.clone(),
        save.clone(),
        ids.to_vec(),
        on_saved.clone(),
    );
    row.connect_activated(move |row| {
        row.set_sensitive(false);
        let req = MutationRequest {
            ui: ui_rm.clone(),
            ids: ids.clone(),
            dialog: dialog_ref.clone(),
            button: save_btn.clone(),
            on_saved: on_saved.clone(),
        };
        req.send(None);
    });
}

/// Standalone location picker usable outside the library window (e.g. Folder Rules in Settings),
/// independent of whether the library view is enabled.
pub fn pick_location(
    parent: &impl IsA<gtk::Widget>,
    api: Arc<ImmichApiClient>,
    config: &crate::config::ConfigData,
    subtitle: &str,
    initial: Option<GeoPoint>,
    on_picked: Rc<dyn Fn(GeoPoint, Option<String>)>,
) {
    crate::library::style::ensure_registered();
    crate::library::register_app_icons();
    let save = gtk::Button::builder()
        .label(gettext("Choose"))
        .sensitive(false)
        .css_classes(["suggested-action"])
        .build();
    let tiles = picker_tiles(
        MapStyle::from_id(&config.library_map_style),
        MapAppearance::from_id(&config.library_map_appearance),
    );
    let searcher = PlaceSearch::new(api.clone());
    let picker = Picker::new(save.clone(), api.clone());
    picker.connect(tiles, searcher, api);
    if let Some(point) = initial {
        picker.set_point(point, Origin::Place);
    }
    let dialog = dialog_shell(subtitle, &picker.content, &save);
    let dialog_ref = dialog.clone();
    save.connect_clicked(move |_| {
        if let Some(point) = picker.point.get() {
            let label = picker.place_label.borrow().clone();
            dialog_ref.close();
            on_picked(point, label);
        }
    });
    dialog.present(Some(parent));
}

struct MutationRequest {
    ui: Rc<LibraryWindowUi>,
    ids: Vec<String>,
    dialog: libadwaita::Dialog,
    button: gtk::Button,
    on_saved: Rc<dyn Fn()>,
}

impl MutationRequest {
    fn send(self, point: Option<GeoPoint>) {
        self.button.set_sensitive(false);
        glib::MainContext::default().spawn_local(async move {
            let api = &self.ui.ctx.api_client;
            let result = match point {
                Some(pt) => api.set_assets_location(&self.ids, pt.lat, pt.lon).await,
                None => api.clear_assets_location(&self.ids).await,
            };
            match result {
                Ok(()) => {
                    self.dialog.close();
                    self.ui.map.populated.set(false);
                    (self.on_saved)();
                }
                Err(err) => {
                    self.button.set_sensitive(true);
                    show_alert_dialog(
                        &self.ui,
                        &gettext("Could Not Set Location"),
                        &fill(
                            gettext("Immich rejected the update: {err}"),
                            &[("err", &err.to_string())],
                        ),
                    );
                }
            }
        });
    }
}
