//! Detect and stack matching RAW+JPEG pairs in the currently loaded album or view.

use crate::i18n::{fill, plural_n};
use gettextrs::{gettext, ngettext};
use std::collections::HashMap;
use std::rc::Rc;

use chrono::DateTime;

use crate::api_client::LibraryAsset;
use crate::library::LibraryWindowUi;
use crate::library::context_menu::show_error_toast;
use crate::library::dialogs::confirm;

const RAW_EXTS: &[&str] = &[
    "arw", "cr2", "cr3", "dng", "nef", "nrw", "orf", "pef", "raf", "rw2", "srw",
];
const PHOTO_EXTS: &[&str] = &["jpg", "jpeg", "heic", "heif", "png", "webp"];
const MAX_PAIR_GAP_SECS: i64 = 10;

/// Find unstacked owned RAW+JPEG pairs sharing a lowercase filename stem within 10s.
/// Returns groups ordered with the processed photo first so it becomes the stack cover.
pub(super) fn find_raw_jpeg_pairs(assets: &[LibraryAsset], owner_id: &str) -> Vec<Vec<String>> {
    let mut by_stem: HashMap<String, Vec<&LibraryAsset>> = HashMap::new();
    for asset in assets {
        if asset.stack.is_some()
            || !asset.asset_type.eq_ignore_ascii_case("IMAGE")
            || (!owner_id.is_empty() && asset.owner_id != owner_id)
        {
            continue;
        }
        let Some((stem, ext)) = split_stem_ext(&asset.filename) else {
            continue;
        };
        if RAW_EXTS.contains(&ext.as_str()) || PHOTO_EXTS.contains(&ext.as_str()) {
            by_stem.entry(stem).or_default().push(asset);
        }
    }
    let mut pairs = Vec::new();
    for mut group in by_stem.into_values() {
        if group.len() < 2 {
            continue;
        }
        let has_raw = group.iter().any(|a| is_raw(&a.filename));
        let has_photo = group.iter().any(|a| !is_raw(&a.filename));
        if !has_raw || !has_photo || !within_gap(&group) {
            continue;
        }
        group.sort_by_key(|a| (is_raw(&a.filename), a.filename.to_lowercase()));
        pairs.push(group.into_iter().map(|a| a.id.clone()).collect());
    }
    pairs
}

fn split_stem_ext(filename: &str) -> Option<(String, String)> {
    let (stem, ext) = filename.rsplit_once('.')?;
    let stem = stem.trim().to_ascii_lowercase();
    let ext = ext.trim().to_ascii_lowercase();
    (!stem.is_empty() && !ext.is_empty()).then_some((stem, ext))
}

fn is_raw(filename: &str) -> bool {
    split_stem_ext(filename).is_some_and(|(_, ext)| RAW_EXTS.contains(&ext.as_str()))
}

fn within_gap(group: &[&LibraryAsset]) -> bool {
    let times: Vec<i64> = group
        .iter()
        .filter_map(|a| DateTime::parse_from_rfc3339(&a.created_at).ok())
        .map(|dt| dt.timestamp())
        .collect();
    if times.len() != group.len() {
        return false;
    }
    let (Some(min), Some(max)) = (times.iter().min(), times.iter().max()) else {
        return false;
    };
    (max - min).abs() <= MAX_PAIR_GAP_SECS
}

/// Prompt the user with detected RAW+JPEG pairs in the loaded assets, then stack them.
pub(super) fn prompt_stack_pairs(ui: &Rc<LibraryWindowUi>) {
    let assets = ui.ctx.library_state.lock().assets.clone();
    let owner = ui.ctx.current_user_id.lock().clone().unwrap_or_default();
    let pairs = find_raw_jpeg_pairs(&assets, &owner);
    if pairs.is_empty() {
        ui.toasts.add_toast(libadwaita::Toast::new(&gettext(
            "No unstacked RAW+JPEG pairs found",
        )));
        return;
    }
    let count = pairs.len();
    let heading = fill(
        ngettext(
            "Stack {n} RAW+JPEG pair?",
            "Stack {n} RAW+JPEG pairs?",
            plural_n(count),
        ),
        &[("n", &count.to_string())],
    );
    let ui_run = ui.clone();
    confirm(
        ui,
        &heading,
        &gettext("Each JPEG becomes the cover of its pair."),
        &gettext("Stack"),
        move || run_stack_pairs(ui_run.clone(), pairs.clone()),
    );
}

fn run_stack_pairs(ui: Rc<LibraryWindowUi>, pairs: Vec<Vec<String>>) {
    glib::MainContext::default().spawn_local(async move {
        let mut stacked = 0usize;
        for ids in &pairs {
            match ui.ctx.api_client.create_stack(ids).await {
                Ok(_) => stacked += 1,
                Err(err) => {
                    show_error_toast(&ui, &gettext("Couldn't stack pair"), &err);
                    break;
                }
            }
        }
        if stacked > 0 {
            let msg = fill(
                ngettext("Stacked {n} pair", "Stacked {n} pairs", plural_n(stacked)),
                &[("n", &stacked.to_string())],
            );
            ui.toasts.add_toast(libadwaita::Toast::new(&msg));
            crate::library::refresh_library_after_mutation(ui, true);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(id: &str, name: &str, created: &str, owner: &str) -> LibraryAsset {
        LibraryAsset {
            id: id.into(),
            filename: name.into(),
            mime_type: "image/jpeg".into(),
            created_at: created.into(),
            asset_type: "IMAGE".into(),
            thumbhash: None,
            width: None,
            height: None,
            checksum: None,
            exif_info: None,
            is_favorite: false,
            visibility: "timeline".into(),
            is_edited: false,
            is_offline: false,
            owner_id: owner.into(),
            local_date_time: None,
            live_photo_video_id: None,
            stack: None,
        }
    }

    #[test]
    fn pairs_raw_and_jpeg_with_jpeg_first() {
        let assets = vec![
            asset("r1", "IMG_0001.CR3", "2026-05-01T10:00:00Z", "me"),
            asset("j1", "IMG_0001.JPG", "2026-05-01T10:00:02Z", "me"),
            asset("r2", "IMG_0002.ARW", "2026-05-01T10:00:00Z", "me"),
            asset("j2", "IMG_0002.JPG", "2026-05-01T12:00:00Z", "me"),
        ];
        let pairs = find_raw_jpeg_pairs(&assets, "me");
        assert_eq!(pairs, vec![vec!["j1".to_string(), "r1".to_string()]]);
    }
}
