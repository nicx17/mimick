//! Marker diffing, in-place selection updates, background clustering, and cluster menus.

use gettextrs::gettext;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gtk::prelude::*;
use shumate::prelude::*;

use crate::api_client::MapMarker;
use crate::library::LibraryWindowUi;
use crate::library::context_menu::{Menu, connect_context_menu, menu_key};
use crate::library::navigation;
use crate::library::state::{AssetIds, LibrarySource};

use super::super::camera;
use super::super::cluster::{self, Cluster, PixelWindow};
use super::super::markers::{self, Members};
use super::{FALLBACK_SIZE, MapView, MarkerKey, ShownMarker, marker_key};

/// Update `selected` and toggle `.selected` in-place on visible markers without rebuilding them.
pub(super) fn select(view: &MapView, members: &[usize]) {
    let mut state = view.state.borrow_mut();
    state.selected = members.iter().copied().collect();
    let selected = state.selected.clone();
    for entry in state.shown.values() {
        let overlaps = entry
            .members
            .as_slice()
            .iter()
            .any(|idx| selected.contains(idx));
        if overlaps {
            entry.button.add_css_class("selected");
        } else {
            entry.button.remove_css_class("selected");
        }
    }
}

/// Show the clusters inside the viewport, prioritizing the active zoom level before prefetching.
pub(super) fn refresh_markers(ui: &Rc<LibraryWindowUi>) {
    let view = &ui.map;
    let Some(current) = camera::view_of(&view.map) else {
        return;
    };
    if view.state.borrow().projected.is_empty() {
        return;
    }
    let (level, window) = PixelWindow::around(&current);
    let cached = view.state.borrow().clusters.get(&level).cloned();
    let Some(clusters) = cached else {
        request_clusters(ui, level);
        return;
    };
    request_clusters(ui, level.saturating_sub(1));
    request_clusters(ui, cluster::cluster_level(f64::from(level) + 1.0));
    let visible: HashMap<MarkerKey, usize> = clusters
        .iter()
        .enumerate()
        .filter(|(_, cluster)| window.contains(cluster.x, cluster.y))
        .map(|(index, cluster)| (marker_key(level, cluster), index))
        .collect();
    remove_hidden(view, &visible);
    add_missing(ui, &clusters, &visible);
}

fn request_clusters(ui: &Rc<LibraryWindowUi>, level: u32) {
    let (projected, generation) = {
        let mut state = ui.map.state.borrow_mut();
        let generation = state.generation;
        if state.clusters.contains_key(&level) || !state.computing.insert((generation, level)) {
            return;
        }
        (state.projected.clone(), generation)
    };
    let weak = Rc::downgrade(ui);
    glib::MainContext::default().spawn_local(async move {
        let computed =
            tokio::task::spawn_blocking(move || cluster::cluster_projected(&projected, level))
                .await
                .ok();
        if let Some(ui) = weak.upgrade() {
            store_clusters(&ui, generation, level, computed);
        }
    });
}

fn store_clusters(
    ui: &Rc<LibraryWindowUi>,
    generation: u64,
    level: u32,
    computed: Option<Vec<Cluster>>,
) {
    {
        let mut state = ui.map.state.borrow_mut();
        state.computing.remove(&(generation, level));
        let Some(clusters) = computed.filter(|_| state.generation == generation) else {
            return;
        };
        cluster::evict_far_levels(&mut state.clusters, level);
        state.clusters.insert(level, Arc::new(clusters));
    }
    let active_level = camera::view_of(&ui.map.map).map(|v| cluster::cluster_level(v.web_zoom()));
    if active_level == Some(level) {
        refresh_markers(ui);
    }
}

pub(super) fn clear_shown(view: &MapView) {
    view.layer.remove_all();
    view.state.borrow_mut().shown.clear();
}

fn remove_hidden(view: &MapView, visible: &HashMap<MarkerKey, usize>) {
    view.state.borrow_mut().shown.retain(|key, entry| {
        let keep = visible.contains_key(key);
        if !keep {
            view.layer.remove_marker(&entry.marker);
        }
        keep
    });
}

fn add_missing(
    ui: &Rc<LibraryWindowUi>,
    clusters: &Arc<Vec<Cluster>>,
    visible: &HashMap<MarkerKey, usize>,
) {
    let view = &ui.map;
    let (markers, selected, missing) = {
        let state = view.state.borrow();
        let missing: Vec<(MarkerKey, usize)> = visible
            .iter()
            .filter(|(key, _)| !state.shown.contains_key(*key))
            .map(|(key, index)| (*key, *index))
            .collect();
        (
            state.projected.markers().clone(),
            state.selected.clone(),
            missing,
        )
    };
    for (key, index) in missing {
        let entry = build_shown_marker(ui, &markers, clusters, index, &selected);
        view.layer.add_marker(&entry.marker);
        view.state.borrow_mut().shown.insert(key, entry);
    }
}

fn build_shown_marker(
    ui: &Rc<LibraryWindowUi>,
    markers: &Arc<Vec<MapMarker>>,
    clusters: &Arc<Vec<Cluster>>,
    index: usize,
    selected: &HashSet<usize>,
) -> ShownMarker {
    let cluster = &clusters[index];
    let (button, members) = match cluster.members.as_slice() {
        [single] => (
            markers::photo(ui, &markers[*single].id),
            Members::Photo([*single]),
        ),
        group => (
            markers::cluster_card(ui, &markers[group[0]].id, group.len()),
            Members::Cluster(clusters.clone(), index),
        ),
    };
    if cluster.members.iter().any(|idx| selected.contains(idx)) {
        button.add_css_class("selected");
    }
    markers::place_tooltip(&button, markers.clone(), members.clone());
    wire_marker_actions(ui, &button, markers, &members);
    let marker = shumate::Marker::new();
    marker.set_child(Some(&button));
    marker.set_location(cluster.lat, cluster.lon);
    ShownMarker {
        marker,
        button,
        members,
    }
}

fn wire_marker_actions(
    ui: &Rc<LibraryWindowUi>,
    button: &gtk::Button,
    markers: &Arc<Vec<MapMarker>>,
    members: &Members,
) {
    let (weak, markers_click, members_click) =
        (Rc::downgrade(ui), markers.clone(), members.clone());
    button.connect_clicked(move |_| {
        if let Some(ui) = weak.upgrade() {
            open_members(&ui, &markers_click, members_click.as_slice(), None);
        }
    });
    if members.as_slice().len() <= 1 {
        return;
    }
    let (weak_ui, weak_btn, markers_menu, members_menu) = (
        Rc::downgrade(ui),
        button.downgrade(),
        markers.clone(),
        members.clone(),
    );
    let open_menu = Rc::new(move |x: f64, y: f64| {
        let (Some(ui), Some(btn)) = (weak_ui.upgrade(), weak_btn.upgrade()) else {
            return;
        };
        show_cluster_menu(&ui, &btn, &markers_menu, &members_menu, x, y);
    });
    let on_secondary = open_menu.clone();
    connect_context_menu(button, move |x, y| on_secondary(x, y));
    let weak_key_btn = button.downgrade();
    button.add_controller(menu_key(move || {
        if let Some(btn) = weak_key_btn.upgrade() {
            open_menu(f64::from(btn.width()) / 2.0, f64::from(btn.height()) / 2.0);
        }
    }));
}

fn show_cluster_menu(
    ui: &Rc<LibraryWindowUi>,
    button: &gtk::Button,
    markers: &Arc<Vec<MapMarker>>,
    members: &Members,
    x: f64,
    y: f64,
) {
    let menu = Menu::new(button, x, y);
    let (ui_show, markers_show, members_show) = (ui.clone(), markers.clone(), members.clone());
    menu.add_with_icon(
        "image-x-generic-symbolic",
        &gettext("Show Photos"),
        false,
        move || open_members(&ui_show, &markers_show, members_show.as_slice(), None),
    );
    let (ui_zoom, markers_zoom, members_zoom) = (ui.clone(), markers.clone(), members.clone());
    menu.add_with_icon(
        "zoom-fit-best-symbolic",
        &gettext("Zoom to Area"),
        false,
        move || zoom_to_members(&ui_zoom.map, &markers_zoom, members_zoom.as_slice()),
    );
    menu.popup();
}

/// Fit `view`'s camera onto `members`.
pub(super) fn zoom_to_members(view: &MapView, markers: &[MapMarker], members: &[usize]) {
    if members.is_empty() {
        return;
    }
    let size = camera::view_of(&view.map).map(|v| (v.width, v.height));
    let (width, height) = size.unwrap_or(FALLBACK_SIZE);
    let tile_size = camera::tile_size_of(&view.map);
    if let Some((lat, lon, zoom)) = cluster::fit_members(markers, members, width, height, tile_size)
        && let Some(map) = view.map.map()
    {
        map.go_to_full(lat, lon, zoom);
    }
}

/// List `members` beside the map, titled `label` or after their most common place.
pub(super) fn open_members(
    ui: &Rc<LibraryWindowUi>,
    markers: &[MapMarker],
    members: &[usize],
    label: Option<String>,
) {
    let ids = members.iter().map(|&i| markers[i].id.clone()).collect();
    let label = label
        .or_else(|| cluster::area_label(markers, members))
        .unwrap_or_else(|| gettext("Map Area"));
    select(&ui.map, members);
    navigation::navigate_source(
        ui,
        LibrarySource::MapArea {
            ids: AssetIds(ids),
            label,
        },
    );
}
