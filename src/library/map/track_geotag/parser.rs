//! GPX 1.0/1.1 and GeoJSON track parser extracting timestamped WGS84 polyline segments.

use std::path::Path;

use chrono::{DateTime, NaiveDateTime, Utc};
use gettextrs::gettext;

use super::super::coords::GeoPoint;

/// A single timestamped GPS fix along a recorded track.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackPoint {
    pub timestamp_ms: i64,
    pub point: GeoPoint,
}

/// Parsed track containing one or more polyline segments for rendering and sorted points for matching.
#[derive(Debug, Clone)]
pub struct ParsedTrack {
    pub name: String,
    /// Polyline segments as recorded (includes un-timestamped geometry points for full path display).
    pub polylines: Vec<Vec<GeoPoint>>,
    /// Timestamped track segments, each sorted by `timestamp_ms`.
    pub timed_segments: Vec<Vec<TrackPoint>>,
}

impl ParsedTrack {
    pub fn total_timed_points(&self) -> usize {
        self.timed_segments.iter().map(Vec::len).sum()
    }

    pub fn time_bounds_ms(&self) -> Option<(i64, i64)> {
        let mut min_t = i64::MAX;
        let mut max_t = i64::MIN;
        for seg in &self.timed_segments {
            if let (Some(first), Some(last)) = (seg.first(), seg.last()) {
                min_t = min_t.min(first.timestamp_ms);
                max_t = max_t.max(last.timestamp_ms);
            }
        }
        (min_t <= max_t).then_some((min_t, max_t))
    }

    pub fn all_geo_points(&self) -> Vec<GeoPoint> {
        self.polylines.iter().flatten().copied().collect()
    }
}

/// Auto-detect and parse a GPX or GeoJSON file from disk (bounded to 50 MB).
pub fn parse_track_file(path: &Path) -> Result<ParsedTrack, String> {
    const MAX_TRACK_BYTES: u64 = 50 * 1024 * 1024;
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > MAX_TRACK_BYTES {
        return Err(gettext("Track file exceeds the 50 MB size limit."));
    }
    let text = std::fs::read_to_string(path)
        .map_err(|_| gettext("Could not read the track file as UTF-8 text."))?;
    let fallback_name = path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or("track")
        .to_string();
    parse_track_str(&text, &fallback_name)
}

pub fn parse_track_str(text: &str, fallback_name: &str) -> Result<ParsedTrack, String> {
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    let parsed = if trimmed.starts_with('<') {
        parse_gpx(trimmed, fallback_name)?
    } else if trimmed.starts_with('{') || trimmed.starts_with('[') {
        parse_geojson(trimmed, fallback_name)?
    } else {
        return Err(gettext(
            "Unsupported track format. Select a GPX (.gpx) or GeoJSON (.geojson / .json) file.",
        ));
    };
    if parsed.total_timed_points() == 0 {
        return Err(gettext(
            "This track does not contain any GPS points with timestamps.",
        ));
    }
    Ok(parsed)
}

fn parse_gpx(xml: &str, fallback_name: &str) -> Result<ParsedTrack, String> {
    let doc = roxmltree::Document::parse(xml)
        .map_err(|_| gettext("Could not parse the GPX XML document."))?;
    let root = doc.root_element();
    if !root.tag_name().name().eq_ignore_ascii_case("gpx") {
        return Err(gettext("The XML file is not a GPX document."));
    }
    let track_name = find_gpx_name(root).unwrap_or_else(|| fallback_name.to_string());
    let mut polylines = Vec::new();
    let mut timed_segments = Vec::new();

    for node in root.descendants() {
        let tag = node.tag_name().name();
        if tag.eq_ignore_ascii_case("trkseg") || tag.eq_ignore_ascii_case("rte") {
            let pt_tag = if tag.eq_ignore_ascii_case("trkseg") {
                "trkpt"
            } else {
                "rtept"
            };
            collect_gpx_segment(node, pt_tag, &mut polylines, &mut timed_segments);
        }
    }

    if timed_segments.is_empty() {
        collect_gpx_segment(root, "wpt", &mut polylines, &mut timed_segments);
    }

    Ok(ParsedTrack {
        name: track_name,
        polylines,
        timed_segments,
    })
}

fn find_gpx_name(root: roxmltree::Node<'_, '_>) -> Option<String> {
    for node in root.descendants() {
        if node.tag_name().name().eq_ignore_ascii_case("name")
            && let Some(text) = node.text().map(str::trim).filter(|s| !s.is_empty())
        {
            return Some(text.to_string());
        }
    }
    None
}

fn collect_gpx_segment(
    parent: roxmltree::Node<'_, '_>,
    pt_tag: &str,
    polylines: &mut Vec<Vec<GeoPoint>>,
    timed_segments: &mut Vec<Vec<TrackPoint>>,
) {
    let mut poly = Vec::new();
    let mut timed = Vec::new();
    for pt in parent
        .children()
        .filter(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case(pt_tag))
    {
        let Some((geo, time_ms)) = parse_gpx_point(pt) else {
            continue;
        };
        poly.push(geo);
        if let Some(timestamp_ms) = time_ms {
            timed.push(TrackPoint {
                timestamp_ms,
                point: geo,
            });
        }
    }
    if !poly.is_empty() {
        polylines.push(poly);
    }
    finalize_timed_segment(timed, timed_segments);
}

fn parse_gpx_point(node: roxmltree::Node<'_, '_>) -> Option<(GeoPoint, Option<i64>)> {
    let lat: f64 = node.attribute("lat")?.trim().parse().ok()?;
    let lon: f64 = node.attribute("lon")?.trim().parse().ok()?;
    let geo = GeoPoint::new(lat, lon)?;
    let time_ms = node
        .children()
        .find(|c| c.is_element() && c.tag_name().name().eq_ignore_ascii_case("time"))
        .and_then(|c| c.text())
        .and_then(parse_timestamp_str);
    Some((geo, time_ms))
}

fn parse_geojson(json_text: &str, fallback_name: &str) -> Result<ParsedTrack, String> {
    let value: serde_json::Value = serde_json::from_str(json_text)
        .map_err(|_| gettext("Could not parse the GeoJSON file."))?;
    let mut polylines = Vec::new();
    let mut timed_segments = Vec::new();
    let mut loose_points = Vec::new();

    extract_geojson_node(
        &value,
        None,
        &mut polylines,
        &mut timed_segments,
        &mut loose_points,
    );

    if !loose_points.is_empty() {
        loose_points.sort_by_key(|p| p.timestamp_ms);
        polylines.push(loose_points.iter().map(|p| p.point).collect());
        finalize_timed_segment(loose_points, &mut timed_segments);
    }

    let name = value
        .get("name")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_name)
        .to_string();

    Ok(ParsedTrack {
        name,
        polylines,
        timed_segments,
    })
}

fn extract_geojson_node(
    node: &serde_json::Value,
    props: Option<&serde_json::Value>,
    polylines: &mut Vec<Vec<GeoPoint>>,
    timed_segments: &mut Vec<Vec<TrackPoint>>,
    loose_points: &mut Vec<TrackPoint>,
) {
    let kind = node
        .get("type")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    match kind {
        "FeatureCollection" => {
            if let Some(features) = node.get("features").and_then(serde_json::Value::as_array) {
                for feat in features {
                    extract_geojson_node(feat, None, polylines, timed_segments, loose_points);
                }
            }
        }
        "Feature" => {
            if let Some(geom) = node.get("geometry") {
                extract_geojson_node(
                    geom,
                    node.get("properties"),
                    polylines,
                    timed_segments,
                    loose_points,
                );
            }
        }
        "GeometryCollection" => {
            if let Some(geoms) = node.get("geometries").and_then(serde_json::Value::as_array) {
                for g in geoms {
                    extract_geojson_node(g, props, polylines, timed_segments, loose_points);
                }
            }
        }
        "LineString" => extract_linestring(node, props, polylines, timed_segments),
        "MultiLineString" => extract_multilinestring(node, props, polylines, timed_segments),
        "Point" => extract_point_feature(node, props, loose_points),
        _ => {}
    }
}

fn extract_linestring(
    geom: &serde_json::Value,
    props: Option<&serde_json::Value>,
    polylines: &mut Vec<Vec<GeoPoint>>,
    timed_segments: &mut Vec<Vec<TrackPoint>>,
) {
    let Some(coords) = geom
        .get("coordinates")
        .and_then(serde_json::Value::as_array)
    else {
        return;
    };
    let prop_times = props.and_then(extract_coord_times_flat);
    parse_coordinate_line(coords, prop_times.as_deref(), polylines, timed_segments);
}

fn extract_multilinestring(
    geom: &serde_json::Value,
    props: Option<&serde_json::Value>,
    polylines: &mut Vec<Vec<GeoPoint>>,
    timed_segments: &mut Vec<Vec<TrackPoint>>,
) {
    let Some(lines) = geom
        .get("coordinates")
        .and_then(serde_json::Value::as_array)
    else {
        return;
    };
    let nested_times = props.and_then(extract_coord_times_nested);
    for (idx, line) in lines.iter().enumerate() {
        if let Some(coords) = line.as_array() {
            let line_times = nested_times
                .as_ref()
                .and_then(|all| all.get(idx))
                .map(Vec::as_slice);
            parse_coordinate_line(coords, line_times, polylines, timed_segments);
        }
    }
}

fn parse_coordinate_line(
    coords: &[serde_json::Value],
    prop_times: Option<&[Option<i64>]>,
    polylines: &mut Vec<Vec<GeoPoint>>,
    timed_segments: &mut Vec<Vec<TrackPoint>>,
) {
    let mut poly = Vec::with_capacity(coords.len());
    let mut timed = Vec::new();
    for (idx, item) in coords.iter().enumerate() {
        let Some(arr) = item.as_array() else {
            continue;
        };
        let Some(geo) = parse_geojson_lon_lat(arr) else {
            continue;
        };
        poly.push(geo);
        let inline_time = arr.get(3).and_then(parse_timestamp_value);
        let prop_time = prop_times.and_then(|t| t.get(idx).copied().flatten());
        if let Some(timestamp_ms) = prop_time.or(inline_time) {
            timed.push(TrackPoint {
                timestamp_ms,
                point: geo,
            });
        }
    }
    if !poly.is_empty() {
        polylines.push(poly);
    }
    finalize_timed_segment(timed, timed_segments);
}

fn extract_point_feature(
    geom: &serde_json::Value,
    props: Option<&serde_json::Value>,
    loose_points: &mut Vec<TrackPoint>,
) {
    let Some(arr) = geom
        .get("coordinates")
        .and_then(serde_json::Value::as_array)
    else {
        return;
    };
    let Some(point) = parse_geojson_lon_lat(arr) else {
        return;
    };
    let prop_time = props.and_then(|p| {
        for key in [
            "time",
            "timestamp",
            "timestampMs",
            "date",
            "datetime",
            "when",
        ] {
            if let Some(val) = p.get(key).and_then(parse_timestamp_value) {
                return Some(val);
            }
        }
        None
    });
    if let Some(timestamp_ms) = prop_time.or_else(|| arr.get(3).and_then(parse_timestamp_value)) {
        loose_points.push(TrackPoint {
            timestamp_ms,
            point,
        });
    }
}

fn parse_geojson_lon_lat(arr: &[serde_json::Value]) -> Option<GeoPoint> {
    let lon = arr.first()?.as_f64()?;
    let lat = arr.get(1)?.as_f64()?;
    GeoPoint::new(lat, lon)
}

fn extract_coord_times_flat(props: &serde_json::Value) -> Option<Vec<Option<i64>>> {
    for key in ["coordTimes", "times", "timestamps"] {
        if let Some(arr) = props.get(key).and_then(serde_json::Value::as_array)
            && !arr.first().is_some_and(serde_json::Value::is_array)
        {
            return Some(arr.iter().map(parse_timestamp_value).collect());
        }
    }
    None
}

fn extract_coord_times_nested(props: &serde_json::Value) -> Option<Vec<Vec<Option<i64>>>> {
    for key in ["coordTimes", "times", "timestamps"] {
        if let Some(arr) = props.get(key).and_then(serde_json::Value::as_array)
            && arr.first().is_some_and(serde_json::Value::is_array)
        {
            return Some(
                arr.iter()
                    .map(|sub| {
                        sub.as_array()
                            .map(|s| s.iter().map(parse_timestamp_value).collect())
                            .unwrap_or_default()
                    })
                    .collect(),
            );
        }
    }
    None
}

fn finalize_timed_segment(mut timed: Vec<TrackPoint>, out: &mut Vec<Vec<TrackPoint>>) {
    if timed.is_empty() {
        return;
    }
    timed.sort_by_key(|p| p.timestamp_ms);
    out.push(timed);
}

pub fn parse_timestamp_value(val: &serde_json::Value) -> Option<i64> {
    if let Some(s) = val.as_str() {
        return parse_timestamp_str(s);
    }
    if let Some(n) = val.as_i64() {
        return Some(normalize_epoch(n));
    }
    val.as_f64()
        .filter(|f| f.is_finite())
        .map(normalize_epoch_f64)
}

pub fn parse_timestamp_str(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.timestamp_millis());
    }
    if let Ok(n) = s.parse::<i64>() {
        return Some(normalize_epoch(n));
    }
    for fmt in [
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y/%m/%d %H:%M:%S",
    ] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some(naive.and_utc().timestamp_millis());
        }
    }
    DateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S %z")
        .ok()
        .map(|dt| dt.with_timezone(&Utc).timestamp_millis())
}

/// Distinguish Unix seconds (`< 10^11`) from Unix milliseconds (`>= 10^11`).
fn normalize_epoch(n: i64) -> i64 {
    if n.abs() < 100_000_000_000 {
        n.saturating_mul(1000)
    } else {
        n
    }
}

fn normalize_epoch_f64(f: f64) -> i64 {
    if f.abs() < 100_000_000_000.0 {
        (f * 1000.0).round() as i64
    } else {
        f.round() as i64
    }
}
