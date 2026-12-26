use crate::i18n::fill;
use gettextrs::gettext;
use std::rc::Rc;

use glib::clone;
use gtk::prelude::*;

use crate::api_client::{LibraryAsset, MetadataSearchFilters, SortOrder};
use crate::library::album_assets;
use crate::library::album_link::refresh_album_link_row;
use crate::library::content_state::{
    linked_entry_path_for_album, local_to_library_asset, merge_album_unified_page,
    merge_unified_page, reload_sidebar, sync_content_state, update_footer,
};
use crate::library::local_source::{
    enumerate_local, enumerate_local_for_entry, filter_by_filename,
};
use crate::library::state::{AssetIds, LargeFilesFilter, LibrarySource, Location};
use crate::library::{
    LARGE_FILES_LIMIT, LibraryWindowUi, MAP_AREA_PAGE_SIZE, PAGE_SIZE, archive, folders_view,
    navigation, source_header, timeline, trash_view, utilities,
};

mod explore;
pub(super) use explore::load_explore_landing;

pub(super) fn apply_source_ui_state(ui: &LibraryWindowUi, source: &LibrarySource) {
    let is_local = matches!(
        source,
        LibrarySource::LocalAll
            | LibrarySource::LocalSearch { .. }
            | LibrarySource::AlbumLocal { .. }
    );
    let is_unified = matches!(
        source,
        LibrarySource::Unified
            | LibrarySource::UnifiedSearch { .. }
            | LibrarySource::AlbumUnified { .. }
    );
    let in_album = matches!(
        source,
        LibrarySource::Album { .. }
            | LibrarySource::AlbumLocal { .. }
            | LibrarySource::AlbumUnified { .. }
    );

    trash_view::set_trash_mode(ui, matches!(source, LibrarySource::Trash));
    archive::sync_bulk_button(&ui.bulk.archive, source);

    let upload_tip = if in_album {
        gettext("Upload to album")
    } else {
        gettext("Upload to library")
    };
    ui.controls
        .upload_button
        .set_tooltip_text(Some(&upload_tip));

    // Keep source dropdown visually consistent with the active source so
    // sidebar selections don't leave it showing the wrong tab.
    let target = if is_local {
        1
    } else if is_unified {
        2
    } else {
        0
    };
    if ui.controls.source_mode.selected() != target {
        ui.interaction.source_mode_suppressed.set(true);
        ui.controls.source_mode.set_selected(target);
        ui.interaction.source_mode_suppressed.set(false);
    }

    refresh_album_link_row(ui, source);
    album_assets::sync_bulk_remove(ui);
}

/// Retrieve albums from the API and update the side navigation sidebar entries.
pub(super) fn load_albums(ui: Rc<LibraryWindowUi>) {
    glib::MainContext::default().spawn_local(clone!(
        #[strong]
        ui,
        async move {
            let result = fetch_or_cached_albums(&ui.ctx).await;
            match result {
                Ok(albums) => {
                    ui.ctx.library_state.lock().load_albums(albums);
                    reload_sidebar(&ui);
                }
                Err(err) => {
                    log::warn!("Albums sidebar refresh failed: {}", err);
                    if ui.content_stack.visible_child_name().as_deref() == Some("loading") {
                        ui.error_label.set_label(&fill(
                            gettext("Could not load albums: {err}"),
                            &[("err", &err.to_string())],
                        ));
                        ui.content_stack.set_visible_child_name("error");
                    }
                }
            }
        }
    ));
}

/// Fetch albums online (updating disk cache), or fall back to cached + pinned offline albums.
pub(super) async fn fetch_or_cached_albums(
    ctx: &crate::app_context::AppContext,
) -> Result<Vec<crate::api_client::LibraryAlbum>, String> {
    if !ctx.offline.is_offline() {
        match ctx.api_client.fetch_library_albums().await {
            Ok(albums) => {
                crate::offline_cache::metadata::save_albums(&albums);
                return Ok(albums);
            }
            Err(err) => {
                let fallback = load_offline_albums(ctx).await;
                if !fallback.is_empty() {
                    return Ok(fallback);
                }
                return Err(err);
            }
        }
    }
    Ok(load_offline_albums(ctx).await)
}

async fn load_offline_albums(
    ctx: &crate::app_context::AppContext,
) -> Vec<crate::api_client::LibraryAlbum> {
    let cached = crate::offline_cache::metadata::load_albums().await;
    let pinned = ctx.offline.load_all_pinned_albums().await;
    crate::offline_cache::merge_offline_albums(cached, pinned)
}

/// Fetch and populate active server version details and stats into the UI.
pub(super) fn load_status(ui: Rc<LibraryWindowUi>) {
    glib::MainContext::default().spawn_local(clone!(
        #[strong]
        ui,
        async move {
            let api = &ui.ctx.api_client;
            let (stats, about) = tokio::join!(api.fetch_server_stats(), api.fetch_server_about());
            let (stats, about) = (stats.ok(), about.ok());
            let route = api.active_route_label().await;

            {
                let mut state = ui.ctx.library_state.lock();
                state.set_status(stats, about);
            }
            update_footer(&ui, route);
            if matches!(
                navigation::current(&ui),
                Location::Source(LibrarySource::AllAssets | LibrarySource::Unified)
            ) {
                source_header::refresh(&ui);
            }
        }
    ));
}

/// Load a paginated subset of assets for the current source.
pub(super) fn load_source_page(
    ui: Rc<LibraryWindowUi>,
    request: (u64, LibrarySource, u32),
    append: bool,
) {
    if matches!(request.1, LibrarySource::Explore) {
        timeline::close(&ui);
        load_explore_landing(ui);
        return;
    }
    if !append && !navigation::on_page(&ui) {
        source_header::set_status(&ui, "loading", None);
        ui.content_stack.set_visible_child_name("grid");
    }
    if !append {
        let sort = ui.ctx.library_state.lock().sort_mode.clone();
        if timeline::eligible(&request.1, &sort) {
            timeline::open(&ui, request, None);
            return;
        }
        timeline::close(&ui);
    }
    load_pages(ui, request, append);
}

pub(super) fn load_pages(
    ui: Rc<LibraryWindowUi>,
    request: (u64, LibrarySource, u32),
    append: bool,
) {
    log::debug!("Loading library source {:?} page={}", request.1, request.2);
    glib::MainContext::default().spawn_local(clone!(
        #[strong]
        ui,
        async move {
            let (generation, source, page) = request;
            let order = ui.ctx.library_state.lock().sort_mode.server_order();
            let result = fetch_source_page(&ui, source, page, order).await;
            apply_page_result(&ui, generation, append, result);
        }
    ));
}

/// One page of assets plus whether more pages follow.
type PageResult = Result<(Vec<LibraryAsset>, bool), String>;

pub(super) async fn fetch_source_page(
    ui: &Rc<LibraryWindowUi>,
    source: LibrarySource,
    page: u32,
    order: Option<SortOrder>,
) -> PageResult {
    match source {
        LibrarySource::LocalAll
        | LibrarySource::LocalSearch { .. }
        | LibrarySource::AlbumLocal { .. } => fetch_local_page(ui, source, page, order).await,
        LibrarySource::Unified
        | LibrarySource::UnifiedSearch { .. }
        | LibrarySource::AlbumUnified { .. } => fetch_unified_page(ui, source, page, order).await,
        LibrarySource::Memory { id, .. } if page == 1 => {
            Ok((super::memories::assets(ui, &id).await?, false))
        }
        LibrarySource::Memory { .. } => Ok((Vec::new(), false)),
        remote => fetch_remote_page_cached(&ui.ctx, remote, page, order).await,
    }
}

fn is_search_source(source: &LibrarySource) -> bool {
    matches!(
        source,
        LibrarySource::SmartSearch { .. }
            | LibrarySource::MetadataSearch { .. }
            | LibrarySource::OcrSearch { .. }
            | LibrarySource::Thing { .. }
            | LibrarySource::Similar { .. }
            | LibrarySource::AdvancedSearch { .. }
    )
}

async fn fetch_remote_page_cached(
    ctx: &crate::app_context::AppContext,
    source: LibrarySource,
    page: u32,
    order: Option<SortOrder>,
) -> PageResult {
    if is_search_source(&source) && ctx.offline.is_offline() {
        return Err(gettext("Search is unavailable while offline."));
    }
    let cache_key = format!("{source:?}|{order:?}");
    if !ctx.offline.is_offline() {
        match fetch_remote_page(&ctx.api_client, source.clone(), page, order).await {
            Ok((assets, has_more)) => {
                if !is_search_source(&source) {
                    crate::offline_cache::metadata::save_source_page(
                        &cache_key, page, &assets, has_more,
                    );
                }
                return Ok((assets, has_more));
            }
            Err(err) => {
                if let Some(fallback) =
                    offline_source_page(ctx, &source, &cache_key, page, order).await
                {
                    return Ok(fallback);
                }
                return Err(err);
            }
        }
    }
    offline_source_page(ctx, &source, &cache_key, page, order)
        .await
        .ok_or_else(|| {
            gettext("Not available offline. Open while online or make album available offline.")
        })
}

async fn offline_source_page(
    ctx: &crate::app_context::AppContext,
    source: &LibrarySource,
    cache_key: &str,
    page: u32,
    order: Option<SortOrder>,
) -> Option<(Vec<LibraryAsset>, bool)> {
    if let LibrarySource::Album { id, .. } = source
        && let Some(manifest) = ctx.offline.load_pinned_manifest(id).await
    {
        if page > 1 {
            return Some((Vec::new(), false));
        }
        let mut assets = manifest.assets;
        folders_view::sort_by_date(&mut assets, order);
        return Some((assets, false));
    }
    crate::offline_cache::metadata::load_source_page(cache_key, page).await
}

pub(super) async fn fetch_remote_page(
    api: &crate::api_client::ImmichApiClient,
    source: LibrarySource,
    page: u32,
    order: Option<SortOrder>,
) -> PageResult {
    if let Some(filters) = remote_filters(&source, order) {
        return api
            .search_metadata_with_filters(&filters, page, PAGE_SIZE)
            .await;
    }

    fetch_unfiltered_remote_page(api, source, page, order).await
}

async fn fetch_unfiltered_remote_page(
    api: &crate::api_client::ImmichApiClient,
    source: LibrarySource,
    page: u32,
    order: Option<SortOrder>,
) -> PageResult {
    match source {
        LibrarySource::Folder { path } => fetch_folder_page(api, path, page, order).await,
        LibrarySource::MapArea { ids, .. } => fetch_map_area_page(api, ids, page).await,
        LibrarySource::LargeFiles { filter } => fetch_large_files_page(api, page, filter).await,
        other => fetch_remote_api_page(api, other, page, order).await,
    }
}

async fn fetch_folder_page(
    api: &crate::api_client::ImmichApiClient,
    path: String,
    page: u32,
    order: Option<SortOrder>,
) -> PageResult {
    if page > 1 {
        return Ok((Vec::new(), false));
    }

    let mut assets = api.fetch_folder_assets(&path).await?;
    folders_view::sort_by_date(&mut assets, order);
    Ok((assets, false))
}

async fn fetch_map_area_page(
    api: &crate::api_client::ImmichApiClient,
    ids: AssetIds,
    page: u32,
) -> PageResult {
    let (page_ids, more) = ids.page(page, MAP_AREA_PAGE_SIZE);
    let assets = api.fetch_assets_by_ids(page_ids).await?;
    Ok((assets, more))
}

async fn fetch_large_files_page(
    api: &crate::api_client::ImmichApiClient,
    page: u32,
    filter: LargeFilesFilter,
) -> PageResult {
    if page == 1 {
        let (min, kind) = (filter.min_bytes, filter.kind.asset_type());
        return Ok((
            api.fetch_large_assets(LARGE_FILES_LIMIT, min, kind).await?,
            false,
        ));
    }

    Ok((Vec::new(), false))
}

async fn fetch_remote_api_page(
    api: &crate::api_client::ImmichApiClient,
    source: LibrarySource,
    page: u32,
    order: Option<SortOrder>,
) -> PageResult {
    match source {
        LibrarySource::Album { id, .. } => {
            api.fetch_album_assets(&id, page, PAGE_SIZE, order).await
        }
        LibrarySource::SmartSearch { query, filters } => {
            api.search_smart_filtered(&query, &filters, page, PAGE_SIZE)
                .await
        }
        LibrarySource::Thing { query } => api.search_smart(&query, page, PAGE_SIZE).await,
        LibrarySource::OcrSearch { query } => api.search_ocr(&query, page, PAGE_SIZE, order).await,
        LibrarySource::Similar { asset_id, .. } => {
            api.search_similar(&asset_id, page, PAGE_SIZE).await
        }
        LibrarySource::Partner { id, .. } => api.fetch_user_month_page(&id, page).await,
        LibrarySource::MetadataSearch { query } => {
            api.search_metadata(&query, page, PAGE_SIZE, order).await
        }
        LibrarySource::MissingLocation { range } => {
            let taken = utilities::filters::taken_range(&range);
            api.search_missing_location(page, PAGE_SIZE, order, &taken)
                .await
        }
        other => unreachable!("{other:?} is not a remote page source"),
    }
}

pub(super) fn remote_filters(
    source: &LibrarySource,
    order: Option<SortOrder>,
) -> Option<MetadataSearchFilters> {
    let base = match source {
        LibrarySource::AllAssets | LibrarySource::RecentlyAdded => MetadataSearchFilters {
            visibility: Some("timeline".to_string()),
            ..MetadataSearchFilters::default()
        },
        LibrarySource::Archive => MetadataSearchFilters {
            visibility: Some("archive".to_string()),
            ..MetadataSearchFilters::default()
        },
        LibrarySource::Favorites => MetadataSearchFilters {
            is_favorite: Some(true),
            ..MetadataSearchFilters::default()
        },
        LibrarySource::Trash => MetadataSearchFilters::trashed(),
        LibrarySource::Person { id, .. } => MetadataSearchFilters {
            person_ids: Some(vec![id.clone()]),
            ..MetadataSearchFilters::default()
        },
        LibrarySource::Tag { id, .. } => MetadataSearchFilters {
            tag_ids: Some(vec![id.clone()]),
            ..MetadataSearchFilters::default()
        },
        LibrarySource::Place { city } => MetadataSearchFilters {
            city: Some(city.clone()),
            ..MetadataSearchFilters::default()
        },
        LibrarySource::AdvancedSearch { filters } => (**filters).clone(),
        other => {
            let base = utilities::filters::search_filters(other);
            return base.map(|base| MetadataSearchFilters { order, ..base });
        }
    };
    Some(MetadataSearchFilters { order, ..base })
}

/// Local enumeration is bounded, so local sources return everything as one page.
pub(super) async fn fetch_local_page(
    ui: &Rc<LibraryWindowUi>,
    source: LibrarySource,
    page: u32,
    order: Option<SortOrder>,
) -> PageResult {
    if page > 1 {
        return Ok((Vec::new(), false));
    }
    let locals = match source {
        LibrarySource::LocalAll => enumerate_local(ui.ctx.clone()).await,
        LibrarySource::LocalSearch { query } => {
            filter_by_filename(enumerate_local(ui.ctx.clone()).await, &query)
        }
        LibrarySource::AlbumLocal { name, .. } => match linked_entry_path_for_album(ui, &name) {
            Some(path) => enumerate_local_for_entry(ui.ctx.clone(), path).await,
            None => Vec::new(),
        },
        other => unreachable!("{other:?} is not a local page source"),
    };
    let mut assets: Vec<LibraryAsset> = locals.into_iter().map(local_to_library_asset).collect();
    if order == Some(SortOrder::Asc) {
        assets.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    }
    Ok((assets, false))
}

/// Remote assets overlayed with local sync state.
pub(super) async fn fetch_unified_page(
    ui: &Rc<LibraryWindowUi>,
    source: LibrarySource,
    page: u32,
    order: Option<SortOrder>,
) -> PageResult {
    let api = &ui.ctx.api_client;
    match source {
        LibrarySource::Unified => {
            let remote = api
                .search_metadata_with_filters(
                    &remote_filters(&LibrarySource::AllAssets, order).unwrap_or_default(),
                    page,
                    PAGE_SIZE,
                )
                .await;
            merge_unified_page(remote, page, ui, None).await
        }
        LibrarySource::UnifiedSearch { query } => {
            let remote = api.search_metadata(&query, page, PAGE_SIZE, order).await;
            merge_unified_page(remote, page, ui, Some(&query)).await
        }
        LibrarySource::AlbumUnified { id, name } => {
            let remote = api.fetch_album_assets(&id, page, PAGE_SIZE, order).await;
            merge_album_unified_page(remote, page, ui, &name).await
        }
        other => unreachable!("{other:?} is not a unified page source"),
    }
}

pub(super) fn apply_page_result(
    ui: &Rc<LibraryWindowUi>,
    generation: u64,
    append: bool,
    result: PageResult,
) {
    let (items, has_more) = match result {
        Ok(page) => page,
        Err(err) => {
            let current = {
                let mut state = ui.ctx.library_state.lock();
                state.mark_error(generation, err.clone());
                state.generation == generation
            };
            if current && !append && !navigation::on_page(ui) {
                let message = fill(
                    gettext("Could not load library assets: {err}"),
                    &[("err", &err.to_string())],
                );
                source_header::set_status(ui, "error", Some(&message));
                ui.content_stack.set_visible_child_name("grid");
            }
            return;
        }
    };
    {
        let mut state = ui.ctx.library_state.lock();
        let applied = if append {
            state.append_assets_with_more(generation, items, has_more)
        } else {
            state.replace_assets_with_more(generation, items, has_more)
        };
        if !applied {
            return;
        }
        if append {
            ui.grid
                .model
                .extend(&ui.ctx, &state.assets, &state.sort_mode);
        } else {
            ui.grid
                .model
                .reset(&ui.ctx, &state.assets, &state.sort_mode);
        }
    }
    // Lock is released before touching GTK widgets so that signal handlers
    // triggered by the stack transition can safely re-acquire library_state.
    sync_content_state(ui);
    reload_sidebar(ui);
}
