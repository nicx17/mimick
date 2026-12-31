//! Interactive GPX / GeoJSON Track Geotagging dialog, preview controller, and batch uploader.

mod matcher;
mod parser;
mod widgets;

#[cfg(test)]
mod tests;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use chrono::DateTime;
use futures_util::stream::{self, StreamExt};
use gettextrs::{gettext, ngettext};
use gtk::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

use crate::i18n::{fill, plural_n};
use crate::library::LibraryWindowUi;
use crate::library::asset_object::AssetObject;
use crate::library::context_menu::show_alert_dialog;

use super::camera;
use super::coords::GeoPoint;
use matcher::{CandidatePhoto, MatchOptions, MatchReport, MatchedPhoto, match_photos};
use parser::{ParsedTrack, parse_track_file};
use widgets::{
    ENDPOINT_MARGINS_SECS, MAX_GAPS_SECS, TrackDialogWidgets, build_match_row, build_widgets,
    render_track_on_map,
};

const MAX_LISTED_ROWS: usize = 200;
const APPLY_CONCURRENCY: usize = 6;

struct TrackSession {
    ui: Rc<LibraryWindowUi>,
    widgets: TrackDialogWidgets,
    candidates: Vec<CandidatePhoto>,
    track: RefCell<Option<ParsedTrack>>,
    report: RefCell<MatchReport>,
    excluded_ids: RefCell<HashSet<String>>,
    rows: RefCell<Vec<adw::ActionRow>>,
    applying: Cell<bool>,
    on_applied: Rc<dyn Fn(Vec<String>)>,
}

/// Open the Track Geotagging dialog for the given owned grid assets.
pub fn present(
    ui: Rc<LibraryWindowUi>,
    items: Vec<AssetObject>,
    subtitle: String,
    on_applied: Rc<dyn Fn(Vec<String>)>,
) {
    let candidates = collect_candidates(&ui, &items);
    let has_existing = candidates.iter().any(|c| c.existing_location.is_some());
    let widgets = build_widgets(
        &subtitle,
        ui.ctx.api_client.clone(),
        ui.map.tiles.style(),
        ui.map.tiles.appearance(),
        has_existing,
    );
    let session = Rc::new(TrackSession {
        ui: ui.clone(),
        widgets,
        candidates,
        track: RefCell::new(None),
        report: RefCell::default(),
        excluded_ids: RefCell::default(),
        rows: RefCell::default(),
        applying: Cell::new(false),
        on_applied,
    });
    wire_session(&session);
    session.widgets.dialog.present(Some(&ui.window));
    // Prompt immediately for the track file so the flow is single-step from the menu/header.
    let s_pick = session.clone();
    glib::idle_add_local_once(move || open_track_picker(&s_pick));
}

fn collect_candidates(ui: &LibraryWindowUi, items: &[AssetObject]) -> Vec<CandidatePhoto> {
    let existing_by_id: HashMap<String, GeoPoint> = {
        let state = ui.ctx.library_state.lock();
        state
            .assets
            .iter()
            .filter_map(|a| {
                let exif = a.exif_info.as_ref()?;
                Some((
                    a.id.clone(),
                    GeoPoint::new(exif.latitude?, exif.longitude?)?,
                ))
            })
            .collect()
    };
    items
        .iter()
        .map(|item| {
            let id = item.id();
            CandidatePhoto {
                existing_location: existing_by_id.get(&id).copied(),
                id,
                filename: item.filename(),
                created_at: item.created_at(),
                local_date_time: item.local_date_time(),
            }
        })
        .collect()
}

fn wire_session(session: &Rc<TrackSession>) {
    let s = session.clone();
    session.widgets.track_row.connect_activated(move |_| {
        if !s.applying.get() {
            open_track_picker(&s);
        }
    });

    let recompute = {
        let weak = Rc::downgrade(session);
        move || {
            if let Some(s) = weak.upgrade() {
                recompute_matches(&s);
            }
        }
    };
    for combo in [
        &session.widgets.zone_row,
        &session.widgets.max_gap_row,
        &session.widgets.margin_row,
    ] {
        let r = recompute.clone();
        combo.connect_selected_notify(move |_| r());
    }
    for spin in [
        &session.widgets.offset_hours,
        &session.widgets.offset_mins,
        &session.widgets.offset_secs,
    ] {
        let r = recompute.clone();
        spin.connect_value_notify(move |_| r());
    }
    let r = recompute;
    session
        .widgets
        .skip_existing_row
        .connect_active_notify(move |_| r());

    let s_apply = session.clone();
    session.widgets.apply_btn.connect_clicked(move |_| {
        apply_geotags(&s_apply);
    });
}

fn open_track_picker(session: &Rc<TrackSession>) {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(&gettext("GPS Tracks (.gpx, .geojson, .json)")));
    for pat in ["*.gpx", "*.GPX", "*.geojson", "*.GeoJSON", "*.json"] {
        filter.add_pattern(pat);
    }
    let all = gtk::FileFilter::new();
    all.set_name(Some(&gettext("All Files")));
    all.add_pattern("*");
    let filters = gtk::gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    filters.append(&all);

    let dialog = gtk::FileDialog::builder()
        .title(gettext("Select GPX or GeoJSON Track"))
        .filters(&filters)
        .default_filter(&filter)
        .modal(true)
        .build();

    let s = session.clone();
    dialog.open(
        Some(&session.ui.window),
        gtk::gio::Cancellable::NONE,
        move |res| {
            let Ok(file) = res else {
                return;
            };
            let Some(path) = file.path() else {
                return;
            };
            load_track_path(&s, path);
        },
    );
}

fn load_track_path(session: &Rc<TrackSession>, path: std::path::PathBuf) {
    let s = session.clone();
    glib::MainContext::default().spawn_local(async move {
        let parsed = tokio::task::spawn_blocking(move || parse_track_file(&path))
            .await
            .map_err(|e| e.to_string())
            .and_then(std::convert::identity);
        match parsed {
            Ok(track) => {
                s.widgets.track_row.set_subtitle(&track_subtitle(&track));
                s.excluded_ids.borrow_mut().clear();
                *s.track.borrow_mut() = Some(track);
                recompute_matches(&s);
            }
            Err(err) => {
                show_alert_dialog(&s.ui, &gettext("Could Not Load Track"), &err);
            }
        }
    });
}

fn track_subtitle(track: &ParsedTrack) -> String {
    let pts = track.total_timed_points();
    let pts_text = fill(
        ngettext("{n} point", "{n} points", plural_n(pts)),
        &[("n", &pts.to_string())],
    );
    if let Some((start_ms, end_ms)) = track.time_bounds_ms()
        && let (Some(s), Some(e)) = (
            DateTime::from_timestamp_millis(start_ms),
            DateTime::from_timestamp_millis(end_ms),
        )
    {
        return format!(
            "{} · {} ({} – {})",
            track.name,
            pts_text,
            s.format("%Y-%m-%d %H:%M"),
            e.format("%H:%M UTC")
        );
    }
    format!("{} · {}", track.name, pts_text)
}

fn read_options(widgets: &TrackDialogWidgets) -> MatchOptions {
    let camera_zone = (widgets.zone_row.selected() as usize)
        .checked_sub(1)
        .and_then(|idx| widgets.zones.get(idx).cloned());
    let h = widgets.offset_hours.value() as i64;
    let m = widgets.offset_mins.value() as i64;
    let sec = widgets.offset_secs.value() as i64;
    let clock_offset_secs = h * 3600 + m * 60 + sec;
    let max_gap_secs = MAX_GAPS_SECS
        .get(widgets.max_gap_row.selected() as usize)
        .copied()
        .unwrap_or(3600);
    let endpoint_margin_secs = ENDPOINT_MARGINS_SECS
        .get(widgets.margin_row.selected() as usize)
        .copied()
        .unwrap_or(300);
    MatchOptions {
        camera_zone,
        clock_offset_secs,
        max_gap_secs,
        endpoint_margin_secs,
        skip_existing: widgets.skip_existing_row.is_active(),
    }
}

fn recompute_matches(session: &Rc<TrackSession>) {
    let Some(track) = session.track.borrow().clone() else {
        return;
    };
    let opts = read_options(&session.widgets);
    let report = match_photos(&track, &session.candidates, &opts);
    rebuild_match_list(session, &report);
    refresh_active_selection(session, &track, &report);
    *session.report.borrow_mut() = report;
}

fn rebuild_match_list(session: &Rc<TrackSession>, report: &MatchReport) {
    for old in session.rows.borrow_mut().drain(..) {
        session.widgets.matches_list.remove(&old);
    }
    session
        .widgets
        .matches_group
        .set_visible(!report.matched.is_empty());

    let weak_toggle = Rc::downgrade(session);
    let on_toggle: Rc<dyn Fn(String, bool)> = Rc::new(move |id, included| {
        if let Some(s) = weak_toggle.upgrade() {
            if included {
                s.excluded_ids.borrow_mut().remove(&id);
            } else {
                s.excluded_ids.borrow_mut().insert(id);
            }
            if let Some(track) = s.track.borrow().as_ref() {
                refresh_active_selection(&s, track, &s.report.borrow());
            }
        }
    });

    let weak_focus = Rc::downgrade(session);
    let on_focus: Rc<dyn Fn(GeoPoint)> = Rc::new(move |pt| {
        if let Some(s) = weak_focus.upgrade()
            && let (Some(vp), Some(inner)) = (s.widgets.map.viewport(), s.widgets.map.map())
        {
            vp.set_zoom_level(camera::source_zoom(&s.widgets.map, 15.0));
            inner.center_on(pt.lat, pt.lon);
        }
    });

    let excluded = session.excluded_ids.borrow();
    for item in report.matched.iter().take(MAX_LISTED_ROWS) {
        let included = !excluded.contains(&item.id);
        let row = build_match_row(item, included, on_toggle.clone(), on_focus.clone());
        session.widgets.matches_list.append(&row);
        session.rows.borrow_mut().push(row);
    }
}

fn refresh_active_selection(session: &TrackSession, track: &ParsedTrack, report: &MatchReport) {
    let excluded = session.excluded_ids.borrow();
    let active: Vec<&MatchedPhoto> = report
        .matched
        .iter()
        .filter(|m| !excluded.contains(&m.id))
        .collect();
    render_track_on_map(&session.widgets, track, &active);
    session.widgets.summary_label.set_label(&format_summary(
        report,
        active.len(),
        session.candidates.len(),
    ));
    session
        .widgets
        .apply_btn
        .set_sensitive(!active.is_empty() && !session.applying.get());
}

fn format_summary(report: &MatchReport, active_count: usize, total: usize) -> String {
    let mut parts = vec![fill(
        ngettext(
            "Matched {matched} of {total} photo",
            "Matched {matched} of {total} photos",
            plural_n(total),
        ),
        &[
            ("matched", &active_count.to_string()),
            ("total", &total.to_string()),
        ],
    )];
    if report.unmatched_time > 0 {
        parts.push(fill(
            gettext("{n} outside track time"),
            &[("n", &report.unmatched_time.to_string())],
        ));
    }
    if report.skipped_existing > 0 {
        parts.push(fill(
            gettext("{n} already geotagged"),
            &[("n", &report.skipped_existing.to_string())],
        ));
    }
    parts.join(" · ")
}

/// Group matched photos sharing identical coordinates (to 6 decimals) so consecutive stationary
/// shots apply in a single bulk `PATCH /api/assets` request.
fn group_coordinate_batches(items: &[MatchedPhoto]) -> Vec<(GeoPoint, Vec<String>)> {
    let mut batches: Vec<((i64, i64), GeoPoint, Vec<String>)> = Vec::new();
    for item in items {
        let key = (
            (item.point.lat * 1_000_000.0).round() as i64,
            (item.point.lon * 1_000_000.0).round() as i64,
        );
        if let Some((_, _, ids)) = batches.iter_mut().find(|(k, _, _)| *k == key) {
            ids.push(item.id.clone());
        } else {
            batches.push((key, item.point, vec![item.id.clone()]));
        }
    }
    batches.into_iter().map(|(_, pt, ids)| (pt, ids)).collect()
}

fn apply_geotags(session: &Rc<TrackSession>) {
    let to_apply: Vec<MatchedPhoto> = {
        let excluded = session.excluded_ids.borrow();
        session
            .report
            .borrow()
            .matched
            .iter()
            .filter(|m| !excluded.contains(&m.id))
            .cloned()
            .collect()
    };
    if to_apply.is_empty() || session.applying.replace(true) {
        return;
    }
    session.widgets.apply_btn.set_sensitive(false);
    session.widgets.progress.set_visible(true);
    session.widgets.progress.set_fraction(0.0);

    let batches = group_coordinate_batches(&to_apply);
    let s = session.clone();
    glib::MainContext::default().spawn_local(async move {
        let (applied_ids, first_err) = run_apply_batches(&s, batches).await;
        finish_apply(&s, applied_ids, first_err);
    });
}

async fn run_apply_batches(
    session: &TrackSession,
    batches: Vec<(GeoPoint, Vec<String>)>,
) -> (Vec<String>, Option<String>) {
    let total_batches = batches.len().max(1);
    let api = session.ui.ctx.api_client.clone();
    let mut applied_ids = Vec::new();
    let mut first_err: Option<String> = None;
    let mut done = 0usize;

    let mut stream = stream::iter(batches)
        .map(|(pt, ids)| {
            let api = api.clone();
            async move {
                (
                    ids.clone(),
                    api.set_assets_location(&ids, pt.lat, pt.lon).await,
                )
            }
        })
        .buffer_unordered(APPLY_CONCURRENCY);

    while let Some((ids, res)) = stream.next().await {
        done += 1;
        session
            .widgets
            .progress
            .set_fraction(done as f64 / total_batches as f64);
        match res {
            Ok(()) => applied_ids.extend(ids),
            Err(err) => {
                first_err.get_or_insert(err);
            }
        }
    }
    (applied_ids, first_err)
}

fn finish_apply(session: &TrackSession, applied_ids: Vec<String>, first_err: Option<String>) {
    session.applying.set(false);
    session.widgets.progress.set_visible(false);

    if !applied_ids.is_empty() {
        session.ui.map.populated.set(false);
        let msg = fill(
            ngettext(
                "Geotagged {n} photo from track",
                "Geotagged {n} photos from track",
                plural_n(applied_ids.len()),
            ),
            &[("n", &applied_ids.len().to_string())],
        );
        session.ui.toasts.add_toast(adw::Toast::new(&msg));
        let done_ids = applied_ids;
        if first_err.is_none() {
            session.widgets.dialog.close();
            (session.on_applied)(done_ids);
            return;
        }
        (session.on_applied)(done_ids);
    }

    if let Some(err) = first_err {
        session.widgets.apply_btn.set_sensitive(true);
        show_alert_dialog(
            &session.ui,
            &gettext("Could Not Geotag All Photos"),
            &fill(
                gettext("Immich rejected a location update: {err}"),
                &[("err", &err)],
            ),
        );
    }
}
