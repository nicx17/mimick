//! Custom `gio::ListModel` backing the library grid.
//!
//! Replaces the previous `gio::ListStore`-of-`AssetObject` mirror. The model
//! owns a `Vec<AssetObject>` reconciled from `LibraryState.assets`.
//! `extend` is used for append-pagination (server-side date sort lets us emit
//! a precise `items_changed(prev_n, 0, added)` so the visible viewport doesn't
//! rebind); `reset` is used for source switches and client-side re-sorts.

use std::cell::RefCell;

use gtk::gio;
use gtk::gio::prelude::ListModelExt;
use gtk::glib;
use gtk::glib::prelude::{Cast, ObjectExt, StaticType};
use gtk::subclass::prelude::{ObjectImpl, ObjectSubclass, ObjectSubclassIsExt};

use crate::api_client::LibraryAsset;
use crate::app_context::AppContext;
use crate::library::asset_object::{AssetInit, AssetObject};
use crate::library::state::LibrarySortMode;

mod imp {
    use super::{AssetObject, Cast, ObjectImpl, ObjectSubclass, RefCell, StaticType, gio, glib};
    use gio::subclass::prelude::ListModelImpl;

    #[derive(Default)]
    pub struct LibraryAssetModel {
        pub items: RefCell<Vec<AssetObject>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for LibraryAssetModel {
        const NAME: &str = "MimickLibraryAssetModel";
        type Type = super::LibraryAssetModel;
        type Interfaces = (gio::ListModel,);
    }

    impl ObjectImpl for LibraryAssetModel {}

    impl ListModelImpl for LibraryAssetModel {
        fn item_type(&self) -> glib::Type {
            AssetObject::static_type()
        }

        fn n_items(&self) -> u32 {
            self.items.borrow().len() as u32
        }

        fn item(&self, position: u32) -> Option<glib::Object> {
            self.items
                .borrow()
                .get(position as usize)
                .map(|o| o.clone().upcast())
        }
    }
}

glib::wrapper! {
    pub struct LibraryAssetModel(ObjectSubclass<imp::LibraryAssetModel>) @implements gio::ListModel;
}

impl Default for LibraryAssetModel {
    fn default() -> Self {
        Self::new()
    }
}

impl LibraryAssetModel {
    pub fn new() -> Self {
        glib::Object::new()
    }

    /// Replace all items and emit a `items_changed(0, prev, new)` reset.
    /// Use when the caller can't promise that existing positions are stable
    /// (source switch, client-side sort change, dedup that affected the head).
    pub fn reset(&self, ctx: &AppContext, assets: &[LibraryAsset], sort_mode: &LibrarySortMode) {
        let prev_n = self.imp().items.borrow().len() as u32;
        let new_items = build_sorted_asset_objects(assets, ctx, sort_mode);
        let new_n = new_items.len() as u32;
        *self.imp().items.borrow_mut() = new_items;
        self.items_changed(0, prev_n, new_n);
    }

    /// Append-style update for paginated loads. For server-side date sort
    /// (`NewestFirst`/`OldestFirst`) the existing positions are stable so we
    /// build objects for the new tail only and emit `items_changed(prev_n, 0, added)`.
    /// For client-side sort modes the entire vec may have re-ordered, so we fall
    /// back to a full reset.
    pub fn extend(&self, ctx: &AppContext, assets: &[LibraryAsset], sort_mode: &LibrarySortMode) {
        let server_sorted = matches!(
            sort_mode,
            LibrarySortMode::NewestFirst | LibrarySortMode::OldestFirst
        );
        let (prev_n, last_shown) = {
            let items = self.imp().items.borrow();
            (items.len(), items.last().map(AssetObject::id))
        };
        match new_tail(assets, prev_n, last_shown.as_deref()) {
            Some(tail) if server_sorted => {
                if tail.is_empty() {
                    return;
                }
                let added = build_asset_objects(tail, ctx);
                let added_n = added.len() as u32;
                self.imp().items.borrow_mut().extend(added);
                self.items_changed(prev_n as u32, 0, added_n);
            }
            _ => self.reset(ctx, assets, sort_mode),
        }
    }

    /// Replace all items with pre-built `AssetObject`s and emit a full reset.
    /// Used by the staging view, which builds local-only objects from file paths
    /// rather than going through the `LibraryAsset` pipeline.
    pub fn reset_with_objects(&self, objects: Vec<AssetObject>) {
        let prev_n = self.imp().items.borrow().len() as u32;
        let new_n = objects.len() as u32;
        *self.imp().items.borrow_mut() = objects;
        self.items_changed(0, prev_n, new_n);
    }

    /// Insert one timeline month at `position` with a single `items_changed`.
    pub fn insert(&self, ctx: &AppContext, position: u32, assets: &[LibraryAsset]) {
        if assets.is_empty() {
            return;
        }
        let objects = build_asset_objects(assets, ctx);
        let added = objects.len() as u32;
        let at = {
            let mut items = self.imp().items.borrow_mut();
            let at = (position as usize).min(items.len());
            items.splice(at..at, objects);
            at as u32
        };
        self.items_changed(at, 0, added);
    }

    /// Swap the item with `old_id` for `asset` in place; returns its position if it was shown.
    pub fn replace(&self, ctx: &AppContext, old_id: &str, asset: &LibraryAsset) -> Option<u32> {
        let object = object_for(ctx, asset);
        let position = {
            let mut items = self.imp().items.borrow_mut();
            let position = items.iter().position(|item| item.id() == old_id)?;
            items[position] = object;
            position as u32
        };
        self.items_changed(position, 1, 1);
        Some(position)
    }

    /// Remove matching items in place; returns their former positions, ascending.
    pub fn remove_ids(&self, ids: &[String]) -> Vec<u32> {
        let ids: std::collections::HashSet<&str> = ids.iter().map(String::as_str).collect();
        let positions: Vec<u32> = self
            .imp()
            .items
            .borrow()
            .iter()
            .enumerate()
            .filter(|(_, item)| ids.contains(item.id().as_str()))
            .map(|(position, _)| position as u32)
            .collect();
        for &position in positions.iter().rev() {
            self.imp().items.borrow_mut().remove(position as usize);
            self.items_changed(position, 1, 0);
        }
        positions
    }

    /// Append `AssetObject`s with a tail-only `items_changed`, leaving the viewport alone.
    /// Used by the staging view drop handler.
    pub fn append_objects(&self, objects: &[AssetObject]) {
        if objects.is_empty() {
            return;
        }
        let prev_n = {
            let mut items = self.imp().items.borrow_mut();
            let prev = items.len() as u32;
            items.extend_from_slice(objects);
            prev
        };
        self.items_changed(prev_n, 0, objects.len() as u32);
    }
}

fn build_sorted_asset_objects(
    assets: &[LibraryAsset],
    ctx: &AppContext,
    sort_mode: &LibrarySortMode,
) -> Vec<AssetObject> {
    let mut items = build_asset_objects(assets, ctx);
    match sort_mode {
        LibrarySortMode::NewestFirst | LibrarySortMode::OldestFirst => {}
        LibrarySortMode::Filename => items.sort_by_cached_key(|o| {
            (
                o.property::<String>("filename").to_ascii_lowercase(),
                o.property::<String>("id"),
            )
        }),
        LibrarySortMode::FileType => items.sort_by_cached_key(|o| {
            (
                o.property::<String>("mime-type"),
                o.property::<String>("filename"),
                o.property::<String>("id"),
            )
        }),
    }
    items
}

fn new_tail<'a>(
    assets: &'a [LibraryAsset],
    shown: usize,
    last_shown_id: Option<&str>,
) -> Option<&'a [LibraryAsset]> {
    let head_matches = match shown.checked_sub(1) {
        None => true,
        Some(last) => assets.get(last).map(|asset| asset.id.as_str()) == last_shown_id,
    };
    head_matches.then(|| &assets[shown..])
}

/// One grid object for `asset`, linked to its local copy like the grid's own items.
pub fn object_for(ctx: &AppContext, asset: &LibraryAsset) -> AssetObject {
    let mut objects = build_asset_objects(std::slice::from_ref(asset), ctx);
    objects.remove(0)
}

fn build_asset_objects(assets: &[LibraryAsset], ctx: &AppContext) -> Vec<AssetObject> {
    use super::LOCAL_ID_PREFIX;

    assets
        .iter()
        .map(|asset| match asset.id.strip_prefix(LOCAL_ID_PREFIX) {
            Some(local_path) => local_asset_object(asset, local_path, ctx),
            None => remote_asset_object(asset, ctx),
        })
        .collect()
}

/// Row for a file that exists only in a local watch folder.
fn local_asset_object(asset: &LibraryAsset, local_path: &str, ctx: &AppContext) -> AssetObject {
    use crate::library::local_source::local_sync_state;

    let sync_state = local_sync_state(&ctx.sync_index, std::path::Path::new(local_path));
    let object = AssetObject::new_local(
        &asset.id,
        &asset.filename,
        &asset.mime_type,
        &asset.created_at,
        &asset.asset_type,
        local_path,
    );
    if sync_state != 1 {
        object.set_property("sync-state", sync_state);
    }
    object
}

/// Row for a server asset, linked to its local copy when a synced file has the same checksum.
fn remote_asset_object(asset: &LibraryAsset, ctx: &AppContext) -> AssetObject {
    use super::immich_checksum_to_hex;

    let local_match = asset
        .checksum
        .as_deref()
        .and_then(immich_checksum_to_hex)
        .as_deref()
        .and_then(|hex| ctx.sync_index.local_path_for_checksum(hex));
    let sync_state = if local_match.is_some() { 2 } else { 0 };
    let (width, height) = asset_dimensions(asset);
    let object = AssetObject::new(AssetInit {
        id: &asset.id,
        filename: &asset.filename,
        mime_type: &asset.mime_type,
        created_at: &asset.created_at,
        asset_type: &asset.asset_type,
        sync_state,
        thumbhash: asset.thumbhash.as_deref(),
        width,
        height,
        is_favorite: asset.is_favorite,
        is_archived: asset.is_archived(),
        is_edited: asset.is_edited,
        owner_id: &asset.owner_id,
        local_date_time: asset
            .local_date_time
            .as_deref()
            .unwrap_or(&asset.created_at),
    });
    if let Some(path) = local_match {
        object.set_property("local-path", path);
    }
    if let Some(video) = &asset.live_photo_video_id {
        object.set_live_video_id(video.as_str());
    }
    if let Some(stack) = &asset.stack {
        object.set_stack_id(stack.id.as_str());
        object.set_stack_count(stack.asset_count);
    }
    let size = asset.exif_info.as_ref().and_then(|e| e.file_size_in_byte);
    object.set_file_size(size.unwrap_or(0));
    object.set_is_offline(asset.is_offline);
    object
}

/// Pixel size from the asset, falling back to EXIF (where Immich often keeps it); 0 = unknown.
fn asset_dimensions(asset: &LibraryAsset) -> (u32, u32) {
    let (exif_w, exif_h) = asset
        .exif_info
        .as_ref()
        .map(|e| (e.exif_image_width, e.exif_image_height))
        .unwrap_or((None, None));
    (
        asset.width.filter(|v| *v > 0).or(exif_w).unwrap_or(0),
        asset.height.filter(|v| *v > 0).or(exif_h).unwrap_or(0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remove_ids_reports_positions() {
        let model = LibraryAssetModel::new();
        model.reset_with_objects(
            ["a", "b", "c", "d"]
                .iter()
                .map(|id| AssetObject::new_local(id, id, "image/jpeg", "", "IMAGE", ""))
                .collect(),
        );
        assert_eq!(model.remove_ids(&["b".into(), "d".into()]), [1, 3]);
        assert_eq!(model.n_items(), 2);
    }

    fn assets(ids: &[&str]) -> Vec<LibraryAsset> {
        ids.iter()
            .map(|id| {
                serde_json::from_value(serde_json::json!({
                    "id": id,
                    "originalFileName": "a.jpg",
                    "originalMimeType": "image/jpeg",
                    "fileCreatedAt": "2026-03-15T12:00:00.000Z",
                    "type": "IMAGE"
                }))
                .unwrap()
            })
            .collect()
    }

    fn tail_ids(tail: Option<&[LibraryAsset]>) -> Option<Vec<&str>> {
        tail.map(|tail| tail.iter().map(|asset| asset.id.as_str()).collect())
    }

    #[test]
    fn new_tail_is_what_follows_the_shown_items() {
        let all = assets(&["a", "b", "c"]);
        assert_eq!(tail_ids(new_tail(&all, 0, None)), Some(vec!["a", "b", "c"]));
        assert_eq!(tail_ids(new_tail(&all, 2, Some("b"))), Some(vec!["c"]));
        assert_eq!(tail_ids(new_tail(&all, 3, Some("c"))), Some(vec![]));
    }

    #[test]
    fn new_tail_is_none_when_the_shown_items_differ() {
        let all = assets(&["a", "b", "c"]);
        assert!(new_tail(&all, 2, Some("x")).is_none());
        assert!(new_tail(&all, 4, Some("c")).is_none());
    }
}
