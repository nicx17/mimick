//! Restore a `MetadataSearchFilters` snapshot back into `SearchViewParts` widgets.

use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::api_client::{MetadataSearchFilters, SortOrder};

use super::{ASSET_TYPES, SearchViewParts, VISIBILITIES, clear_filter_rows, refresh_filter_count};

/// Populate all filter widgets in `view` to match `filters` and update the active filter badge.
pub fn apply_filters(view: &SearchViewParts, filters: &MetadataSearchFilters) {
    clear_filter_rows(view);
    apply_text_and_dates(view, filters);
    apply_flags_and_combos(view, filters);
    apply_location_camera_and_picks(view, filters);
    refresh_filter_count(view);
}

fn apply_text_and_dates(view: &SearchViewParts, f: &MetadataSearchFilters) {
    let w = &view.filters;
    w.filename_row
        .set_text(f.original_file_name.as_deref().unwrap_or(""));
    w.description_row
        .set_text(f.description.as_deref().unwrap_or(""));
    if w.ocr_row.is_visible() {
        w.ocr_row.set_text(f.ocr.as_deref().unwrap_or(""));
    }
    w.taken_after_row
        .set_text(display_iso_date(f.taken_after.as_deref()));
    w.taken_before_row
        .set_text(display_iso_date(f.taken_before.as_deref()));
    w.created_after_row
        .set_text(display_iso_date(f.created_after.as_deref()));
    w.created_before_row
        .set_text(display_iso_date(f.created_before.as_deref()));
}

fn apply_flags_and_combos(view: &SearchViewParts, f: &MetadataSearchFilters) {
    let w = &view.filters;
    w.type_row
        .set_selected(choice_index(&ASSET_TYPES, f.asset_type.as_deref()));
    w.visibility_row
        .set_selected(choice_index(&VISIBILITIES, f.visibility.as_deref()));
    w.favorite_row.set_active(f.is_favorite == Some(true));
    w.motion_row.set_active(f.is_motion == Some(true));
    w.not_in_album_row
        .set_active(f.is_not_in_album == Some(true));
    w.with_deleted_row.set_active(f.with_deleted == Some(true));
    w.offline_row.set_active(f.is_offline == Some(true));
    w.encoded_row.set_active(f.is_encoded == Some(true));
    if w.rating_row.is_visible() {
        w.rating_row
            .set_selected(f.rating.filter(|r| (1..=5).contains(r)).unwrap_or(0));
    }
    w.order_row.set_selected(order_index(f.order));
}

fn apply_location_camera_and_picks(view: &SearchViewParts, f: &MetadataSearchFilters) {
    let w = &view.filters;
    w.camera.make.select_or_insert(f.make.as_deref());
    w.camera.model.select_or_insert(f.model.as_deref());
    w.camera.lens.select_or_insert(f.lens_model.as_deref());
    w.place.country.select_or_insert(f.country.as_deref());
    w.place.state.select_or_insert(f.state.as_deref());
    w.place.city.select_or_insert(f.city.as_deref());
    if w.picks.people.row.is_visible() {
        w.picks.people.choose_many(f.person_ids.as_deref());
    }
    if w.picks.tags.row.is_visible() {
        w.picks.tags.choose_many(f.tag_ids.as_deref());
    }
    w.picks.albums.choose_many(f.album_ids.as_deref());
}

fn choice_index(values: &[Option<&str>], target: Option<&str>) -> u32 {
    let Some(target) = target else {
        return 0;
    };
    values
        .iter()
        .position(|v| v.is_some_and(|s| s.eq_ignore_ascii_case(target)))
        .map_or(0, |idx| idx as u32)
}

fn order_index(order: Option<SortOrder>) -> u32 {
    match order {
        Some(SortOrder::Desc) => 1,
        Some(SortOrder::Asc) => 2,
        None => 0,
    }
}

fn display_iso_date(raw: Option<&str>) -> &str {
    let Some(raw) = raw else {
        return "";
    };
    raw.strip_suffix("T00:00:00.000Z").unwrap_or(raw)
}

#[cfg(test)]
mod tests {
    use super::{choice_index, display_iso_date, order_index};
    use crate::api_client::SortOrder;
    use crate::library::search_view::{ASSET_TYPES, VISIBILITIES};

    #[test]
    fn choice_and_order_indices_round_trip() {
        assert_eq!(choice_index(&ASSET_TYPES, None), 0);
        assert_eq!(choice_index(&ASSET_TYPES, Some("IMAGE")), 1);
        assert_eq!(choice_index(&ASSET_TYPES, Some("video")), 2);
        assert_eq!(choice_index(&VISIBILITIES, Some("archive")), 2);
        assert_eq!(order_index(Some(SortOrder::Desc)), 1);
        assert_eq!(order_index(Some(SortOrder::Asc)), 2);
        assert_eq!(
            display_iso_date(Some("2025-05-01T00:00:00.000Z")),
            "2025-05-01"
        );
    }
}
