//! Fills the lightbox details pane: EXIF, rating, people, tags, albums, and activity.

use std::rc::Rc;

use gtk::prelude::*;

use super::super::Lightbox;
use super::super::details::{
    fill_description, fill_exif_box, local_details_exif, probe_local_file, shows_taken_date,
};
use super::super::rating;
use crate::api_client::AssetDetails;
use crate::library::{LOCAL_ID_PREFIX, album_activity, album_assets, local_exif, trash_view};

impl Lightbox {
    /// Local image: parse EXIF on a blocking worker (cached on disk, so repeat opens are cheap).
    pub(super) fn load_local_details(self: &Rc<Self>, pos: u32, local_path: String) {
        let lb = self.clone();
        glib::MainContext::default().spawn_local(async move {
            let cache_root = local_exif::cache_root();
            let use_disk_cache = lb.ui.ctx.thumbnail_cache.disk_cache_enabled();
            let probed = tokio::task::spawn_blocking(move || {
                probe_local_file(
                    &cache_root,
                    std::path::Path::new(&local_path),
                    use_disk_cache,
                )
            })
            .await
            .ok();
            if lb.pos.get() != pos {
                return;
            }
            lb.details.loading.set_visible(false);
            // Render whatever we have. Files without an EXIF block (Unsplash,
            // screenshots, edited copies) still get the Details group populated from
            // filesystem + Pixbuf data, so the user always sees *something*.
            if let Some((exif, taken_label)) = probed.as_ref().and_then(local_details_exif) {
                fill_description(&lb.details.description, &exif, None);
                let location = fill_exif_box(&lb.details.exif, &exif, taken_label, None);
                let taken = shows_taken_date(&exif, taken_label);
                lb.details.created.set_visible(!taken);
                lb.show_location_map(location, &exif);
                lb.details.exif.set_visible(true);
            }
        });
    }

    /// Fetch EXIF from the server (or disk cache offline); dropped if moved to another asset.
    pub(super) fn load_remote_details(self: &Rc<Self>, pos: u32, asset_id: String, mine: bool) {
        let offline = self.ui.ctx.offline.is_offline();
        let on_server =
            !asset_id.starts_with(LOCAL_ID_PREFIX) && !trash_view::is_trash_active(&self.ui);
        if on_server {
            self.load_albums(pos, asset_id.clone());
            if !offline {
                self.load_files(pos, asset_id.clone(), mine);
                self.show_activity(&asset_id);
            }
        }
        let lb = self.clone();
        glib::MainContext::default().spawn_local(async move {
            let details = fetch_or_cached_details(&lb.ui.ctx, &asset_id).await;
            if lb.pos.get() != pos {
                return;
            }
            lb.details.loading.set_visible(false);
            if let Some(details) = details {
                let can_edit = mine && !lb.ui.ctx.offline.is_offline();
                let show_online = on_server && !lb.ui.ctx.offline.is_offline();
                lb.show_remote_details(&asset_id, details, can_edit, show_online);
            }
        });
    }

    fn show_remote_details(
        self: &Rc<Self>,
        asset_id: &str,
        details: AssetDetails,
        mine: bool,
        on_server: bool,
    ) {
        self.show_rating_and_people(asset_id, &details, mine, on_server);
        if on_server && self.ui.features.get().tags {
            self.details.tags.show(asset_id, details.tags);
        }
        let projection = details
            .exif_info
            .as_ref()
            .and_then(|e| e.projection_type.as_deref());
        self.offer_panorama(projection);
        let exif = details
            .exif_info
            .or_else(|| mine.then(crate::api_client::ExifInfo::default));
        if let Some(exif) = exif {
            self.show_remote_exif(&exif, mine);
        }
    }

    fn show_rating_and_people(
        &self,
        asset_id: &str,
        details: &AssetDetails,
        mine: bool,
        on_server: bool,
    ) {
        let features = self.ui.features.get();
        if on_server && features.ratings {
            let rating = details.exif_info.as_ref().and_then(|exif| exif.rating);
            let rating = rating::stars_from_exif(rating);
            self.details.rating.show(asset_id, rating, mine);
        }
        if mine && features.people {
            let taken = details.local_date_time.as_deref();
            self.details
                .people
                .show(&self.ui, &details.people, taken, true);
        }
    }

    fn show_remote_exif(self: &Rc<Self>, exif: &crate::api_client::ExifInfo, mine: bool) {
        let edit = mine.then(|| self.set_location_button());
        let add_description = mine.then(|| self.add_description_row());
        fill_description(&self.details.description, exif, add_description);
        let location = fill_exif_box(&self.details.exif, exif, "Taken", edit);
        self.details
            .created
            .set_visible(!shows_taken_date(exif, "Taken"));
        self.show_location_map(location, exif);
        self.details.exif.set_visible(true);
    }

    fn show_activity(&self, asset_id: &str) {
        let album = album_assets::current_album(&self.ui).filter(album_activity::has_activity);
        if let Some(album) = album {
            self.details.activity.show(&self.ui, &album, asset_id);
        }
    }

    fn load_albums(self: &Rc<Self>, pos: u32, asset_id: String) {
        let lb = self.clone();
        glib::MainContext::default().spawn_local(async move {
            let albums = fetch_or_cached_asset_albums(&lb.ui.ctx, &asset_id).await;
            if lb.pos.get() != pos {
                return;
            }
            if let Some(albums) = albums {
                lb.details.albums.show(&lb.ui, &albums);
            }
        });
    }

    fn load_files(self: &Rc<Self>, pos: u32, asset_id: String, mine: bool) {
        let lb = self.clone();
        glib::MainContext::default().spawn_local(async move {
            let Ok(Some(files)) = lb.ui.ctx.api_client.fetch_asset_files(&asset_id).await else {
                return;
            };
            if lb.pos.get() != pos {
                return;
            }
            let lb_reload = lb.clone();
            let on_deleted = Rc::new(move |_id: String| {
                lb_reload.load_files(pos, asset_id.clone(), mine);
            });
            lb.details.files.show(&lb.ui, &files, mine, on_deleted);
        });
    }
}

async fn fetch_or_cached_details(
    ctx: &crate::app_context::AppContext,
    asset_id: &str,
) -> Option<AssetDetails> {
    if !ctx.offline.is_offline()
        && let Ok(details) = ctx.api_client.fetch_asset_details(asset_id).await
    {
        crate::offline_cache::metadata::save_asset_details(asset_id, &details);
        return Some(details);
    }
    ctx.offline.load_cached_details(asset_id).await
}

async fn fetch_or_cached_asset_albums(
    ctx: &crate::app_context::AppContext,
    asset_id: &str,
) -> Option<Vec<crate::api_client::LibraryAlbum>> {
    if !ctx.offline.is_offline()
        && let Ok(albums) = ctx.api_client.albums_containing(asset_id).await
    {
        crate::offline_cache::metadata::save_asset_albums(asset_id, &albums);
        return Some(albums);
    }
    crate::offline_cache::metadata::load_asset_albums(asset_id).await
}
