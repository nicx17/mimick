//! "Set Location" dialog: search a place, click the map, or type or paste coordinates.

use crate::i18n::fill;
use gettextrs::gettext;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gtk::prelude::*;
use libadwaita::prelude::*;
use shumate::prelude::*;

use crate::api_client::ImmichApiClient;
use crate::library::LibraryWindowUi;
use crate::library::context_menu::show_alert_dialog;

use super::coords::GeoPoint;
use super::location_dialog_widgets::{
    coords_list, coords_row, dialog_shell, picker_map, place_row, results_list,
};
use super::place_search::{
    self, Found, FoundPlace, MIN_QUERY_CHARS, PlaceSearch, SEARCH_DELAY_MS, SearchFooter,
};
use super::styles::{MapAppearance, MapStyle};
use super::tiles::Tiles;

const PLACE_ZOOM: f64 = 12.0;
/// Wait for typing in the coordinates to pause before naming the place.
const GEOCODE_DELAY: Duration = Duration::from_millis(400);

/// The assets to move and where the pin starts.
pub struct LocationTarget {
    pub ids: Vec<String>,
    /// Dialog subtitle: a filename, or "3 photos".
    pub title: String,
    pub initial: Option<GeoPoint>,
    /// When the photos were taken, earliest and latest, to suggest places from then.
    pub around: Option<(String, String)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Map,
    Entry,
    Place,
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

pub fn set_location(ui: Rc<LibraryWindowUi>, target: LocationTarget, on_saved: Rc<dyn Fn()>) {
    let save = gtk::Button::builder()
        .label(gettext("Save"))
        .sensitive(false)
        .css_classes(["suggested-action"])
        .build();
    let picker = Picker::new(save.clone(), ui.ctx.api_client.clone());
    picker.connect(
        ui.map.tiles.clone(),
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
    let dialog = dialog_shell(&target.title, &picker.content, &save);
    let dialog_ref = dialog.clone();
    let ui_save = ui.clone();
    save.connect_clicked(move |button| {
        if let Some(point) = picker.point.get() {
            let save = SaveRequest {
                ui: ui_save.clone(),
                ids: target.ids.clone(),
                dialog: dialog_ref.clone(),
                button: button.clone(),
                on_saved: on_saved.clone(),
            };
            save.send(point);
        }
    });
    dialog.present(Some(&ui.window));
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
    // Settings can open this dialog when Library View is disabled and has never been built.
    crate::library::style::ensure_registered();
    crate::library::register_app_icons();
    let save = gtk::Button::builder()
        .label(gettext("Choose"))
        .sensitive(false)
        .css_classes(["suggested-action"])
        .build();
    let tiles = Tiles::new();
    tiles.preset(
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

struct SaveRequest {
    ui: Rc<LibraryWindowUi>,
    ids: Vec<String>,
    dialog: libadwaita::Dialog,
    button: gtk::Button,
    on_saved: Rc<dyn Fn()>,
}

impl SaveRequest {
    fn send(self, point: GeoPoint) {
        self.button.set_sensitive(false);
        glib::MainContext::default().spawn_local(async move {
            let api = &self.ui.ctx.api_client;
            match api
                .set_assets_location(&self.ids, point.lat, point.lon)
                .await
            {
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

/// Search, map, and coordinate entry, kept in step around one chosen point.
struct Picker {
    content: gtk::Box,
    search: gtk::SearchEntry,
    results: gtk::ListBox,
    results_scroller: gtk::ScrolledWindow,
    footer: SearchFooter,
    places: RefCell<Vec<FoundPlace>>,
    search_generation: Cell<u32>,
    map: shumate::SimpleMap,
    layer: shumate::MarkerLayer,
    pin: RefCell<Option<shumate::Marker>>,
    coords: libadwaita::EntryRow,
    locate: gtk::Button,
    paste: gtk::Button,
    /// Immich's name for the place under the pin.
    place: libadwaita::ActionRow,
    place_label: RefCell<Option<String>>,
    geocode: RefCell<Option<glib::SourceId>>,
    geocode_generation: Cell<u32>,
    api: Arc<ImmichApiClient>,
    save: gtk::Button,
    point: Cell<Option<GeoPoint>>,
    syncing_entry: Cell<bool>,
}

impl Picker {
    fn new(save: gtk::Button, api: Arc<ImmichApiClient>) -> Rc<Self> {
        let search = gtk::SearchEntry::builder()
            .placeholder_text(gettext("Search places"))
            .search_delay(SEARCH_DELAY_MS)
            .build();
        let (results, results_scroller) = results_list();
        let footer = place_search::search_footer();
        footer.root.set_visible(false);
        let (map, layer) = picker_map();
        let (coords, locate, paste) = coords_row();
        let place = place_row();
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        content.append(&search);
        content.append(&results_scroller);
        content.append(&footer.root);
        content.append(&map);
        content.append(&coords_list(&coords, &place));
        Rc::new(Self {
            content,
            search,
            results,
            results_scroller,
            footer,
            places: RefCell::default(),
            search_generation: Cell::new(0),
            map,
            layer,
            pin: RefCell::default(),
            coords,
            locate,
            paste,
            place,
            place_label: RefCell::new(None),
            geocode: RefCell::default(),
            geocode_generation: Cell::new(0),
            api,
            save,
            point: Cell::new(None),
            syncing_entry: Cell::new(false),
        })
    }

    fn connect(
        self: &Rc<Self>,
        tiles: Rc<Tiles>,
        searcher: Rc<PlaceSearch>,
        api: Arc<ImmichApiClient>,
    ) {
        tiles.attach_with_api(api, &self.map);
        super::camera::hold_in_world(&self.map);
        self.connect_map_clicks();
        self.connect_coords();
        self.connect_search(searcher);
    }

    fn set_point(self: &Rc<Self>, point: GeoPoint, origin: Origin) {
        self.point.set(Some(point));
        self.move_pin(point);
        self.name_place(point);
        if origin != Origin::Entry {
            self.syncing_entry.set(true);
            self.coords.set_text(&point.display());
            self.syncing_entry.set(false);
        }
        self.coords.remove_css_class("error");
        self.save.set_sensitive(true);
        if origin == Origin::Map {
            return;
        }
        if let (Some(map), Some(viewport)) = (self.map.map(), self.map.viewport()) {
            if origin == Origin::Place || viewport.zoom_level() < PLACE_ZOOM {
                viewport.set_zoom_level(PLACE_ZOOM);
            }
            map.center_on(point.lat, point.lon);
        }
    }

    /// Name the place under the pin once the point stops changing; older answers are dropped.
    fn name_place(self: &Rc<Self>, point: GeoPoint) {
        let generation = self.geocode_generation.get().wrapping_add(1);
        self.geocode_generation.set(generation);
        *self.place_label.borrow_mut() = None;
        if let Some(pending) = self.geocode.take() {
            pending.remove();
        }
        self.place.set_visible(true);
        self.place.set_subtitle(&gettext("Looking up…"));
        let weak = Rc::downgrade(self);
        let id = glib::timeout_add_local_once(GEOCODE_DELAY, move || {
            let Some(picker) = weak.upgrade() else {
                return;
            };
            picker.geocode.take();
            let api = picker.api.clone();
            glib::MainContext::default().spawn_local(async move {
                let found = api.reverse_geocode(point.lat, point.lon).await;
                if picker.geocode_generation.get() == generation {
                    picker.show_place(found);
                }
            });
        });
        self.geocode.replace(Some(id));
    }

    fn show_place(&self, found: Result<Option<crate::api_client::PlaceName>, String>) {
        let (label, subtitle) = match found {
            Ok(place) => match place.and_then(|place| place.display()) {
                Some(name) => (Some(name.clone()), name),
                None => (None, gettext("No place name here")),
            },
            Err(err) => {
                log::debug!("Reverse geocoding failed: {err}");
                (None, gettext("Place name unavailable"))
            }
        };
        *self.place_label.borrow_mut() = label;
        self.place.set_subtitle(&subtitle);
    }

    fn move_pin(&self, point: GeoPoint) {
        let mut pin = self.pin.borrow_mut();
        match pin.as_ref() {
            Some(marker) => marker.set_location(point.lat, point.lon),
            None => {
                let marker = super::minimap::pin(point);
                self.layer.add_marker(&marker);
                *pin = Some(marker);
            }
        }
    }

    fn connect_map_clicks(self: &Rc<Self>) {
        let click = gtk::GestureClick::new();
        let weak = Rc::downgrade(self);
        click.connect_released(move |_, presses, x, y| {
            if let Some(picker) = weak.upgrade()
                && presses == 1
            {
                picker.place_at(x, y);
            }
        });
        self.map.add_controller(click);
    }

    fn place_at(self: &Rc<Self>, x: f64, y: f64) {
        let Some(viewport) = self.map.viewport() else {
            return;
        };
        let (lat, lon) = viewport.widget_coords_to_location(&self.map, x, y);
        if let Some(point) = GeoPoint::new(lat, lon) {
            self.set_point(point, Origin::Map);
        }
    }

    fn connect_coords(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.coords.connect_changed(move |_| {
            if let Some(picker) = weak.upgrade()
                && !picker.syncing_entry.get()
            {
                picker.read_entry();
            }
        });
        let weak = Rc::downgrade(self);
        self.locate.connect_clicked(move |_| {
            if let Some(picker) = weak.upgrade() {
                picker.use_current_location();
            }
        });
        let weak = Rc::downgrade(self);
        self.paste.connect_clicked(move |_| {
            if let Some(picker) = weak.upgrade() {
                picker.paste_clipboard();
            }
        });
    }

    fn use_current_location(self: &Rc<Self>) {
        let Some(window) = self
            .content
            .root()
            .and_then(|root| root.downcast::<gtk::Window>().ok())
        else {
            return;
        };
        self.locate.set_sensitive(false);
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let result = super::locate::current_position(&window).await;
            let Some(picker) = weak.upgrade() else {
                return;
            };
            picker.locate.set_sensitive(true);
            match result {
                Ok(point) => picker.set_point(point, Origin::Place),
                Err(err) => {
                    picker.place.set_visible(true);
                    picker.place.set_subtitle(&err);
                }
            }
        });
    }

    fn read_entry(self: &Rc<Self>) {
        let text = self.coords.text();
        match GeoPoint::parse(&text) {
            Some(point) => self.set_point(point, Origin::Entry),
            None => {
                self.save.set_sensitive(false);
                if text.trim().is_empty() {
                    self.coords.remove_css_class("error");
                } else {
                    self.coords.add_css_class("error");
                }
            }
        }
    }

    fn paste_clipboard(&self) {
        let coords = self.coords.clone();
        glib::MainContext::default().spawn_local(async move {
            if let Ok(Some(text)) = coords.clipboard().read_text_future().await {
                coords.set_text(text.trim());
            }
        });
    }

    fn connect_search(self: &Rc<Self>, searcher: Rc<PlaceSearch>) {
        let weak = Rc::downgrade(self);
        self.search.connect_search_changed(move |entry| {
            if let Some(picker) = weak.upgrade() {
                picker.search_places(&searcher, entry.text().trim().to_string());
            }
        });
        let weak = Rc::downgrade(self);
        self.results.connect_row_activated(move |_, row| {
            if let Some(picker) = weak.upgrade() {
                picker.choose_place(row.index());
            }
        });
    }

    fn search_places(self: &Rc<Self>, searcher: &Rc<PlaceSearch>, query: String) {
        let generation = self.search_generation.get().wrapping_add(1);
        self.search_generation.set(generation);
        if query.chars().count() < MIN_QUERY_CHARS {
            self.show_places(None);
            return;
        }
        let bias = place_search::bias_of(&self.map);
        if let Some(found) = searcher.cached(&query, bias) {
            self.show_places(Some(found));
            return;
        }
        self.footer.searching();
        self.footer.root.set_visible(true);
        let weak = Rc::downgrade(self);
        searcher.search(query, bias, move |found| {
            if let Some(picker) = weak.upgrade()
                && picker.search_generation.get() == generation
            {
                picker.show_places(Some(found));
            }
        });
    }

    fn show_places(&self, found: Option<Found>) {
        self.results.remove_all();
        let places = found.map_or_else(Vec::new, |found| {
            self.footer.answered(found.source);
            found.places
        });
        for place in &places {
            self.results.append(&place_search::place_row(place));
        }
        self.results_scroller.set_visible(!places.is_empty());
        self.footer.root.set_visible(!places.is_empty());
        self.places.replace(places);
    }

    fn choose_place(self: &Rc<Self>, index: i32) {
        let point = usize::try_from(index)
            .ok()
            .and_then(|i| self.places.borrow().get(i).map(|place| place.point));
        if let Some(point) = point {
            self.show_places(None);
            self.set_point(point, Origin::Place);
        }
    }
}
