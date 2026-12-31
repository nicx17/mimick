//! Radius clustering of map markers in Web Mercator pixel space, and the camera math around it.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;
use std::sync::Arc;

use crate::api_client::MapMarker;

/// Markers whose positions are closer than this on screen join one cluster.
pub const CLUSTER_RADIUS_PX: f64 = 60.0;
pub const WEB_TILE_PX: f64 = 256.0;
const MAX_LAT: f64 = 85.051_128_78;
const MAX_CLUSTER_LEVEL: u32 = 20;
const FIT_MAX_ZOOM: f64 = 14.0;
const FIT_PADDING_ZOOM: f64 = 0.4;
const CACHED_LEVELS: usize = 5;

type BinKey = (i64, i64);

/// Pre-projected unit Web Mercator `(ux, uy)` coordinates in `0..=1`, computed once per load.
#[derive(Clone, Default)]
pub struct ProjectedMarkers {
    markers: Arc<Vec<MapMarker>>,
    unit: Vec<(f64, f64)>,
}

impl ProjectedMarkers {
    pub fn new(markers: Arc<Vec<MapMarker>>) -> Self {
        let unit = markers
            .iter()
            .map(|m| (lon_fraction(m.lon), lat_fraction(m.lat)))
            .collect();
        Self { markers, unit }
    }

    pub fn markers(&self) -> &Arc<Vec<MapMarker>> {
        &self.markers
    }

    pub fn is_empty(&self) -> bool {
        self.markers.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cluster {
    /// The seed bin; stable at one zoom level, so it identifies the marker across pans.
    pub key: BinKey,
    /// World pixel position at the 256 px clustering level.
    pub x: f64,
    pub y: f64,
    pub lat: f64,
    pub lon: f64,
    /// Indices into the marker slice the cluster was built from.
    pub members: Vec<usize>,
}

/// What a map shows: centre, fractional zoom, source tile size, viewport size, and rotation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub lat: f64,
    pub lon: f64,
    pub zoom: f64,
    pub tile_size: f64,
    pub width: f64,
    pub height: f64,
    pub rotation: f64,
}

impl View {
    /// Width and height of the world area the rotated view covers.
    pub fn extent(&self) -> (f64, f64) {
        let (sin, cos) = (self.rotation.sin().abs(), self.rotation.cos().abs());
        (
            self.width * cos + self.height * sin,
            self.width * sin + self.height * cos,
        )
    }

    /// Equivalent 256 px web-map zoom so clustering and screen windows match 512 px styles too.
    pub fn web_zoom(&self) -> f64 {
        let tile = if self.tile_size > 0.0 {
            self.tile_size
        } else {
            WEB_TILE_PX
        };
        self.zoom + (tile / WEB_TILE_PX).log2()
    }
}

#[derive(Default)]
struct Bin {
    members: Vec<usize>,
    sum_x: f64,
    sum_y: f64,
}

impl Bin {
    fn centre(&self) -> (f64, f64) {
        let count = self.members.len() as f64;
        (self.sum_x / count, self.sum_y / count)
    }

    fn absorb(&mut self, other: &Bin, shift_x: f64) {
        self.members.extend_from_slice(&other.members);
        self.sum_x += other.sum_x + shift_x * (other.members.len() as f64);
        self.sum_y += other.sum_y;
    }
}

fn world_size(web_zoom: f64) -> f64 {
    WEB_TILE_PX * 2f64.powf(web_zoom)
}

fn lon_fraction(lon: f64) -> f64 {
    (lon + 180.0) / 360.0
}

fn lon_from_fraction(ux: f64) -> f64 {
    ux.rem_euclid(1.0) * 360.0 - 180.0
}

/// Distance from the world's top edge as a fraction of its height.
fn lat_fraction(lat: f64) -> f64 {
    let lat = lat.clamp(-MAX_LAT, MAX_LAT).to_radians();
    (1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / PI) / 2.0
}

fn latitude_at(fraction: f64) -> f64 {
    (PI * (1.0 - 2.0 * fraction)).sinh().atan().to_degrees()
}

/// Web Mercator pixel position of a coordinate at an integer 256 px `zoom`.
pub fn world_px(lat: f64, lon: f64, zoom: u32) -> (f64, f64) {
    let size = world_size(f64::from(zoom));
    (lon_fraction(lon) * size, lat_fraction(lat) * size)
}

/// Integer 256 px zoom whose clusters are used while the map shows fractional `web_zoom`.
pub fn cluster_level(web_zoom: f64) -> u32 {
    (web_zoom.max(0.0).floor() as u32).min(MAX_CLUSTER_LEVEL)
}

fn bin_key(x: f64, y: f64) -> BinKey {
    (
        (x / CLUSTER_RADIUS_PX).floor() as i64,
        (y / CLUSTER_RADIUS_PX).floor() as i64,
    )
}

fn bin_projected(projected: &ProjectedMarkers, level: u32) -> HashMap<BinKey, Bin> {
    let size = world_size(f64::from(level));
    let mut bins: HashMap<BinKey, Bin> = HashMap::new();
    for (index, &(ux, uy)) in projected.unit.iter().enumerate() {
        let (x, y) = (ux * size, uy * size);
        let bin = bins.entry(bin_key(x, y)).or_default();
        bin.members.push(index);
        bin.sum_x += x;
        bin.sum_y += y;
    }
    bins
}

/// Cluster pre-projected markers at 256 px `level`.
pub fn cluster_projected(projected: &ProjectedMarkers, level: u32) -> Vec<Cluster> {
    let size = world_size(f64::from(level));
    let bins = bin_projected(projected, level);
    let mut seeds: Vec<BinKey> = bins.keys().copied().collect();
    seeds.sort_by_key(|key| (Reverse(bins[key].members.len()), *key));
    let mut taken = HashSet::with_capacity(bins.len());
    let mut clusters = Vec::new();
    for seed in seeds {
        if taken.insert(seed) {
            clusters.push(grow(seed, &bins, &mut taken, &projected.markers, size));
        }
    }
    clusters
}

#[cfg(test)]
pub fn cluster(markers: &[MapMarker], level: u32) -> Vec<Cluster> {
    let projected = ProjectedMarkers::new(Arc::new(markers.to_vec()));
    cluster_projected(&projected, level)
}

fn grow(
    seed: BinKey,
    bins: &HashMap<BinKey, Bin>,
    taken: &mut HashSet<BinKey>,
    markers: &[MapMarker],
    world_w: f64,
) -> Cluster {
    let (seed_x, seed_y) = bins[&seed].centre();
    let max_bin = (world_w / CLUSTER_RADIUS_PX).floor() as i64;
    let mut merged = Bin::default();
    merged.absorb(&bins[&seed], 0.0);
    for (key, shift_x) in neighbours(seed, max_bin, world_w) {
        let Some(bin) = bins.get(&key) else {
            continue;
        };
        let (x, y) = bin.centre();
        if (x + shift_x - seed_x).hypot(y - seed_y) <= CLUSTER_RADIUS_PX && taken.insert(key) {
            merged.absorb(bin, shift_x);
        }
    }
    let (raw_x, y) = merged.centre();
    let x = raw_x.rem_euclid(world_w);
    let lat =
        merged.members.iter().map(|&i| markers[i].lat).sum::<f64>() / (merged.members.len() as f64);
    let lon = if merged.members.len() == 1 {
        markers[merged.members[0]].lon
    } else {
        lon_from_fraction(x / world_w)
    };
    Cluster {
        key: seed,
        x,
        y,
        lat,
        lon,
        members: merged.members,
    }
}

/// Neighbouring bins, wrapping horizontally across the antimeridian when `max_bin > 1`.
fn neighbours((bx, by): BinKey, max_bin: i64, world_w: f64) -> Vec<(BinKey, f64)> {
    let mut out = Vec::with_capacity(10);
    for dx in -1..=1 {
        for dy in -1..=1 {
            if dx == 0 && dy == 0 {
                continue;
            }
            let nx = bx + dx;
            let ny = by + dy;
            out.push(((nx, ny), 0.0));
            if max_bin > 1 && nx < 0 {
                out.push(((nx + max_bin, ny), -world_w));
            } else if max_bin > 1 && nx >= max_bin {
                out.push(((nx - max_bin, ny), world_w));
            }
        }
    }
    out
}

/// World pixels on screen at the clustering level, wrapping horizontally across ±180°.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PixelWindow {
    world_w: f64,
    centre_x: f64,
    half_w: f64,
    min_y: f64,
    max_y: f64,
}

impl PixelWindow {
    /// The 256 px clustering level and the visible window for `view`.
    pub fn around(view: &View) -> (u32, Self) {
        let wz = view.web_zoom();
        let level = cluster_level(wz);
        let world_w = world_size(f64::from(level));
        let scale = 2f64.powf(wz - f64::from(level));
        let (x, y) = world_px(view.lat, view.lon, level);
        let (width, height) = view.extent();
        let half_w = width / scale / 2.0 + CLUSTER_RADIUS_PX;
        let half_h = height / scale / 2.0 + CLUSTER_RADIUS_PX;
        let window = Self {
            world_w,
            centre_x: x,
            half_w,
            min_y: y - half_h,
            max_y: y + half_h,
        };
        (level, window)
    }

    pub fn contains(&self, x: f64, y: f64) -> bool {
        if !(self.min_y..=self.max_y).contains(&y) {
            return false;
        }
        if self.half_w * 2.0 >= self.world_w {
            return true;
        }
        let dx =
            (x - self.centre_x + self.world_w / 2.0).rem_euclid(self.world_w) - self.world_w / 2.0;
        dx.abs() <= self.half_w
    }
}

/// Indices of pre-projected markers on screen, counting copies of the world to either side.
pub fn markers_in_view_projected(projected: &ProjectedMarkers, view: &View) -> Vec<usize> {
    let size = world_size(view.web_zoom());
    let (centre_x, centre_y) = (lon_fraction(view.lon) * size, lat_fraction(view.lat) * size);
    let (width, height) = view.extent();
    projected
        .unit
        .iter()
        .enumerate()
        .filter(|&(_, &(ux, uy))| {
            let dx = (ux * size - centre_x + size / 2.0).rem_euclid(size) - size / 2.0;
            let dy = uy * size - centre_y;
            dx.abs() <= width / 2.0 && dy.abs() <= height / 2.0
        })
        .map(|(index, _)| index)
        .collect()
}

#[cfg(test)]
pub fn markers_in_view(markers: &[MapMarker], view: &View) -> Vec<usize> {
    let projected = ProjectedMarkers::new(Arc::new(markers.to_vec()));
    markers_in_view_projected(&projected, view)
}

/// Lowest libshumate zoom at which the world is at least `height` pixels tall for `tile_size`.
pub fn min_zoom_for(height: f64, tile_size: f64) -> f64 {
    let tile = if tile_size > 0.0 {
        tile_size
    } else {
        WEB_TILE_PX
    };
    (height / tile).log2().max(0.0)
}

/// `lat` moved just enough that a `height`-pixel view at `zoom` (`tile_size`) stays inside the world.
pub fn clamp_centre_lat(lat: f64, zoom: f64, tile_size: f64, height: f64) -> f64 {
    let tile = if tile_size > 0.0 {
        tile_size
    } else {
        WEB_TILE_PX
    };
    let size = tile * 2f64.powf(zoom);
    let half = (height / 2.0).min(size / 2.0);
    let y = (lat_fraction(lat) * size).clamp(half, size - half);
    latitude_at(y / size)
}

/// Most common city among `members`, else the most common country.
pub fn area_label(markers: &[MapMarker], members: &[usize]) -> Option<String> {
    let names = |pick: fn(&MapMarker) -> Option<&str>| {
        most_common(members.iter().filter_map(|&i| pick(&markers[i])))
    };
    names(|m| m.city.as_deref()).or_else(|| names(|m| m.country.as_deref()))
}

fn most_common<'a>(names: impl Iterator<Item = &'a str>) -> Option<String> {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for name in names.map(str::trim).filter(|name| !name.is_empty()) {
        *counts.entry(name).or_default() += 1;
    }
    counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(name, _)| name.to_string())
}

/// Smallest longitude arc `(centre_lon, span_degrees)` covering all longitudes, wrapping ±180°.
fn shortest_lon_arc(markers: &[MapMarker]) -> (f64, f64) {
    let mut lons: Vec<f64> = markers.iter().map(|m| m.lon).collect();
    lons.sort_by(f64::total_cmp);
    let mut best_gap = (lons[0] + 360.0) - lons[lons.len() - 1];
    let mut west = lons[0];
    for pair in lons.windows(2) {
        let gap = pair[1] - pair[0];
        if gap > best_gap {
            best_gap = gap;
            west = pair[1];
        }
    }
    let span = (360.0 - best_gap).max(0.0);
    let centre = (west + span / 2.0 + 180.0).rem_euclid(360.0) - 180.0;
    (centre, span)
}

/// Centre latitude, longitude, and libshumate zoom fitting `markers` in `width` × `height`.
pub fn fit_for_tile(
    markers: &[MapMarker],
    width: f64,
    height: f64,
    tile_size: f64,
) -> Option<(f64, f64, f64)> {
    let first = markers.first()?;
    let (mut south, mut north) = (first.lat, first.lat);
    for marker in markers {
        south = south.min(marker.lat);
        north = north.max(marker.lat);
    }
    let (centre_lon, lon_span) = shortest_lon_arc(markers);
    let px_w = (lon_span / 360.0) * WEB_TILE_PX;
    let (_, top) = world_px(north, 0.0, 0);
    let (_, bottom) = world_px(south, 0.0, 0);
    let fits = (width / px_w.max(1e-9)).min(height / (bottom - top).max(1e-9));
    let tile = if tile_size > 0.0 {
        tile_size
    } else {
        WEB_TILE_PX
    };
    let shift = (tile / WEB_TILE_PX).log2();
    let max_zoom = (FIT_MAX_ZOOM - shift).max(1.0);
    let min_zoom = min_zoom_for(height, tile).min(max_zoom);
    let zoom = (fits.log2() - FIT_PADDING_ZOOM - shift).clamp(min_zoom, max_zoom);
    Some(((south + north) / 2.0, centre_lon, zoom))
}

/// Fit a subset of marker indices in `width` × `height` for `tile_size`.
pub fn fit_members(
    markers: &[MapMarker],
    members: &[usize],
    width: f64,
    height: f64,
    tile_size: f64,
) -> Option<(f64, f64, f64)> {
    let subset: Vec<MapMarker> = members
        .iter()
        .filter_map(|&i| markers.get(i).cloned())
        .collect();
    fit_for_tile(&subset, width, height, tile_size)
}

#[cfg(test)]
pub fn fit(markers: &[MapMarker], width: f64, height: f64) -> Option<(f64, f64, f64)> {
    fit_for_tile(markers, width, height, WEB_TILE_PX)
}

/// Keep the cache to a few zoom levels, dropping those farthest from `level` first.
pub fn evict_far_levels(cache: &mut HashMap<u32, Arc<Vec<Cluster>>>, level: u32) {
    while cache.len() >= CACHED_LEVELS {
        let Some(farthest) = cache.keys().copied().max_by_key(|l| l.abs_diff(level)) else {
            break;
        };
        cache.remove(&farthest);
    }
}

#[cfg(test)]
mod tests;
