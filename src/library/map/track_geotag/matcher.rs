//! Timestamp alignment, timezone re-interpretation, and linear/nearest track interpolation.

use chrono::{DateTime, NaiveDateTime};

use crate::library::asset_edit::DATE_FORMAT;
use crate::library::time_zones;

use super::super::coords::GeoPoint;
use super::parser::{ParsedTrack, TrackPoint, parse_timestamp_str};

/// Candidate photo fed into the track matcher.
#[derive(Debug, Clone)]
pub struct CandidatePhoto {
    pub id: String,
    pub filename: String,
    /// Immich's UTC instant (`fileCreatedAt`).
    pub created_at: String,
    /// Immich's wall-clock capture string (`localDateTime`), if available.
    pub local_date_time: String,
    /// Existing GPS coordinates when already geotagged on the server.
    pub existing_location: Option<GeoPoint>,
}

/// User-adjustable matching parameters in the Track Geotagging dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchOptions {
    /// `None` = use `created_at` UTC instant directly; `Some(iana_zone)` = interpret wall-clock
    /// capture time (`local_date_time`) in `iana_zone`.
    pub camera_zone: Option<String>,
    /// Additional camera clock correction in seconds (`+` shifts photo instant forward).
    pub clock_offset_secs: i64,
    /// Maximum allowed gap (in seconds) between two bracketing track points for interpolation.
    pub max_gap_secs: i64,
    /// Maximum distance (in seconds) outside a track segment's start/end to snap to endpoint.
    pub endpoint_margin_secs: i64,
    /// When true, photos with `existing_location.is_some()` are skipped.
    pub skip_existing: bool,
}

impl Default for MatchOptions {
    fn default() -> Self {
        Self {
            camera_zone: None,
            clock_offset_secs: 0,
            max_gap_secs: 3600,
            endpoint_margin_secs: 300,
            skip_existing: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchKind {
    /// Exact timestamp hit or linearly interpolated between two bracketing track points.
    Interpolated,
    /// Snapped to the nearest track endpoint within `endpoint_margin_secs`.
    NearestEndpoint,
}

#[derive(Debug, Clone)]
pub struct MatchedPhoto {
    pub id: String,
    pub filename: String,
    pub effective_ms: i64,
    pub point: GeoPoint,
    /// Distance in seconds to the closest recorded track point.
    pub delta_secs: i64,
    pub kind: MatchKind,
}

#[derive(Debug, Clone, Default)]
pub struct MatchReport {
    pub matched: Vec<MatchedPhoto>,
    pub skipped_existing: usize,
    pub unmatched_time: usize,
    pub invalid_timestamp: usize,
}

pub fn match_photos(
    track: &ParsedTrack,
    candidates: &[CandidatePhoto],
    options: &MatchOptions,
) -> MatchReport {
    let mut report = MatchReport::default();
    for photo in candidates {
        if options.skip_existing && photo.existing_location.is_some() {
            report.skipped_existing += 1;
            continue;
        }
        let Some(base_ms) = resolve_photo_instant_ms(photo, options.camera_zone.as_deref()) else {
            report.invalid_timestamp += 1;
            continue;
        };
        let effective_ms = base_ms.saturating_add(options.clock_offset_secs.saturating_mul(1000));
        match locate_at_instant(track, effective_ms, options) {
            Some((point, delta_secs, kind)) => report.matched.push(MatchedPhoto {
                id: photo.id.clone(),
                filename: photo.filename.clone(),
                effective_ms,
                point,
                delta_secs,
                kind,
            }),
            None => report.unmatched_time += 1,
        }
    }
    report
}

fn resolve_photo_instant_ms(photo: &CandidatePhoto, camera_zone: Option<&str>) -> Option<i64> {
    if let Some(zone) = camera_zone
        && let Some(wall) = extract_wall_clock(&photo.local_date_time)
            .or_else(|| extract_wall_clock(&photo.created_at))
        && let Some(rfc) = time_zones::zoned_rfc3339(&wall, zone)
        && let Ok(dt) = DateTime::parse_from_rfc3339(&rfc)
    {
        return Some(dt.timestamp_millis());
    }
    parse_timestamp_str(&photo.created_at).or_else(|| parse_timestamp_str(&photo.local_date_time))
}

/// Format an ISO/RFC3339 string's local wall-clock digits as `"YYYY-MM-DD HH:MM:SS"` without
/// shifting to UTC, so an erroneously tagged camera clock can be re-anchored in `camera_zone`.
fn extract_wall_clock(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.len() < 19 {
        return None;
    }
    let normalized = format!("{} {}", &s[..10], &s[11..19]);
    NaiveDateTime::parse_from_str(&normalized, DATE_FORMAT)
        .ok()
        .map(|dt| dt.format(DATE_FORMAT).to_string())
}

fn locate_at_instant(
    track: &ParsedTrack,
    target_ms: i64,
    options: &MatchOptions,
) -> Option<(GeoPoint, i64, MatchKind)> {
    let max_gap_ms = options.max_gap_secs.max(0).saturating_mul(1000);
    let margin_ms = options.endpoint_margin_secs.max(0).saturating_mul(1000);

    let mut best_interp: Option<(GeoPoint, i64)> = None;
    let mut best_endpoint: Option<(GeoPoint, i64)> = None;

    for seg in &track.timed_segments {
        if let Some((pt, delta_ms)) = interpolate_in_segment(seg, target_ms, max_gap_ms)
            && best_interp.is_none_or(|(_, prev)| delta_ms < prev)
        {
            best_interp = Some((pt, delta_ms));
        } else if let Some((pt, delta_ms)) = snap_segment_endpoint(seg, target_ms, margin_ms)
            && best_endpoint.is_none_or(|(_, prev)| delta_ms < prev)
        {
            best_endpoint = Some((pt, delta_ms));
        }
    }

    if let Some((pt, delta_ms)) = best_interp {
        return Some((pt, (delta_ms + 500) / 1000, MatchKind::Interpolated));
    }
    best_endpoint.map(|(pt, delta_ms)| (pt, (delta_ms + 500) / 1000, MatchKind::NearestEndpoint))
}

fn interpolate_in_segment(
    seg: &[TrackPoint],
    target_ms: i64,
    max_gap_ms: i64,
) -> Option<(GeoPoint, i64)> {
    let first = seg.first()?;
    let last = seg.last()?;
    if target_ms < first.timestamp_ms || target_ms > last.timestamp_ms {
        return None;
    }
    let idx = seg.partition_point(|p| p.timestamp_ms < target_ms);
    if let Some(exact) = seg.get(idx)
        && exact.timestamp_ms == target_ms
    {
        return Some((exact.point, 0));
    }
    let before = seg.get(idx.checked_sub(1)?)?;
    let after = seg.get(idx)?;
    let span = after.timestamp_ms - before.timestamp_ms;
    if span > max_gap_ms {
        return None;
    }
    let t = if span <= 0 {
        0.0
    } else {
        (target_ms - before.timestamp_ms) as f64 / span as f64
    };
    let point = lerp_geopoint(before.point, after.point, t)?;
    let nearest_ms = (target_ms - before.timestamp_ms).min(after.timestamp_ms - target_ms);
    Some((point, nearest_ms))
}

fn snap_segment_endpoint(
    seg: &[TrackPoint],
    target_ms: i64,
    margin_ms: i64,
) -> Option<(GeoPoint, i64)> {
    if margin_ms <= 0 {
        return None;
    }
    let mut best: Option<(GeoPoint, i64)> = None;
    for pt in seg {
        let diff = (target_ms - pt.timestamp_ms).abs();
        if diff <= margin_ms && best.is_none_or(|(_, prev)| diff < prev) {
            best = Some((pt.point, diff));
        }
    }
    best
}

/// Linearly interpolate latitude and shortest-arc longitude across the antimeridian (`±180°`).
fn lerp_geopoint(a: GeoPoint, b: GeoPoint, t: f64) -> Option<GeoPoint> {
    let t = t.clamp(0.0, 1.0);
    let lat = a.lat + (b.lat - a.lat) * t;
    let mut dlon = b.lon - a.lon;
    if dlon > 180.0 {
        dlon -= 360.0;
    } else if dlon < -180.0 {
        dlon += 360.0;
    }
    let mut lon = a.lon + dlon * t;
    if lon > 180.0 {
        lon -= 360.0;
    } else if lon < -180.0 {
        lon += 360.0;
    }
    GeoPoint::new(lat, lon)
}
