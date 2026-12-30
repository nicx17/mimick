//! Search, map, satellite toggle, and coordinate entry kept in step around one chosen point.

use gettextrs::gettext;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gtk::prelude::*;
use libadwaita::prelude::*;
use shumate::prelude::*;

use crate::api_client::ImmichApiClient;

use super::super::camera;
use super::super::coords::GeoPoint;
use super::super::location_dialog_widgets::{
    coords_list, coords_row, picker_map, place_row, results_list,
};
use super::super::place_search::{
    self, Found, FoundPlace, MIN_QUERY_CHARS, PlaceSearch, SEARCH_DELAY_MS, SearchFooter,
};
use super::super::styles::MapStyle;
use super::super::tiles::Tiles;

const PLACE_WEB_ZOOM: f64 = 13.0;
const CLICK_SLOP_PX: f64 = 6.0;
/// Wait for typing in the coordinates to pause before naming the place.
const GEOCODE_DELAY: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Origin {
    Map,
    Entry,
    Place,
}

pub(super) struct Picker {
    pub content: gtk::Box,
    search: gtk::SearchEntry,
    results: gtk::ListBox,
    results_scroller: gtk::ScrolledWindow,
    footer: SearchFooter,
    places: RefCell<Vec<FoundPlace>>,
    search_generation: Cell<u32>,
    map: shumate::SimpleMap,
    satellite_toggle: gtk::ToggleButton,
    layer: shumate::MarkerLayer,
    pin: RefCell<Option<shumate::Marker>>,
    coords: libadwaita::EntryRow,
    locate: gtk::Button,
    paste: gtk::Button,
    place: libadwaita::ActionRow,
    pub place_label: RefCell<Option<String>>,
    geocode: RefCell<Option<glib::SourceId>>,
    geocode_generation: Cell<u32>,
    api: Arc<ImmichApiClient>,
    save: gtk::Button,
    pub point: Cell<Option<GeoPoint>>,
    syncing_entry: Cell<bool>,
}

impl Picker {
    pub(super) fn new(save: gtk::Button, api: Arc<ImmichApiClient>) -> Rc<Self> {
        let search = gtk::SearchEntry::builder()
            .placeholder_text(gettext("Search places"))
            .search_delay(SEARCH_DELAY_MS)
            .build();
        let (results, results_scroller) = results_list();
        let footer = place_search::search_footer();
        footer.root.set_visible(false);
        let map_widgets = picker_map();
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
        content.append(&map_widgets.overlay);
        content.append(&coords_list(&coords, &place));
        Rc::new(Self {
            content,
            search,
            results,
            results_scroller,
            footer,
            places: RefCell::default(),
            search_generation: Cell::new(0),
            map: map_widgets.map,
            satellite_toggle: map_widgets.satellite_toggle,
            layer: map_widgets.layer,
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

    pub(super) fn connect(
        self: &Rc<Self>,
        tiles: Rc<Tiles>,
        searcher: Rc<PlaceSearch>,
        api: Arc<ImmichApiClient>,
    ) {
        tiles.attach_with_api(api.clone(), &self.map);
        camera::hold_in_world(&self.map);
        self.connect_satellite_toggle(tiles, api);
        self.connect_map_clicks();
        self.connect_coords();
        self.connect_search(searcher);
    }

    fn connect_satellite_toggle(&self, tiles: Rc<Tiles>, api: Arc<ImmichApiClient>) {
        let base_style = match tiles.style() {
            MapStyle::Satellite | MapStyle::Hybrid => MapStyle::Liberty,
            other => other,
        };
        let is_sat = matches!(tiles.style(), MapStyle::Satellite | MapStyle::Hybrid);
        self.satellite_toggle.set_active(is_sat);
        let map = self.map.clone();
        self.satellite_toggle.connect_toggled(move |toggle| {
            let next = if toggle.is_active() {
                MapStyle::Hybrid
            } else {
                base_style
            };
            tiles.preset(next, tiles.appearance());
            tiles.attach_with_api(api.clone(), &map);
        });
    }

    pub(super) fn set_point(self: &Rc<Self>, point: GeoPoint, origin: Origin) {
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
        let place_zoom = camera::source_zoom(&self.map, PLACE_WEB_ZOOM);
        if let (Some(map), Some(viewport)) = (self.map.map(), self.map.viewport()) {
            if origin == Origin::Place || viewport.zoom_level() < place_zoom {
                viewport.set_zoom_level(place_zoom);
            }
            map.center_on(point.lat, point.lon);
        }
    }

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
                let marker = super::super::minimap::pin(point);
                self.layer.add_marker(&marker);
                *pin = Some(marker);
            }
        }
    }

    fn connect_map_clicks(self: &Rc<Self>) {
        let click = gtk::GestureClick::new();
        let pressed_at = Rc::new(Cell::new((0.0_f64, 0.0_f64)));
        let pressed_start = pressed_at.clone();
        click.connect_pressed(move |_, _, x, y| {
            pressed_start.set((x, y));
        });
        let weak = Rc::downgrade(self);
        click.connect_released(move |_, presses, x, y| {
            let (sx, sy) = pressed_at.get();
            if presses == 1
                && (x - sx).hypot(y - sy) < CLICK_SLOP_PX
                && let Some(picker) = weak.upgrade()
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
            let result = super::super::locate::current_position(&window).await;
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
        let (weak, searcher_change) = (Rc::downgrade(self), searcher.clone());
        self.search.connect_search_changed(move |entry| {
            if let Some(picker) = weak.upgrade() {
                picker.search_places(&searcher_change, entry.text().trim(), MIN_QUERY_CHARS);
            }
        });
        let (weak, searcher_enter) = (Rc::downgrade(self), searcher);
        self.search.connect_activate(move |entry| {
            if let Some(picker) = weak.upgrade() {
                picker.submit_search(&searcher_enter, entry.text().trim());
            }
        });
        self.search.connect_stop_search(|entry| entry.set_text(""));
        let weak = Rc::downgrade(self);
        self.results.connect_row_activated(move |_, row| {
            if let Some(picker) = weak.upgrade() {
                picker.choose_place(row.index());
            }
        });
    }

    fn submit_search(self: &Rc<Self>, searcher: &Rc<PlaceSearch>, query: &str) {
        if self.results_scroller.is_visible() && !self.places.borrow().is_empty() {
            self.choose_place(0);
        } else {
            self.search_places(searcher, query, 1);
        }
    }

    fn search_places(self: &Rc<Self>, searcher: &Rc<PlaceSearch>, query: &str, min_chars: usize) {
        let generation = self.search_generation.get().wrapping_add(1);
        self.search_generation.set(generation);
        if query.chars().count() < min_chars {
            self.show_places(None);
            return;
        }
        let bias = place_search::bias_of(&self.map);
        if let Some(found) = searcher.cached(query, bias) {
            self.show_places(Some(found));
            return;
        }
        self.footer.searching();
        self.footer.root.set_visible(true);
        let weak = Rc::downgrade(self);
        searcher.search(query.to_string(), bias, move |found| {
            if let Some(picker) = weak.upgrade()
                && picker.search_generation.get() == generation
            {
                picker.show_places(Some(found));
            }
        });
    }

    fn show_places(&self, found: Option<Found>) {
        self.results.remove_all();
        let Some(found) = found else {
            self.results_scroller.set_visible(false);
            self.footer.root.set_visible(false);
            self.places.replace(Vec::new());
            return;
        };
        for place in &found.places {
            self.results.append(&place_search::place_row(place));
        }
        if found.places.is_empty() {
            self.results.append(&place_search::no_places_row());
        }
        self.footer.answered(found.source);
        self.results_scroller.set_visible(true);
        self.footer.root.set_visible(true);
        self.places.replace(found.places);
    }

    fn choose_place(self: &Rc<Self>, index: i32) {
        let place = usize::try_from(index)
            .ok()
            .and_then(|i| self.places.borrow().get(i).cloned());
        if let Some(place) = place {
            self.show_places(None);
            self.set_point(place.point, Origin::Map);
            place_search::fly_to(&self.map, &place);
        }
    }
}
