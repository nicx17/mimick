//! Marker widgets for the Map page: photo cluster cards with count badges, single-photo cards,
//! the "you are here" dot, and the searched place's pin.

use crate::i18n::{fill, plural_n};
use gettextrs::{gettext, ngettext};
use std::sync::Arc;

use gtk::prelude::*;
use shumate::prelude::*;

use crate::api_client::{MapMarker, ThumbnailSize};
use crate::library::LibraryWindowUi;

use super::cluster::{self, Cluster};
use super::coords::GeoPoint;

const PHOTO_PX: i32 = 48;
const PIN_PX: i32 = 32;
/// Where the pin icon's tip sits, as a share of its size.
const PIN_TIP: (f64, f64) = (0.5, 15.0 / 16.0);

/// The photos a marker stands for, without holding a whole zoom level for a single photo.
#[derive(Clone)]
pub enum Members {
    Photo([usize; 1]),
    Cluster(Arc<Vec<Cluster>>, usize),
}

impl Members {
    pub fn as_slice(&self) -> &[usize] {
        match self {
            Self::Photo(single) => single,
            Self::Cluster(clusters, index) => &clusters[*index].members,
        }
    }
}

/// Rounded photo card representing a multi-photo cluster with a top-right count pill badge.
pub fn cluster_card(ui: &LibraryWindowUi, lead_asset_id: &str, count: usize) -> gtk::Button {
    let thumb = thumb_frame(ui, lead_asset_id);
    let badge = gtk::Label::builder()
        .label(compact_count(count))
        .halign(gtk::Align::End)
        .valign(gtk::Align::Start)
        .margin_top(2)
        .margin_end(2)
        .css_classes(["mimick-map-cluster-badge"])
        .build();
    let overlay = gtk::Overlay::builder().child(&thumb).build();
    overlay.add_overlay(&badge);
    gtk::Button::builder()
        .child(&overlay)
        .css_classes(["flat", "mimick-map-cluster-card"])
        .build()
}

/// Rounded photo card representing a single geotagged photo.
pub fn photo(ui: &LibraryWindowUi, asset_id: &str) -> gtk::Button {
    let thumb = thumb_frame(ui, asset_id);
    gtk::Button::builder()
        .child(&thumb)
        .css_classes(["flat", "mimick-map-photo"])
        .build()
}

fn thumb_frame(ui: &LibraryWindowUi, asset_id: &str) -> gtk::Box {
    let fallback = gtk::Image::builder()
        .icon_name("image-x-generic-symbolic")
        .pixel_size(20)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .css_classes(["dim-label"])
        .build();
    let picture = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Cover)
        .can_shrink(true)
        .visible(false)
        .build();
    let overlay = gtk::Overlay::builder().child(&fallback).build();
    overlay.add_overlay(&picture);
    let frame = gtk::Box::builder()
        .width_request(PHOTO_PX)
        .height_request(PHOTO_PX)
        .overflow(gtk::Overflow::Hidden)
        .css_classes(["mimick-map-thumb"])
        .build();
    overlay.set_hexpand(true);
    overlay.set_vexpand(true);
    frame.append(&overlay);
    load_thumbnail(ui, asset_id, &picture, &fallback);
    frame
}

fn load_thumbnail(
    ui: &LibraryWindowUi,
    asset_id: &str,
    picture: &gtk::Picture,
    fallback: &gtk::Image,
) {
    let cache = ui.ctx.thumbnail_cache.clone();
    if let Some(texture) = cache.peek_cached(asset_id, ThumbnailSize::Thumbnail) {
        picture.set_paintable(Some(&texture));
        picture.set_visible(true);
        fallback.set_visible(false);
        return;
    }
    let (id, weak_pic, weak_fb) = (
        asset_id.to_string(),
        picture.downgrade(),
        fallback.downgrade(),
    );
    glib::MainContext::default().spawn_local(async move {
        let gone = || weak_pic.upgrade().is_none();
        let loaded = cache
            .load_thumbnail_cancellable(&id, ThumbnailSize::Thumbnail, gone)
            .await;
        if let (Ok(texture), Some(pic)) = (loaded, weak_pic.upgrade()) {
            pic.set_paintable(Some(&texture));
            pic.set_visible(true);
            if let Some(fb) = weak_fb.upgrade() {
                fb.set_visible(false);
            }
        }
    });
}

/// Tooltip naming the place, worked out only when the pointer rests on the marker.
pub fn place_tooltip(button: &gtk::Button, markers: Arc<Vec<MapMarker>>, members: Members) {
    button.set_has_tooltip(true);
    button.connect_query_tooltip(move |_, _, _, _, tooltip| {
        let members = members.as_slice();
        let place = cluster::area_label(&markers, members);
        tooltip.set_text(Some(&marker_tooltip(members.len(), place.as_deref())));
        true
    });
}

/// Blue dot for the position from the location portal.
pub fn here(point: GeoPoint) -> shumate::Marker {
    let dot = gtk::Box::builder()
        .css_classes(["mimick-map-here"])
        .tooltip_text(gettext("You are here"))
        .build();
    let marker = shumate::Marker::builder().child(&dot).build();
    marker.set_location(point.lat, point.lon);
    marker
}

/// Red pin for a searched place, with its tip on the spot.
pub fn searched(point: GeoPoint, name: &str) -> shumate::Marker {
    let pin = gtk::Image::builder()
        .icon_name("mark-location-symbolic")
        .pixel_size(PIN_PX)
        .tooltip_text(name)
        .css_classes(["mimick-map-searched"])
        .build();
    let marker = shumate::Marker::builder().child(&pin).build();
    let size = f64::from(PIN_PX);
    marker.set_hotspot(size * PIN_TIP.0, size * PIN_TIP.1);
    marker.set_location(point.lat, point.lon);
    marker
}

fn marker_tooltip(count: usize, place: Option<&str>) -> String {
    match place {
        Some(place) => fill(
            ngettext(
                "{n} photo in {place}",
                "{n} photos in {place}",
                plural_n(count),
            ),
            &[("n", &count.to_string()), ("place", place)],
        ),
        None => fill(
            ngettext("{n} photo", "{n} photos", plural_n(count)),
            &[("n", &count.to_string())],
        ),
    }
}

/// Short count for a cluster badge: 999, 1.2k, 25k.
fn compact_count(count: usize) -> String {
    match count {
        0..=999 => count.to_string(),
        1_000..=9_999 => format!("{:.1}k", (count / 100) as f64 / 10.0),
        _ => format!("{}k", count / 1_000),
    }
}

#[cfg(test)]
mod tests {
    use super::{compact_count, marker_tooltip};

    #[test]
    fn counts_are_compact_on_badges() {
        assert_eq!(compact_count(7), "7");
        assert_eq!(compact_count(999), "999");
        assert_eq!(compact_count(1_250), "1.2k");
        assert_eq!(compact_count(9_999), "9.9k");
        assert_eq!(compact_count(25_400), "25k");
    }

    #[test]
    fn tooltips_name_the_place() {
        assert_eq!(marker_tooltip(1, Some("Lisbon")), "1 photo in Lisbon");
        assert_eq!(marker_tooltip(12, None), "12 photos");
    }
}
