//! Widget builders, map polyline/marker overlay, and option rows for Track Geotagging.

use std::rc::Rc;
use std::sync::Arc;

use chrono::DateTime;
use gettextrs::gettext;
use gtk::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

use crate::api_client::{ImmichApiClient, MapMarker};
use crate::i18n::fill;
use crate::library::time_zones;

use super::super::camera;
use super::super::cluster;
use super::super::coords::GeoPoint;
use super::super::minimap::pin;
use super::super::styles::{MapAppearance, MapStyle};
use super::super::tiles::Tiles;
use super::matcher::{MatchKind, MatchedPhoto};
use super::parser::ParsedTrack;

pub(super) const MAX_GAPS_SECS: [i64; 5] = [300, 900, 3600, 21600, 86400];
pub(super) const ENDPOINT_MARGINS_SECS: [i64; 5] = [0, 60, 300, 900, 3600];

pub(super) struct TrackDialogWidgets {
    pub dialog: adw::Dialog,
    pub apply_btn: gtk::Button,
    pub track_row: adw::ActionRow,
    pub map_overlay: gtk::Overlay,
    pub map: shumate::SimpleMap,
    pub marker_layer: shumate::MarkerLayer,
    pub path_layers: std::cell::RefCell<Vec<shumate::PathLayer>>,
    pub zone_row: adw::ComboRow,
    pub zones: Vec<String>,
    pub offset_hours: adw::SpinRow,
    pub offset_mins: adw::SpinRow,
    pub offset_secs: adw::SpinRow,
    pub max_gap_row: adw::ComboRow,
    pub margin_row: adw::ComboRow,
    pub skip_existing_row: adw::SwitchRow,
    pub summary_label: gtk::Label,
    pub matches_group: adw::PreferencesGroup,
    pub matches_list: gtk::ListBox,
    pub progress: gtk::ProgressBar,
}

pub(super) fn build_widgets(
    subtitle: &str,
    api: Arc<ImmichApiClient>,
    base_style: MapStyle,
    appearance: MapAppearance,
    has_existing_locations: bool,
) -> TrackDialogWidgets {
    let apply_btn = suggested_apply_button();
    let (track_row, summary_label, progress) = (
        build_track_file_row(),
        dim_caption_label(),
        build_progress_bar(),
    );
    let (map_overlay, map, marker_layer) = build_preview_map(api, base_style, appearance);
    let (zones, zone_row) = build_camera_zone_row();
    let offsets = build_offset_rows();
    let rules = build_rule_rows(has_existing_locations);
    let (matches_group, matches_list) = build_matches_group();
    let content = assemble_dialog_body(DialogBodyParts {
        track_row: &track_row,
        map_overlay: &map_overlay,
        zone_row: &zone_row,
        offsets: &offsets,
        rules: &rules,
        summary_label: &summary_label,
        matches_group: &matches_group,
        progress: &progress,
    });
    TrackDialogWidgets {
        dialog: wrap_dialog_shell(subtitle, &content, &apply_btn),
        apply_btn,
        track_row,
        map_overlay,
        map,
        marker_layer,
        path_layers: std::cell::RefCell::default(),
        zone_row,
        zones,
        offset_hours: offsets.0,
        offset_mins: offsets.1,
        offset_secs: offsets.2,
        max_gap_row: rules.0,
        margin_row: rules.1,
        skip_existing_row: rules.2,
        summary_label,
        matches_group,
        matches_list,
        progress,
    }
}

fn suggested_apply_button() -> gtk::Button {
    gtk::Button::builder()
        .label(gettext("Apply"))
        .css_classes(["suggested-action"])
        .sensitive(false)
        .build()
}

fn build_progress_bar() -> gtk::ProgressBar {
    gtk::ProgressBar::builder()
        .show_text(true)
        .visible(false)
        .build()
}

fn dim_caption_label() -> gtk::Label {
    gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .css_classes(["dim-label", "caption"])
        .build()
}

fn build_rule_rows(has_existing: bool) -> (adw::ComboRow, adw::ComboRow, adw::SwitchRow) {
    (
        build_max_gap_row(),
        build_margin_row(),
        build_skip_existing_row(has_existing),
    )
}

fn build_track_file_row() -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(gettext("Track File"))
        .subtitle(gettext("Choose a GPX (.gpx) or GeoJSON (.geojson) track…"))
        .use_markup(false)
        .activatable(true)
        .build();
    let icon = gtk::Image::builder()
        .icon_name("document-open-symbolic")
        .valign(gtk::Align::Center)
        .build();
    row.add_suffix(&icon);
    row
}

fn build_preview_map(
    api: Arc<ImmichApiClient>,
    base_style: MapStyle,
    appearance: MapAppearance,
) -> (gtk::Overlay, shumate::SimpleMap, shumate::MarkerLayer) {
    let map = shumate::SimpleMap::builder().height_request(210).build();
    camera::hold_in_world(&map);
    let viewport = map.viewport().expect("SimpleMap creates viewport");
    viewport.set_zoom_level(2.0);
    if let Some(inner) = map.map() {
        inner.center_on(20.0, 0.0);
    }
    let marker_layer = shumate::MarkerLayer::new(&viewport);
    map.add_overlay_layer(&marker_layer);
    let card = build_satellite_toggle_card(&map, api, base_style, appearance);
    let overlay = gtk::Overlay::builder()
        .child(&map)
        .overflow(gtk::Overflow::Hidden)
        .visible(false)
        .css_classes(["mimick-location-map"])
        .build();
    overlay.add_overlay(&card);
    (overlay, map, marker_layer)
}

fn build_satellite_toggle_card(
    map: &shumate::SimpleMap,
    api: Arc<ImmichApiClient>,
    base_style: MapStyle,
    appearance: MapAppearance,
) -> gtk::Box {
    let tiles = Tiles::new();
    tiles.preset(base_style, appearance);
    tiles.attach_with_api(api.clone(), map);
    let sat_toggle = gtk::ToggleButton::builder()
        .icon_name("mimick-layers-symbolic")
        .tooltip_text(gettext("Toggle satellite view"))
        .active(base_style == MapStyle::Hybrid)
        .css_classes(["flat", "mimick-map-control"])
        .build();
    let fallback = if base_style == MapStyle::Hybrid {
        MapStyle::Immich
    } else {
        base_style
    };
    let map_for_toggle = map.clone();
    sat_toggle.connect_toggled(move |btn| {
        let next = if btn.is_active() {
            MapStyle::Hybrid
        } else {
            fallback
        };
        tiles.preset(next, appearance);
        tiles.attach_with_api(api.clone(), &map_for_toggle);
    });
    let card = gtk::Box::builder()
        .overflow(gtk::Overflow::Hidden)
        .halign(gtk::Align::End)
        .valign(gtk::Align::Start)
        .margin_top(10)
        .margin_end(10)
        .css_classes(["mimick-map-card"])
        .build();
    card.append(&sat_toggle);
    card
}

fn build_camera_zone_row() -> (Vec<String>, adw::ComboRow) {
    let zones = time_zones::all();
    let now = chrono::Local::now()
        .format(crate::library::asset_edit::DATE_FORMAT)
        .to_string();
    let zone_labels = time_zones::zone_labels(&zones, &now);
    let as_is = gettext("Use photo timestamp as-is (UTC)");
    let all_labels: Vec<&str> = std::iter::once(as_is.as_str())
        .chain(zone_labels.iter().map(String::as_str))
        .collect();
    let model = gtk::StringList::new(&all_labels);
    let row = adw::ComboRow::builder()
        .title(gettext("Camera Time Zone"))
        .subtitle(gettext(
            "Re-interpret local camera clock if photos lacked a time zone",
        ))
        .model(&model)
        .enable_search(true)
        .search_match_mode(gtk::StringFilterMatchMode::Substring)
        .expression(gtk::PropertyExpression::new(
            gtk::StringObject::static_type(),
            None::<gtk::Expression>,
            "string",
        ))
        .selected(0)
        .build();
    (zones, row)
}

fn build_offset_rows() -> (adw::SpinRow, adw::SpinRow, adw::SpinRow) {
    let spin = |title: String, limit: f64| {
        adw::SpinRow::builder()
            .title(title)
            .adjustment(&gtk::Adjustment::new(0.0, -limit, limit, 1.0, 5.0, 0.0))
            .numeric(true)
            .build()
    };
    (
        spin(gettext("Clock Offset (Hours)"), 48.0),
        spin(gettext("Clock Offset (Minutes)"), 59.0),
        spin(gettext("Clock Offset (Seconds)"), 59.0),
    )
}

fn build_max_gap_row() -> adw::ComboRow {
    let labels = [
        gettext("5 minutes"),
        gettext("15 minutes"),
        gettext("1 hour"),
        gettext("6 hours"),
        gettext("24 hours"),
    ];
    let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    adw::ComboRow::builder()
        .title(gettext("Max Interpolation Gap"))
        .subtitle(gettext("Largest time gap bridged between two track points"))
        .model(&gtk::StringList::new(&refs))
        .selected(2)
        .build()
}

fn build_margin_row() -> adw::ComboRow {
    let labels = [
        gettext("Exact bounds only"),
        gettext("1 minute"),
        gettext("5 minutes"),
        gettext("15 minutes"),
        gettext("1 hour"),
    ];
    let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    adw::ComboRow::builder()
        .title(gettext("Track Endpoint Tolerance"))
        .subtitle(gettext(
            "Snap photos taken slightly before or after the track",
        ))
        .model(&gtk::StringList::new(&refs))
        .selected(2)
        .build()
}

fn build_skip_existing_row(has_existing: bool) -> adw::SwitchRow {
    adw::SwitchRow::builder()
        .title(gettext("Skip Already Geotagged Photos"))
        .active(true)
        .visible(has_existing)
        .build()
}

fn build_matches_group() -> (adw::PreferencesGroup, gtk::ListBox) {
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Preview Matches"))
        .visible(false)
        .build();
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    group.add(&list);
    (group, list)
}

fn build_expander(title: &str, subtitle: &str, rows: &[&gtk::Widget]) -> adw::ExpanderRow {
    let expander = adw::ExpanderRow::builder()
        .title(title)
        .subtitle(subtitle)
        .use_markup(false)
        .build();
    for row in rows {
        expander.add_row(*row);
    }
    expander
}

struct DialogBodyParts<'a> {
    track_row: &'a adw::ActionRow,
    map_overlay: &'a gtk::Overlay,
    zone_row: &'a adw::ComboRow,
    offsets: &'a (adw::SpinRow, adw::SpinRow, adw::SpinRow),
    rules: &'a (adw::ComboRow, adw::ComboRow, adw::SwitchRow),
    summary_label: &'a gtk::Label,
    matches_group: &'a adw::PreferencesGroup,
    progress: &'a gtk::ProgressBar,
}

fn assemble_dialog_body(parts: DialogBodyParts<'_>) -> gtk::Box {
    let file_group = adw::PreferencesGroup::new();
    file_group.add(parts.track_row);
    let timing_expander = build_expander(
        &gettext("Time Zone & Clock Offset"),
        &gettext("Align camera timestamps with the GPS track"),
        &[
            parts.zone_row.upcast_ref(),
            parts.offsets.0.upcast_ref(),
            parts.offsets.1.upcast_ref(),
            parts.offsets.2.upcast_ref(),
        ],
    );
    let rules_expander = build_expander(
        &gettext("Matching Rules"),
        &gettext("Interpolation gap and overwrite options"),
        &[
            parts.rules.0.upcast_ref(),
            parts.rules.1.upcast_ref(),
            parts.rules.2.upcast_ref(),
        ],
    );
    let options_group = adw::PreferencesGroup::new();
    options_group.add(&timing_expander);
    options_group.add(&rules_expander);
    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(12)
        .margin_bottom(16)
        .margin_start(14)
        .margin_end(14)
        .build();
    body.append(&file_group);
    body.append(parts.map_overlay);
    body.append(&options_group);
    body.append(parts.progress);
    body.append(parts.summary_label);
    body.append(parts.matches_group);
    body
}

fn wrap_dialog_shell(subtitle: &str, content: &gtk::Box, apply_btn: &gtk::Button) -> adw::Dialog {
    let cancel = gtk::Button::builder().label(gettext("Cancel")).build();
    let title_text = gettext("Geotag from Track");
    let header = adw::HeaderBar::builder()
        .show_start_title_buttons(false)
        .show_end_title_buttons(false)
        .title_widget(&adw::WindowTitle::new(&title_text, subtitle))
        .build();
    header.pack_start(&cancel);
    header.pack_end(apply_btn);
    let scroller = gtk::ScrolledWindow::builder()
        .child(content)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .vexpand(true)
        .build();
    let toolbar = adw::ToolbarView::builder().content(&scroller).build();
    toolbar.add_top_bar(&header);
    let dialog = adw::Dialog::builder()
        .title(&title_text)
        .content_width(600)
        .content_height(700)
        .child(&toolbar)
        .build();
    let d_ref = dialog.clone();
    cancel.connect_clicked(move |_| {
        d_ref.close();
    });
    dialog
}

/// Redraw the GPX/GeoJSON polyline segments and matched photo markers on the preview map.
pub(super) fn render_track_on_map(
    widgets: &TrackDialogWidgets,
    track: &ParsedTrack,
    matched: &[&MatchedPhoto],
) {
    widgets.map_overlay.set_visible(true);
    let Some(viewport) = widgets.map.viewport() else {
        return;
    };
    for old in widgets.path_layers.borrow_mut().drain(..) {
        old.remove_all();
        widgets.map.remove_overlay_layer(&old);
    }
    let stroke = gdk4::RGBA::new(0.14, 0.52, 0.96, 0.92);
    let outline = gdk4::RGBA::new(1.0, 1.0, 1.0, 0.85);
    for segment in &track.polylines {
        if segment.len() < 2 {
            continue;
        }
        let layer = shumate::PathLayer::new(&viewport);
        layer.set_stroke(true);
        layer.set_stroke_width(3.5);
        layer.set_stroke_color(Some(&stroke));
        layer.set_outline_width(1.5);
        layer.set_outline_color(Some(&outline));
        for pt in segment {
            let coord = shumate::Coordinate::new_full(pt.lat, pt.lon);
            layer.add_node(&coord);
        }
        widgets.map.add_overlay_layer(&layer);
        widgets.path_layers.borrow_mut().push(layer);
    }
    // Keep photo pins drawn above the polyline.
    widgets.map.remove_overlay_layer(&widgets.marker_layer);
    widgets.marker_layer.remove_all();
    for m in matched.iter().take(250) {
        widgets.marker_layer.add_marker(&pin(m.point));
    }
    widgets.map.add_overlay_layer(&widgets.marker_layer);
    fit_preview_bounds(&widgets.map, track, matched);
}

fn fit_preview_bounds(map: &shumate::SimpleMap, track: &ParsedTrack, matched: &[&MatchedPhoto]) {
    let mut pts = track.all_geo_points();
    pts.extend(matched.iter().map(|m| m.point));
    if pts.is_empty() {
        return;
    }
    let markers: Vec<MapMarker> = pts
        .into_iter()
        .map(|p| MapMarker {
            id: String::new(),
            lat: p.lat,
            lon: p.lon,
            city: None,
            country: None,
        })
        .collect();
    let w = f64::from(map.width().max(320));
    let h = f64::from(map.height().max(210));
    let tile = camera::tile_size_of(map);
    if let (Some((lat, lon, zoom)), Some(vp), Some(inner)) = (
        cluster::fit_for_tile(&markers, w, h, tile),
        map.viewport(),
        map.map(),
    ) {
        vp.set_zoom_level(zoom);
        inner.center_on(lat, lon);
    }
}

pub(super) fn build_match_row(
    item: &MatchedPhoto,
    included: bool,
    on_toggle: Rc<dyn Fn(String, bool)>,
    on_focus: Rc<dyn Fn(GeoPoint)>,
) -> adw::ActionRow {
    let time_str = DateTime::from_timestamp_millis(item.effective_ms)
        .map(|dt| dt.format("%Y-%m-%d %H:%M:%S UTC").to_string())
        .unwrap_or_default();
    let kind_note = match item.kind {
        MatchKind::Interpolated => fill(gettext("±{s}s"), &[("s", &item.delta_secs.to_string())]),
        MatchKind::NearestEndpoint => fill(
            gettext("endpoint ±{s}s"),
            &[("s", &item.delta_secs.to_string())],
        ),
    };
    let subtitle = format!("{} · {} ({})", item.point.display(), time_str, kind_note);
    let row = adw::ActionRow::builder()
        .title(&item.filename)
        .subtitle(subtitle)
        .use_markup(false)
        .activatable(true)
        .build();
    let check = gtk::CheckButton::builder()
        .active(included)
        .valign(gtk::Align::Center)
        .tooltip_text(gettext("Include this photo"))
        .build();
    let id = item.id.clone();
    check.connect_toggled(move |btn| on_toggle(id.clone(), btn.is_active()));
    row.add_prefix(&check);
    let pt = item.point;
    row.connect_activated(move |_| on_focus(pt));
    row
}
