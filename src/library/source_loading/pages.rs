//! Local/unified page fetchers and page result application for the library grid.

use crate::i18n::fill;
use gettextrs::gettext;
use std::rc::Rc;

use crate::api_client::{LibraryAsset, SortOrder};
use crate::library::content_state::{
    linked_entry_path_for_album, local_to_library_asset, merge_album_unified_page,
    merge_unified_page, reload_sidebar, sync_content_state,
};
use crate::library::local_source::{
    enumerate_local, enumerate_local_for_entry, filter_by_filename,
};
use crate::library::state::LibrarySource;
use crate::library::{LibraryWindowUi, PAGE_SIZE, navigation, source_header};

use super::{PageResult, remote_filters};

/// Local enumeration is bounded, so local sources return everything as one page.
pub(in crate::library) async fn fetch_local_page(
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
pub(in crate::library) async fn fetch_unified_page(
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

pub(in crate::library) fn apply_page_result(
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
