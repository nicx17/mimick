use gettextrs::gettext;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use gtk::prelude::*;
use libadwaita as adw;

use crate::app_context::AppContext;
use crate::config::DateHeadings;
use crate::settings_window::library::LibraryWidgets;

use super::{grid_quality_index, grid_quality_value, save_flag};
use crate::settings_window::show_alert;

pub(crate) fn connect_library_rows(
    ctx: &Arc<AppContext>,
    library: &LibraryWidgets,
    library_view_row: &adw::SwitchRow,
) {
    let enabled = ctx.config.read().data.library_view_enabled;
    for group in &library.library_groups {
        group.set_visible(enabled);
    }
    let (c, groups) = (ctx.clone(), library.library_groups.clone());
    library_view_row.connect_active_notify(move |row| {
        let active = row.is_active();
        for group in &groups {
            group.set_visible(active);
        }
        save_flag(&c, |d| {
            std::mem::replace(&mut d.library_view_enabled, active) != active
        });
    });
    let c = ctx.clone();
    library.preview_full_row.connect_active_notify(move |row| {
        let active = row.is_active();
        save_flag(&c, |d| {
            std::mem::replace(&mut d.library_preview_full_resolution, active) != active
        });
    });
    connect_grid_quality_row(ctx, library);
    connect_grid_fit_row(ctx, library);
    connect_map_full_grid_row(ctx, &library.map_full_grid_row);
    connect_film_strip_row(ctx, &library.film_strip_row);
    connect_date_headings_row(ctx, &library.date_headings_row);
    connect_raw_rows(ctx, library);
    connect_disk_cache_enabled_row(ctx, library);
    connect_disk_cache_row(ctx, &library.disk_cache_row);
    connect_memory_cache_row(ctx, &library.memory_cache_row);
    connect_clear_cache(ctx, library);
    connect_clear_offline(ctx, library);
    refresh_cache_usage(&library.disk_cache_row);
    refresh_offline_usage(&library.clear_offline_row, &library.clear_offline_btn);
}

/// Measure offline albums storage off the GTK thread and update the Offline Albums row.
fn refresh_offline_usage(row: &adw::ActionRow, btn: &gtk::Button) {
    let (row, btn) = (row.downgrade(), btn.downgrade());
    glib::MainContext::default().spawn_local(async move {
        let (used, count) =
            tokio::task::spawn_blocking(crate::offline_cache::pinned::storage_stats_blocking)
                .await
                .unwrap_or((0, 0));
        if let Some(row) = row.upgrade() {
            let label = if used == 0 && count == 0 && !crate::cache_manager::is_enabled() {
                gettext("Turn on Cache Files on Disk to save albums offline")
            } else {
                crate::settings_window::library::offline_usage_label(used, count)
            };
            row.set_subtitle(&label);
        }
        if let Some(btn) = btn.upgrade() {
            btn.set_sensitive(used > 0 || count > 0);
        }
    });
}

fn connect_clear_offline(ctx: &Arc<AppContext>, library: &LibraryWidgets) {
    let (ctx, row) = (ctx.clone(), library.clear_offline_row.clone());
    library.clear_offline_btn.connect_clicked(move |btn| {
        let (ctx, row, btn) = (ctx.clone(), row.clone(), btn.clone());
        let dialog = adw::AlertDialog::builder()
            .heading(gettext("Clear Offline Albums?"))
            .body(gettext(
                "Removes all locally saved offline album copies from cache storage. Your photos on Immich are not affected.",
            ))
            .build();
        dialog.add_response("cancel", &gettext("Cancel"));
        dialog.add_response("clear", &gettext("Clear"));
        dialog.set_response_appearance("clear", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let btn_for_dialog = btn.clone();
        dialog.connect_response(None, move |dlg, resp| {
            dlg.close();
            if resp != "clear" {
                return;
            }
            btn.set_sensitive(false);
            let (ctx, row, btn) = (ctx.clone(), row.clone(), btn.clone());
            glib::MainContext::default().spawn_local(async move {
                if let Err(err) = ctx.offline.clear_all_pinned().await
                    && let Some(window) = btn.root().and_downcast::<gtk::Window>()
                {
                    show_alert(&window, &gettext("Could Not Clear Offline Albums"), &err);
                }
                refresh_offline_usage(&row, &btn);
            });
        });
        if let Some(window) = btn_for_dialog.root().and_downcast::<gtk::Window>() {
            dialog.present(Some(&window));
        }
    });
}

/// Measure the caches off the GTK thread and show it under the cache limit.
fn refresh_cache_usage(row: &adw::SpinRow) {
    let row = row.downgrade();
    glib::MainContext::default().spawn_local(async move {
        let used = tokio::task::spawn_blocking(crate::cache_manager::total_size_blocking)
            .await
            .unwrap_or(0);
        if let Some(row) = row.upgrade() {
            row.set_subtitle(&crate::settings_window::library::cache_usage_label(
                used,
                row.value() as u32,
            ));
        }
    });
}

fn connect_clear_cache(ctx: &Arc<AppContext>, library: &LibraryWidgets) {
    let (thumbnail_cache, row) = (ctx.thumbnail_cache.clone(), library.disk_cache_row.clone());
    library.clear_cache_btn.connect_clicked(move |btn| {
        let _ = thumbnail_cache.clear();
        btn.set_sensitive(false);
        let (btn, row) = (btn.clone(), row.clone());
        glib::MainContext::default().spawn_local(async move {
            let result = tokio::task::spawn_blocking(crate::cache_manager::clear_all_blocking)
                .await
                .map_err(|err| err.to_string())
                .and_then(|inner| inner);
            btn.set_sensitive(true);
            if let Err(err) = result
                && let Some(window) = btn.root().and_downcast::<gtk::Window>()
            {
                show_alert(&window, &gettext("Could Not Clear Cache"), &err);
            }
            refresh_cache_usage(&row);
        });
    });
}

/// Thumbnail Quality; Fit Thumbnails to Tiles does nothing for plain thumbnails.
fn connect_grid_quality_row(ctx: &Arc<AppContext>, library: &LibraryWidgets) {
    library.grid_quality_row.set_selected(grid_quality_index(
        &ctx.config.read().data.library_grid_quality,
    ));
    let (c, fit_row) = (ctx.clone(), library.grid_fit_row.clone());
    library
        .grid_quality_row
        .connect_selected_notify(move |row| {
            let value = grid_quality_value(row.selected());
            fit_row.set_sensitive(value != "thumbnail");
            save_flag(&c, |d| {
                let changed = d.library_grid_quality != value;
                d.library_grid_quality = value.to_string();
                changed
            });
            c.publish_grid_style();
        });
}

fn connect_grid_fit_row(ctx: &Arc<AppContext>, library: &LibraryWidgets) {
    let row = &library.grid_fit_row;
    row.set_active(ctx.config.read().data.library_grid_fit_tiles);
    row.set_sensitive(grid_quality_value(library.grid_quality_row.selected()) != "thumbnail");
    let ctx = ctx.clone();
    row.connect_active_notify(move |row| {
        let active = row.is_active();
        save_flag(&ctx, |d| {
            std::mem::replace(&mut d.library_grid_fit_tiles, active) != active
        });
        ctx.publish_grid_style();
    });
}

fn connect_map_full_grid_row(ctx: &Arc<AppContext>, row: &adw::SwitchRow) {
    row.set_active(ctx.config.read().data.library_map_full_grid);
    let ctx = ctx.clone();
    row.connect_active_notify(move |row| {
        let active = row.is_active();
        save_flag(&ctx, |d| {
            std::mem::replace(&mut d.library_map_full_grid, active) != active
        });
    });
}

fn connect_film_strip_row(ctx: &Arc<AppContext>, row: &adw::SwitchRow) {
    let active = ctx.config.read().data.library_film_strip;
    row.set_active(active);
    let ctx = ctx.clone();
    row.connect_active_notify(move |row| {
        let active = row.is_active();
        save_flag(&ctx, |d| {
            std::mem::replace(&mut d.library_film_strip, active) != active
        });
    });
}

fn connect_memory_cache_row(ctx: &Arc<AppContext>, row: &adw::SpinRow) {
    row.set_value(f64::from(ctx.config.read().data.cache_memory_cap_mb));
    let pending: Rc<Cell<Option<glib::SourceId>>> = Rc::new(Cell::new(None));
    let ctx = ctx.clone();
    row.connect_value_notify(move |row| {
        let limit = row.value() as u32;
        if let Some(id) = pending.take() {
            id.remove();
        }
        let (ctx, pending_for_save) = (ctx.clone(), pending.clone());
        let id = glib::timeout_add_local_once(Duration::from_millis(400), move || {
            pending_for_save.set(None);
            ctx.thumbnail_cache.set_memory_limit(limit);
            save_flag(&ctx, |d| {
                std::mem::replace(&mut d.cache_memory_cap_mb, limit) != limit
            });
        });
        pending.set(Some(id));
    });
}

fn connect_date_headings_row(ctx: &Arc<AppContext>, row: &adw::ComboRow) {
    let current = ctx.config.read().data.library_date_headings;
    let index = DateHeadings::ALL.iter().position(|mode| *mode == current);
    row.set_selected(index.unwrap_or_default() as u32);
    let ctx = ctx.clone();
    row.connect_selected_notify(move |row| {
        let mode = DateHeadings::ALL
            .get(row.selected() as usize)
            .copied()
            .unwrap_or_default();
        save_flag(&ctx, |d| {
            std::mem::replace(&mut d.library_date_headings, mode) != mode
        });
        ctx.date_headings.send_replace(mode);
    });
}

fn connect_disk_cache_enabled_row(ctx: &Arc<AppContext>, library: &LibraryWidgets) {
    let row = &library.disk_cache_enabled_row;
    let enabled = ctx.config.read().data.disk_cache_enabled;
    row.set_active(enabled);
    library.disk_cache_row.set_sensitive(enabled);
    let (c, limit_row, raw_cache_row, raw_full_row, offline_row, offline_btn) = (
        ctx.clone(),
        library.disk_cache_row.clone(),
        library.raw_cache_row.clone(),
        library.raw_full_decode_row.clone(),
        library.clear_offline_row.clone(),
        library.clear_offline_btn.clone(),
    );
    row.connect_active_notify(move |row| {
        let active = row.is_active();
        limit_row.set_sensitive(active);
        raw_cache_row.set_sensitive(active && raw_full_row.is_active());
        crate::cache_manager::set_enabled(active);
        c.thumbnail_cache.set_disk_cache_enabled(active);
        let raw_saved = c.config.read().data.raw_decode_cache_enabled;
        crate::library::set_raw_cache_enabled(active && raw_saved);
        save_flag(&c, |d| {
            std::mem::replace(&mut d.disk_cache_enabled, active) != active
        });
        refresh_offline_usage(&offline_row, &offline_btn);
    });
}

fn connect_raw_rows(ctx: &Arc<AppContext>, library: &LibraryWidgets) {
    let disk_on = ctx.config.read().data.disk_cache_enabled;
    library
        .raw_cache_row
        .set_sensitive(disk_on && library.raw_full_decode_row.is_active());
    let (c, cache_row) = (ctx.clone(), library.raw_cache_row.clone());
    library
        .raw_full_decode_row
        .connect_active_notify(move |row| {
            let active = row.is_active();
            let disk_on = c.config.read().data.disk_cache_enabled;
            cache_row.set_sensitive(active && disk_on);
            crate::library::set_raw_full_decode(active);
            save_flag(&c, |d| {
                std::mem::replace(&mut d.raw_full_decode, active) != active
            });
        });
    let c = ctx.clone();
    library.raw_cache_row.connect_active_notify(move |row| {
        let active = row.is_active();
        let disk_on = c.config.read().data.disk_cache_enabled;
        crate::library::set_raw_cache_enabled(disk_on && active);
        save_flag(&c, |d| {
            std::mem::replace(&mut d.raw_decode_cache_enabled, active) != active
        });
    });
}

/// Debounced: the spin row fires on every step, so save 400ms after the last change.
fn connect_disk_cache_row(ctx: &Arc<AppContext>, row: &adw::SpinRow) {
    let pending: Rc<Cell<Option<glib::SourceId>>> = Rc::new(Cell::new(None));
    let ctx = ctx.clone();
    row.connect_value_notify(move |row| {
        let new_value = row.value() as u32;
        if let Some(id) = pending.take() {
            id.remove();
        }
        let (ctx, pending_for_save, row) = (ctx.clone(), pending.clone(), row.clone());
        let id = glib::timeout_add_local_once(Duration::from_millis(400), move || {
            pending_for_save.set(None);
            refresh_cache_usage(&row);
            save_flag(&ctx, |d| {
                std::mem::replace(&mut d.cache_disk_cap_mb, new_value) != new_value
            });
        });
        pending.set(Some(id));
    });
}
