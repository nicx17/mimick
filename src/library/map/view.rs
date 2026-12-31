//! Map page: every geotagged asset, clustered by screen distance; a click lists the photos.

mod render;

use gettextrs::gettext;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gtk::prelude::*;

use crate::api_client::MapMarker;
use crate::library::LibraryWindowUi;

use super::album::AlbumScope;
use super::camera;
use super::cluster::{self, Cluster, ProjectedMarkers};
use super::controls::{self, MapControls};
use super::coords::GeoPoint;
use super::layout::Mode;
use super::markers::{self, Members};
use super::minimap::Minimap;
use super::search::{self, MapSearch};
use super::status::{Status, show_status, status_page};
use super::styles::{MapAppearance, MapStyle};
use super::tiles::Tiles;

const REFRESH_DELAY: Duration = Duration::from_millis(120);
const FOCUS_WEB_ZOOM: f64 = 15.0;
const FALLBACK_SIZE: (f64, f64) = (800.0, 600.0);

/// Photos keep their marker across zoom levels; groups are rebuilt for each level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum MarkerKey {
    Photo(usize),
    Group(u32, (i64, i64)),
}

pub(super) fn marker_key(level: u32, cluster: &Cluster) -> MarkerKey {
    match cluster.members.as_slice() {
        [single] => MarkerKey::Photo(*single),
        _ => MarkerKey::Group(level, cluster.key),
    }
}

pub(super) struct ShownMarker {
    pub marker: shumate::Marker,
    pub button: gtk::Button,
    pub members: Members,
}

pub struct MapView {
    /// The map beside or above the content stack; the map half hides outside map views.
    pub split: gtk::Paned,
    pub root: libadwaita::ToastOverlay,
    pub(super) map: shumate::SimpleMap,
    pub(super) layer: shumate::MarkerLayer,
    here_layer: shumate::MarkerLayer,
    pub(super) status: libadwaita::StatusPage,
    resize_watch: gtk::DrawingArea,
    pub(super) controls: MapControls,
    pub(super) album: AlbumScope,
    pub(super) search: MapSearch,
    pub tiles: Rc<Tiles>,
    /// Markers are loaded; cleared after location edits so the next visit reloads.
    pub populated: Cell<bool>,
    pub(super) mode: Cell<Mode>,
    /// The sidebar was hidden to make room for the photos and comes back with the map alone.
    pub(super) sidebar_restore: Cell<bool>,
    /// A place's photos fill the window, with the map hidden.
    pub(super) photos_full: Cell<bool>,
    pub(super) minimap: RefCell<Option<Minimap>>,
    loading: Cell<bool>,
    pub(super) state: RefCell<ViewState>,
    refresh_pending: RefCell<Option<glib::SourceId>>,
}

#[derive(Default)]
pub(super) struct ViewState {
    pub projected: ProjectedMarkers,
    /// Bumped whenever the markers reload, so clusters computed for older ones are dropped.
    pub generation: u64,
    pub clusters: HashMap<u32, Arc<Vec<Cluster>>>,
    pub computing: HashSet<(u64, u32)>,
    pub shown: HashMap<MarkerKey, ShownMarker>,
    pub camera_placed: bool,
    pub focus: Option<GeoPoint>,
    /// Member indices of the open MapArea so every sub-cluster stays highlighted across zooms.
    pub selected: HashSet<usize>,
}

pub fn build_map_view() -> MapView {
    let map = shumate::SimpleMap::builder()
        .show_zoom_buttons(false)
        .vexpand(true)
        .hexpand(true)
        .build();
    if let Some(compass) = map.compass() {
        compass.set_visible(false);
    }
    let viewport = map.viewport().expect("SimpleMap creates its viewport");
    let here_layer = shumate::MarkerLayer::new(&viewport);
    let layer = shumate::MarkerLayer::new(&viewport);
    let search = search::build(&viewport);
    map.add_overlay_layer(&here_layer);
    map.add_overlay_layer(&search.pin_layer);
    map.add_overlay_layer(&layer);
    let (status, resize_watch) = (status_page(), resize_watch());
    let controls = controls::build(&viewport);
    let album = AlbumScope::new();
    let overlay = build_overlay(&map, &album, &resize_watch, &status, &controls, &search);
    let root = libadwaita::ToastOverlay::new();
    root.set_child(Some(&overlay));
    root.set_visible(false);
    MapView {
        split: split_with(&root),
        root,
        map,
        layer,
        here_layer,
        status,
        resize_watch,
        controls,
        album,
        search,
        tiles: Tiles::new(),
        populated: Cell::new(false),
        mode: Cell::default(),
        sidebar_restore: Cell::new(false),
        photos_full: Cell::new(false),
        minimap: RefCell::default(),
        loading: Cell::new(false),
        state: RefCell::default(),
        refresh_pending: RefCell::default(),
    }
}

fn build_overlay(
    map: &shumate::SimpleMap,
    album: &AlbumScope,
    resize_watch: &gtk::DrawingArea,
    status: &libadwaita::StatusPage,
    controls: &MapControls,
    search: &MapSearch,
) -> gtk::Overlay {
    let overlay = gtk::Overlay::builder().child(map).build();
    overlay.add_overlay(&album.chip);
    overlay.add_overlay(resize_watch);
    overlay.add_overlay(status);
    overlay.add_overlay(&controls.root);
    overlay.add_overlay(&search.root);
    overlay
}

fn split_with(map: &libadwaita::ToastOverlay) -> gtk::Paned {
    gtk::Paned::builder()
        .orientation(gtk::Orientation::Horizontal)
        .start_child(map)
        .resize_start_child(true)
        .resize_end_child(false)
        .shrink_start_child(false)
        .shrink_end_child(false)
        .wide_handle(true)
        .vexpand(true)
        .build()
}

fn resize_watch() -> gtk::DrawingArea {
    gtk::DrawingArea::builder().can_target(false).build()
}

/// Recluster as the map moves or resizes, and follow the theme and the saved style.
pub fn connect_map_view(ui: &Rc<LibraryWindowUi>) {
    let config = ui.ctx.config.read();
    let style = MapStyle::from_id(&config.data.library_map_style);
    let appearance = MapAppearance::from_id(&config.data.library_map_appearance);
    drop(config);
    ui.map.tiles.preset(style, appearance);
    camera::hold_in_world(&ui.map.map);
    if let Some(viewport) = ui.map.map.viewport() {
        let weak = Rc::downgrade(ui);
        viewport.connect_changed(move |_| {
            if let Some(ui) = weak.upgrade() {
                controls::sync_north(&ui);
                schedule_refresh(&ui);
            }
        });
    }
    let weak = Rc::downgrade(ui);
    ui.map.resize_watch.connect_resize(move |_, width, height| {
        if let Some(ui) = weak.upgrade() {
            controls::fit_height(&ui, height);
            search::fit_width(&ui, width);
            camera::keep_in_world(&ui.map.map);
            schedule_refresh(&ui);
        }
    });
    let weak = Rc::downgrade(ui);
    libadwaita::StyleManager::default().connect_dark_notify(move |_| {
        if let Some(ui) = weak.upgrade() {
            ui.map.tiles.apply();
        }
    });
    controls::connect(ui);
    super::album::connect(ui);
    search::connect(ui);
    super::layout::connect(ui);
}

pub(super) fn show(ui: &Rc<LibraryWindowUi>) {
    ui.map.tiles.attach(ui, &ui.map.map);
    if super::album::follow(ui) {
        ui.map.populated.set(false);
        ui.map.state.borrow_mut().camera_placed = false;
        controls::sync_settings_button(ui);
    }
    if !ui.map.populated.get() {
        load(ui.clone());
    }
}

/// Centre the map on `point`, now or once the markers have loaded.
pub(super) fn focus(ui: &Rc<LibraryWindowUi>, point: GeoPoint) {
    let view = &ui.map;
    if !view.populated.get() {
        view.state.borrow_mut().focus = Some(point);
        return;
    }
    let zoom = camera::source_zoom(&view.map, FOCUS_WEB_ZOOM);
    if let Some(map) = view.map.map() {
        map.go_to_full(point.lat, point.lon, zoom);
    }
}

/// Open every photo on screen beside the map; `false` when there are none.
pub(super) fn open_visible(ui: &Rc<LibraryWindowUi>) -> bool {
    let Some(current) = camera::view_of(&ui.map.map) else {
        return false;
    };
    let (markers, members) = {
        let state = ui.map.state.borrow();
        let members = cluster::markers_in_view_projected(&state.projected, &current);
        (state.projected.markers().clone(), members)
    };
    if members.is_empty() {
        return false;
    }
    render::open_members(ui, &markers, &members, Some(gettext("This Area")));
    true
}

/// Fit the map camera onto the currently selected `MapArea` photos (revealing the map if hidden).
pub fn zoom_to_open_area(ui: &Rc<LibraryWindowUi>) {
    if super::layout::photos_full(ui) {
        super::layout::set_photos_full(ui, false);
    }
    let (markers, members) = {
        let state = ui.map.state.borrow();
        let members: Vec<usize> = state.selected.iter().copied().collect();
        (state.projected.markers().clone(), members)
    };
    render::zoom_to_members(&ui.map, &markers, &members);
}

/// Mark `point` as the user's position and fly there.
pub(super) fn show_here(ui: &Rc<LibraryWindowUi>, point: GeoPoint) {
    ui.map.here_layer.remove_all();
    ui.map.here_layer.add_marker(&markers::here(point));
    let zoom = camera::source_zoom(&ui.map.map, FOCUS_WEB_ZOOM);
    if let Some(map) = ui.map.map.map() {
        map.go_to_full(point.lat, point.lon, zoom);
    }
}

pub(super) fn clear_selection(ui: &Rc<LibraryWindowUi>) {
    if !ui.map.state.borrow().selected.is_empty() {
        render::select(&ui.map, &[]);
    }
}

/// Load the markers again with the current Map Settings, now if the map shows.
pub fn reload(ui: &Rc<LibraryWindowUi>) {
    ui.map.populated.set(false);
    if ui.map.root.is_mapped() {
        load(ui.clone());
    }
}

fn load(ui: Rc<LibraryWindowUi>) {
    if ui.map.loading.replace(true) {
        return;
    }
    show_status(&ui.map, Status::Loading);
    glib::MainContext::default().spawn_local(async move {
        let source = super::album::marker_source(&ui);
        let result = super::album::fetch_markers(&ui, &source).await;
        ui.map.loading.set(false);
        if super::album::marker_source(&ui) != source {
            return load(ui);
        }
        match result {
            Ok(markers) => apply_markers(&ui, markers),
            Err(_) if ui.ctx.offline.is_offline() => show_status(&ui.map, Status::Offline),
            Err(err) => show_status(&ui.map, Status::Error(&err)),
        }
    });
}

fn apply_markers(ui: &Rc<LibraryWindowUi>, markers: Vec<MapMarker>) {
    let view = &ui.map;
    render::clear_shown(view);
    let empty = markers.is_empty();
    {
        let mut state = view.state.borrow_mut();
        state.projected = ProjectedMarkers::new(Arc::new(markers));
        state.generation += 1;
        state.clusters.clear();
        state.computing.clear();
        state.selected.clear();
    }
    view.populated.set(true);
    let status = if empty && ui.ctx.offline.is_offline() {
        Status::Offline
    } else if empty {
        Status::Empty
    } else {
        Status::Hidden
    };
    show_status(view, status);
    place_camera(view);
    render::refresh_markers(ui);
}

/// A pending focus wins; otherwise fit all markers the first time they load.
fn place_camera(view: &MapView) {
    let (Some(map), Some(viewport)) = (view.map.map(), view.map.viewport()) else {
        return;
    };
    let tile_size = camera::tile_size_of(&view.map);
    let focus_zoom = camera::source_zoom(&view.map, FOCUS_WEB_ZOOM);
    let mut state = view.state.borrow_mut();
    let target = match state.focus.take() {
        Some(point) => Some((point.lat, point.lon, focus_zoom)),
        None if !state.camera_placed => {
            let size = camera::view_of(&view.map).map(|v| (v.width, v.height));
            let (width, height) = size.unwrap_or(FALLBACK_SIZE);
            cluster::fit_for_tile(state.projected.markers(), width, height, tile_size)
        }
        None => None,
    };
    if let Some((lat, lon, zoom)) = target {
        viewport.set_zoom_level(zoom);
        map.center_on(lat, lon);
        state.camera_placed = true;
    }
}

/// At most one refresh per delay, so markers keep up while the map is dragged.
fn schedule_refresh(ui: &Rc<LibraryWindowUi>) {
    if ui.map.refresh_pending.borrow().is_some() {
        return;
    }
    let weak = Rc::downgrade(ui);
    let id = glib::timeout_add_local_once(REFRESH_DELAY, move || {
        if let Some(ui) = weak.upgrade() {
            ui.map.refresh_pending.take();
            render::refresh_markers(&ui);
        }
    });
    ui.map.refresh_pending.replace(Some(id));
}

#[cfg(test)]
mod tests {
    use super::{Cluster, marker_key};

    #[test]
    fn photos_keep_their_marker_across_zoom_levels() {
        let photo = Cluster {
            key: (1, 1),
            x: 0.0,
            y: 0.0,
            lat: 0.0,
            lon: 0.0,
            members: vec![7],
        };
        let group = Cluster {
            members: vec![7, 8],
            ..photo.clone()
        };
        assert_eq!(marker_key(3, &photo), marker_key(9, &photo));
        assert_ne!(marker_key(3, &group), marker_key(4, &group));
    }
}
