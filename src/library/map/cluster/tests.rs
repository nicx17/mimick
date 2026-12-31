use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::Arc;

use crate::api_client::MapMarker;

use super::{
    CLUSTER_RADIUS_PX, Cluster, FIT_MAX_ZOOM, MAX_CLUSTER_LEVEL, PixelWindow, View, WEB_TILE_PX,
    area_label, bin_key, clamp_centre_lat, cluster, cluster_level, evict_far_levels, fit,
    fit_for_tile, lat_fraction, latitude_at, markers_in_view, min_zoom_for, world_px, world_size,
};

#[test]
fn the_cluster_cache_drops_the_farthest_levels() {
    let mut cache: HashMap<u32, Arc<Vec<Cluster>>> = [2, 4, 5, 6, 7]
        .into_iter()
        .map(|l| (l, Arc::default()))
        .collect();
    evict_far_levels(&mut cache, 8);
    let mut kept: Vec<u32> = cache.keys().copied().collect();
    kept.sort_unstable();
    assert_eq!(kept, [4, 5, 6, 7]);
}

fn marker(id: &str, lat: f64, lon: f64, city: Option<&str>) -> MapMarker {
    MapMarker {
        id: id.into(),
        lat,
        lon,
        city: city.map(Into::into),
        country: Some("Portugal".into()),
    }
}

fn view(lat: f64, lon: f64, zoom: f64) -> View {
    View {
        lat,
        lon,
        zoom,
        tile_size: WEB_TILE_PX,
        width: 800.0,
        height: 600.0,
        rotation: 0.0,
    }
}

#[test]
fn world_px_matches_web_mercator() {
    assert_eq!(world_px(0.0, 0.0, 0), (128.0, 128.0));
    let (x, _) = world_px(0.0, 180.0, 1);
    assert_eq!(x, 512.0);
    let (_, y) = world_px(90.0, 0.0, 0);
    assert!(y.abs() < 1e-6);
    assert!((latitude_at(lat_fraction(51.5)) - 51.5).abs() < 1e-9);
}

#[test]
fn nearby_markers_share_a_cluster_until_zoomed_in() {
    let markers = [
        marker("a", 38.7223, -9.1393, Some("Lisbon")),
        marker("b", 38.7230, -9.1400, Some("Lisbon")),
        marker("c", 41.1579, -8.6291, Some("Porto")),
    ];
    let far = cluster(&markers, 3);
    assert_eq!(far.len(), 1);
    assert_eq!(far[0].members.len(), 3);
    let near = cluster(&markers, 10);
    assert_eq!(near.len(), 2);
    let lisbon = near.iter().find(|c| c.members.len() == 2).unwrap();
    assert!((lisbon.lat - 38.72265).abs() < 1e-9);
}

#[test]
fn clusters_in_neighbouring_bins_merge_when_close() {
    let level = 4;
    let (x, y) = world_px(10.0, 10.0, level);
    let edge = (x / CLUSTER_RADIUS_PX).ceil() * CLUSTER_RADIUS_PX;
    let lon_at = |px: f64| px / world_size(f64::from(level)) * 360.0 - 180.0;
    let markers = [
        marker("a", 10.0, lon_at(edge - 5.0), None),
        marker("b", 10.0, lon_at(edge + 5.0), None),
    ];
    assert_ne!(
        bin_key(edge - 5.0, y),
        bin_key(edge + 5.0, y),
        "the two markers straddle a bin edge"
    );
    assert_eq!(cluster(&markers, level).len(), 1);
}

#[test]
fn the_fullest_bin_keeps_its_place() {
    let mut markers: Vec<MapMarker> = (0..5)
        .map(|i| marker(&i.to_string(), 40.0, 0.0, None))
        .collect();
    markers.push(marker("far", -40.0, 120.0, None));
    let clusters = cluster(&markers, 6);
    assert_eq!(clusters.len(), 2);
    assert_eq!(clusters[0].members.len(), 5);
}

#[test]
fn cluster_level_floors_and_caps_zoom() {
    assert_eq!(cluster_level(3.9), 3);
    assert_eq!(cluster_level(-1.0), 0);
    assert_eq!(cluster_level(25.0), MAX_CLUSTER_LEVEL);
}

#[test]
fn window_covers_the_viewport_plus_the_radius_and_antimeridian() {
    let (level, window) = PixelWindow::around(&view(0.0, 0.0, 4.0));
    assert_eq!(level, 4);
    let (x, y) = world_px(0.0, 0.0, 4);
    assert!(window.contains(x, y));
    assert!(window.contains(x + 400.0 + CLUSTER_RADIUS_PX - 1.0, y));
    assert!(!window.contains(x + 400.0 + CLUSTER_RADIUS_PX + 1.0, y));
    let rotated = View {
        rotation: PI / 2.0,
        ..view(0.0, 0.0, 4.0)
    };
    let (_, window) = PixelWindow::around(&rotated);
    assert!(window.contains(x, y + 400.0));

    // Across ±180° in the Pacific, both +179° and -179° fall inside the window.
    let (_, pacific) = PixelWindow::around(&view(-15.0, 179.5, 5.0));
    let (east_x, east_y) = world_px(-15.0, 179.0, 5);
    let (west_x, west_y) = world_px(-15.0, -179.0, 5);
    assert!(pacific.contains(east_x, east_y));
    assert!(pacific.contains(west_x, west_y));
}

#[test]
fn tile_size_512_matches_web_256_at_one_zoom_lower() {
    let v256 = view(38.7, -9.1, 6.0);
    let v512 = View {
        zoom: 5.0,
        tile_size: 512.0,
        ..v256
    };
    assert_eq!(v256.web_zoom(), v512.web_zoom());
    assert_eq!(PixelWindow::around(&v256), PixelWindow::around(&v512));
    let markers = [
        marker("in", 38.7, -9.1, None),
        marker("out", 50.0, 10.0, None),
    ];
    assert_eq!(
        markers_in_view(&markers, &v256),
        markers_in_view(&markers, &v512)
    );
    let (_, _, z256) = fit_for_tile(&markers, 800.0, 600.0, 256.0).unwrap();
    let (_, _, z512) = fit_for_tile(&markers, 800.0, 600.0, 512.0).unwrap();
    assert!((z256 - z512 - 1.0).abs() < 1e-9);
}

#[test]
fn markers_in_view_wrap_around_the_antimeridian() {
    let markers = [
        marker("fiji", -17.7, 178.0, None),
        marker("samoa", -13.8, -172.0, None),
        marker("lisbon", 38.7, -9.1, None),
    ];
    let pacific = view(-15.0, 180.0, 4.0);
    assert_eq!(markers_in_view(&markers, &pacific), vec![0, 1]);
    let world = view(0.0, 0.0, 0.0);
    assert_eq!(markers_in_view(&markers, &world).len(), 3);
}

#[test]
fn camera_limits_keep_one_world_on_screen() {
    assert_eq!(min_zoom_for(1024.0, 256.0), 2.0);
    assert_eq!(min_zoom_for(1024.0, 512.0), 1.0);
    assert_eq!(min_zoom_for(100.0, 256.0), 0.0);
    assert!((clamp_centre_lat(10.0, 3.0, 256.0, 600.0) - 10.0).abs() < 1e-9);
    let top = clamp_centre_lat(85.0, 2.0, 256.0, 1000.0);
    let (_, y) = world_px(top, 0.0, 2);
    assert!((y - 500.0).abs() < 1e-6);
    assert!(clamp_centre_lat(-85.0, 2.0, 256.0, 1000.0) < 0.0);
}

#[test]
fn rotated_views_cover_a_wider_area() {
    let quarter = View {
        rotation: PI / 2.0,
        ..view(0.0, 0.0, 2.0)
    };
    let (width, height) = quarter.extent();
    assert!((width - 600.0).abs() < 1e-9 && (height - 800.0).abs() < 1e-9);
}

#[test]
fn area_label_prefers_the_most_common_city() {
    let markers = [
        marker("a", 0.0, 0.0, Some("Porto")),
        marker("b", 0.0, 0.0, Some("Lisbon")),
        marker("c", 0.0, 0.0, Some(" Lisbon ")),
        marker("d", 0.0, 0.0, None),
    ];
    assert_eq!(
        area_label(&markers, &[0, 1, 2, 3]).as_deref(),
        Some("Lisbon")
    );
    assert_eq!(area_label(&markers, &[3]).as_deref(), Some("Portugal"));
    assert_eq!(area_label(&markers, &[0, 1]).as_deref(), Some("Lisbon"));
}

#[test]
fn fit_centres_on_the_markers_including_across_antimeridian() {
    let markers = [marker("a", 38.0, -9.0, None), marker("b", 42.0, -7.0, None)];
    let (lat, lon, zoom) = fit(&markers, 800.0, 600.0).unwrap();
    assert_eq!((lat, lon), (40.0, -8.0));
    assert!((5.0..8.0).contains(&zoom));
    let (_, _, single) = fit(&markers[..1], 800.0, 600.0).unwrap();
    assert_eq!(single, FIT_MAX_ZOOM);
    assert_eq!(fit(&[], 800.0, 600.0), None);

    let pacific = [
        marker("fiji", -18.0, 178.0, None),
        marker("samoa", -14.0, -172.0, None),
    ];
    let (p_lat, p_lon, p_zoom) = fit(&pacific, 800.0, 600.0).unwrap();
    assert_eq!(p_lat, -16.0);
    assert!((p_lon - -177.0).abs() < 1e-9);
    assert!(p_zoom > 4.0);
}
