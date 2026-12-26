//! Pure model queries, asset construction, deduplication, and text formatting for staging view.

use crate::i18n::{fill, plural_n};
use gettextrs::{gettext, ngettext};
use std::collections::HashSet;
use std::path::PathBuf;

use gtk::prelude::*;

use crate::config::FixedLocation;
use crate::library::asset_model::LibraryAssetModel;
use crate::library::asset_object::AssetObject;
use crate::media_kinds;

pub(super) fn build_staging_assets(files: &[PathBuf]) -> Vec<AssetObject> {
    files
        .iter()
        .filter(|path| media_kinds::is_supported_path(path))
        .filter_map(|path| {
            let filename = path.file_name()?.to_string_lossy().to_string();
            let mime = media_kinds::mime_for_path(path);
            let asset_type = match media_kinds::asset_kind(mime) {
                media_kinds::AssetKind::Image => "IMAGE",
                media_kinds::AssetKind::Video => "VIDEO",
            };
            let id = format!("local::{}", path.display());
            let meta = std::fs::metadata(path).ok();
            let mtime_str = meta
                .as_ref()
                .and_then(|m| m.modified().ok())
                .map(systemtime_to_iso)
                .unwrap_or_default();
            let obj = AssetObject::new_local(
                &id,
                &filename,
                mime,
                &mtime_str,
                asset_type,
                &path.to_string_lossy(),
            );
            if let Some(meta) = meta {
                obj.set_file_size(meta.len());
            }
            Some(obj)
        })
        .collect()
}

pub(super) fn partition_incoming(
    paths: Vec<PathBuf>,
    existing: &HashSet<String>,
) -> (Vec<PathBuf>, usize, usize) {
    let mut accepted = Vec::new();
    let mut seen = existing.clone();
    let (mut unsupported, mut duplicates) = (0usize, 0usize);
    for path in paths {
        if !media_kinds::is_supported_path(&path) {
            unsupported += 1;
            continue;
        }
        let key = path.to_string_lossy().to_string();
        if !seen.insert(key) {
            duplicates += 1;
            continue;
        }
        accepted.push(path);
    }
    (accepted, unsupported, duplicates)
}

pub(super) fn existing_local_paths(model: &LibraryAssetModel) -> HashSet<String> {
    (0..model.n_items())
        .filter_map(|i| model.item(i).and_downcast::<AssetObject>())
        .map(|obj| obj.local_path())
        .filter(|p| !p.is_empty())
        .collect()
}

pub(super) fn count_selected(sel: &gtk::MultiSelection) -> u32 {
    sel.selection().size() as u32
}

pub(super) fn selected_ids(sel: &gtk::MultiSelection) -> Vec<String> {
    (0..sel.n_items())
        .filter(|&i| sel.is_selected(i))
        .filter_map(|i| sel.item(i).and_downcast::<AssetObject>())
        .map(|obj| obj.id())
        .collect()
}

pub(super) fn active_upload_targets(sel: &gtk::MultiSelection) -> Vec<(String, PathBuf)> {
    let any_selected = count_selected(sel) > 0;
    (0..sel.n_items())
        .filter(|&i| !any_selected || sel.is_selected(i))
        .filter_map(|i| sel.item(i).and_downcast::<AssetObject>())
        .filter_map(|obj| {
            let lp = obj.local_path();
            (!lp.is_empty()).then(|| (obj.id(), PathBuf::from(lp)))
        })
        .collect()
}

pub(super) fn sum_bytes(model: &LibraryAssetModel, selection: Option<&gtk::MultiSelection>) -> u64 {
    (0..model.n_items())
        .filter(|&i| selection.is_none_or(|sel| sel.is_selected(i)))
        .filter_map(|i| model.item(i).and_downcast::<AssetObject>())
        .map(|obj| obj.file_size())
        .sum()
}

pub(super) fn header_subtitle(selected: u32, total: u32, bytes: u64) -> String {
    if total == 0 {
        return gettext("No files staged");
    }
    let count_part = if selected == 0 {
        fill(
            ngettext("{n} file", "{n} files", plural_n(total)),
            &[("n", &total.to_string())],
        )
    } else {
        fill(
            gettext("{selected} of {n} selected"),
            &[
                ("selected", &selected.to_string()),
                ("n", &total.to_string()),
            ],
        )
    };
    if bytes > 0 {
        let size = glib::format_size(bytes);
        format!("{count_part} · {size}")
    } else {
        count_part
    }
}

pub(super) fn upload_button_label(selected: u32, total: u32, uploading: bool) -> String {
    if uploading {
        return gettext("Queuing…");
    }
    if selected > 0 {
        fill(
            ngettext(
                "Upload {n} Selected",
                "Upload {n} Selected",
                plural_n(selected),
            ),
            &[("n", &selected.to_string())],
        )
    } else if total > 0 {
        fill(
            ngettext("Upload {n} File", "Upload {n} Files", plural_n(total)),
            &[("n", &total.to_string())],
        )
    } else {
        gettext("Upload")
    }
}

pub(super) fn compact_location(loc: &FixedLocation) -> String {
    if let Some(label) = loc
        .label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        label.to_string()
    } else {
        format!("{:.4}, {:.4}", loc.latitude, loc.longitude)
    }
}

pub(super) fn done_description(queued: usize, skipped: usize, album: Option<&str>) -> String {
    let base = match album {
        Some(name) => fill(
            ngettext(
                "{n} file queued for upload to “{album}”. Progress is visible in the queue inspector.",
                "{n} files queued for upload to “{album}”. Progress is visible in the queue inspector.",
                plural_n(queued),
            ),
            &[("n", &queued.to_string()), ("album", name)],
        ),
        None => fill(
            ngettext(
                "{n} file queued for upload to your library. Progress is visible in the queue inspector.",
                "{n} files queued for upload to your library. Progress is visible in the queue inspector.",
                plural_n(queued),
            ),
            &[("n", &queued.to_string())],
        ),
    };
    if skipped > 0 {
        let note = fill(
            ngettext(
                "{skipped} file skipped.",
                "{skipped} files skipped.",
                plural_n(skipped),
            ),
            &[("skipped", &skipped.to_string())],
        );
        format!("{base}\n{note}")
    } else {
        base
    }
}

pub(super) fn upload_toast_text(queued: usize, skipped: usize, album: Option<&str>) -> String {
    if queued == 0 {
        return gettext("Could not queue selected files for upload");
    }
    match (album, skipped) {
        (Some(name), 0) => fill(
            ngettext(
                "Queued {n} file for “{album}”",
                "Queued {n} files for “{album}”",
                plural_n(queued),
            ),
            &[("n", &queued.to_string()), ("album", name)],
        ),
        (None, 0) => fill(
            ngettext(
                "Queued {n} file for upload",
                "Queued {n} files for upload",
                plural_n(queued),
            ),
            &[("n", &queued.to_string())],
        ),
        (_, skipped) => fill(
            ngettext(
                "Queued {n} file ({skipped} skipped)",
                "Queued {n} files ({skipped} skipped)",
                plural_n(queued),
            ),
            &[
                ("n", &queued.to_string()),
                ("skipped", &skipped.to_string()),
            ],
        ),
    }
}

fn systemtime_to_iso(t: std::time::SystemTime) -> String {
    use chrono::{DateTime, Local};
    let dt: DateTime<Local> = t.into();
    dt.to_rfc3339()
}
