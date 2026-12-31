use super::super::coords::GeoPoint;
use super::matcher::{CandidatePhoto, MatchKind, MatchOptions, match_photos};
use super::parser::parse_track_str;

const SAMPLE_GPX: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<gpx version="1.1" creator="MimickTest">
  <trk>
    <name>Morning Hike</name>
    <trkseg>
      <trkpt lat="38.7000" lon="-9.1400"><time>2025-06-15T10:00:00Z</time></trkpt>
      <trkpt lat="38.7100" lon="-9.1300"><time>2025-06-15T10:10:00Z</time></trkpt>
    </trkseg>
  </trk>
</gpx>"#;

#[test]
fn parses_gpx_and_interpolates_midpoint() {
    let track = parse_track_str(SAMPLE_GPX, "hike.gpx").unwrap();
    assert_eq!(track.name, "Morning Hike");
    assert_eq!(track.total_timed_points(), 2);

    let photos = vec![CandidatePhoto {
        id: "p1".into(),
        filename: "IMG_001.JPG".into(),
        created_at: "2025-06-15T10:05:00Z".into(),
        local_date_time: "2025-06-15T10:05:00Z".into(),
        existing_location: None,
    }];
    let report = match_photos(&track, &photos, &MatchOptions::default());
    assert_eq!(report.matched.len(), 1);
    let m = &report.matched[0];
    assert_eq!(m.kind, MatchKind::Interpolated);
    assert!((m.point.lat - 38.7050).abs() < 1e-5);
    assert!((m.point.lon - (-9.1350)).abs() < 1e-5);
    assert_eq!(m.delta_secs, 300);
}

#[test]
fn parses_geojson_coord_times_and_point_features() {
    let line_geojson = r#"{
        "type": "FeatureCollection",
        "name": "Cycle Ride",
        "features": [{
            "type": "Feature",
            "properties": {
                "coordTimes": ["2025-06-15T12:00:00Z", "2025-06-15T12:20:00Z"]
            },
            "geometry": {
                "type": "LineString",
                "coordinates": [[2.3500, 48.8500], [2.3700, 48.8700]]
            }
        }]
    }"#;
    let track = parse_track_str(line_geojson, "ride.geojson").unwrap();
    assert_eq!(track.name, "Cycle Ride");
    assert_eq!(track.total_timed_points(), 2);

    let pts_geojson = r#"{
        "type": "FeatureCollection",
        "features": [
            {"type": "Feature", "properties": {"timestamp": 1750000200}, "geometry": {"type": "Point", "coordinates": [10.0, 20.0]}},
            {"type": "Feature", "properties": {"timestamp": 1750000000}, "geometry": {"type": "Point", "coordinates": [10.0, 19.0]}}
        ]
    }"#;
    let pts = parse_track_str(pts_geojson, "points.json").unwrap();
    assert_eq!(pts.total_timed_points(), 2);
    assert_eq!(pts.timed_segments[0][0].point.lat, 19.0);
}

#[test]
fn camera_timezone_and_clock_offset_align_timestamps() {
    let track = parse_track_str(SAMPLE_GPX, "hike.gpx").unwrap();
    // Photo camera clock recorded 15:34:00 without GPS, stored as naive/UTC,
    // while actually taken in Asia/Kolkata (UTC+05:30) with camera 1 minute slow (-60s -> +60s fix).
    let photos = vec![CandidatePhoto {
        id: "p2".into(),
        filename: "DSC002.ARW".into(),
        created_at: "2025-06-15T15:34:00Z".into(),
        local_date_time: "2025-06-15T15:34:00.000Z".into(),
        existing_location: None,
    }];
    let opts = MatchOptions {
        camera_zone: Some("Asia/Kolkata".into()),
        clock_offset_secs: 60,
        ..MatchOptions::default()
    };
    let report = match_photos(&track, &photos, &opts);
    assert_eq!(report.matched.len(), 1);
    assert!((report.matched[0].point.lat - 38.7050).abs() < 1e-5);
}

#[test]
fn respects_skip_existing_max_gap_and_antimeridian() {
    let antimeridian_gpx = r#"<gpx version="1.1"><trk><trkseg>
      <trkpt lat="0.0" lon="179.9"><time>2025-06-15T00:00:00Z</time></trkpt>
      <trkpt lat="0.0" lon="-179.9"><time>2025-06-15T02:00:00Z</time></trkpt>
    </trkseg></trk></gpx>"#;
    let track = parse_track_str(antimeridian_gpx, "fiji.gpx").unwrap();
    let existing = GeoPoint::new(1.0, 2.0);
    let photos = vec![
        CandidatePhoto {
            id: "cross".into(),
            filename: "cross.jpg".into(),
            created_at: "2025-06-15T01:00:00Z".into(),
            local_date_time: "2025-06-15T01:00:00Z".into(),
            existing_location: None,
        },
        CandidatePhoto {
            id: "already".into(),
            filename: "already.jpg".into(),
            created_at: "2025-06-15T01:00:00Z".into(),
            local_date_time: "2025-06-15T01:00:00Z".into(),
            existing_location: existing,
        },
    ];

    let too_strict = MatchOptions {
        max_gap_secs: 1800,
        endpoint_margin_secs: 0,
        ..MatchOptions::default()
    };
    assert!(
        match_photos(&track, &photos, &too_strict)
            .matched
            .is_empty()
    );

    let wide_gap = MatchOptions {
        max_gap_secs: 7200,
        skip_existing: true,
        ..MatchOptions::default()
    };
    let report = match_photos(&track, &photos, &wide_gap);
    assert_eq!(report.matched.len(), 1);
    assert_eq!(report.skipped_existing, 1);
    assert!(report.matched[0].point.lon.abs() >= 179.99);
}
