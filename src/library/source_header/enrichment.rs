//! Load source-specific facts and actions for the library header.

use crate::i18n::fill;
use gettextrs::gettext;
use std::future::Future;
use std::rc::Rc;

use gtk::prelude::*;

use crate::api_client::{LibraryAlbum, MetadataSearchFilters, SharedLinkTarget};

use super::super::LibraryWindowUi;
use super::super::dialogs::popover_menu;
use super::super::header_format::{album_details, count_label, owns_album, person_details};
use super::super::state::LibrarySource;
use super::super::tree_page::parent_path;
use super::{
    Leading, SourceHeader, add_action, render_facts, set_description, set_details, set_leading,
    set_title,
};

pub(super) fn enrich(ui: &Rc<LibraryWindowUi>, source: &LibrarySource) {
    match source {
        LibrarySource::Favorites => count_matching(
            ui,
            MetadataSearchFilters {
                is_favorite: Some(true),
                ..MetadataSearchFilters::default()
            },
        ),
        LibrarySource::Archive => count_matching(
            ui,
            MetadataSearchFilters {
                visibility: Some("archive".to_string()),
                ..MetadataSearchFilters::default()
            },
        ),
        LibrarySource::Place { city } => count_matching(
            ui,
            MetadataSearchFilters {
                city: Some(city.clone()),
                ..MetadataSearchFilters::default()
            },
        ),
        LibrarySource::AdvancedSearch { filters } => count_matching(ui, (**filters).clone()),
        LibrarySource::Thing { .. } => set_details(&ui.header, vec![gettext("Things")]),
        LibrarySource::SmartSearch { .. } => set_details(&ui.header, vec![gettext("Smart search")]),
        LibrarySource::Similar { .. } => {
            set_details(&ui.header, vec![gettext("Most similar first")])
        }
        LibrarySource::Folder { path } => {
            set_details(&ui.header, vec![path.clone()]);
        }
        LibrarySource::Album { id, .. }
        | LibrarySource::AlbumLocal { id, .. }
        | LibrarySource::AlbumUnified { id, .. } => enrich_album(ui, id.clone()),
        LibrarySource::Person { id, .. } => enrich_person(ui, id.clone()),
        LibrarySource::Tag { id, name } => enrich_tag(ui, id.clone(), name.clone()),
        LibrarySource::MapArea { ids, .. } => enrich_map_area(ui, ids.0.len()),
        _ => {}
    }
}

/// The place's photo count, then Zoom to Area, the full-grid toggle, and Back to the map.
fn enrich_map_area(ui: &Rc<LibraryWindowUi>, count: usize) {
    *ui.header.count.borrow_mut() = Some(count_label(count as u64));
    render_facts(&ui.header);
    let weak_zoom = Rc::downgrade(ui);
    add_action(
        &ui.header,
        "zoom-fit-best-symbolic",
        &gettext("Zoom to Area"),
        move || {
            if let Some(ui_zoom) = weak_zoom.upgrade() {
                crate::library::map::zoom_to_open_area(&ui_zoom);
            }
        },
    );
    ui.header.actions.append(&full_grid_toggle(ui));
    let weak_close = Rc::downgrade(ui);
    add_action(
        &ui.header,
        "window-close-symbolic",
        &gettext("Back to the map"),
        move || {
            if let Some(ui_close) = weak_close.upgrade() {
                super::super::navigation::close_map_area(&ui_close);
            }
        },
    );
}

/// Next to Back to the map: the place's photos beside the map, or filling the window.
fn full_grid_toggle(ui: &Rc<LibraryWindowUi>) -> gtk::ToggleButton {
    let toggle = gtk::ToggleButton::builder()
        .icon_name("view-grid-symbolic")
        .tooltip_text(gettext("Full Grid"))
        .active(crate::library::map::photos_full(ui))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let weak = Rc::downgrade(ui);
    toggle.connect_toggled(move |toggle| {
        if let Some(ui) = weak.upgrade() {
            crate::library::map::set_photos_full(&ui, toggle.is_active());
        }
    });
    toggle
}

fn generation(ui: &LibraryWindowUi) -> u64 {
    ui.ctx.library_state.lock().generation
}

fn spawn_for_current<F, Fut>(ui: &Rc<LibraryWindowUi>, task: F)
where
    F: FnOnce(Rc<LibraryWindowUi>) -> Fut + 'static,
    Fut: Future<Output = Option<Box<dyn FnOnce(&Rc<LibraryWindowUi>)>>> + 'static,
{
    let ui = ui.clone();
    let started = generation(&ui);
    glib::MainContext::default().spawn_local(async move {
        let apply = task(ui.clone()).await;
        if let Some(apply) = apply
            && generation(&ui) == started
        {
            apply(&ui);
        }
    });
}

fn count_matching(ui: &Rc<LibraryWindowUi>, filters: MetadataSearchFilters) {
    spawn_for_current(ui, move |ui| async move {
        let total = ui.ctx.api_client.search_statistics(&filters).await.ok()?;
        Some(Box::new(move |ui: &Rc<LibraryWindowUi>| {
            *ui.header.count.borrow_mut() = Some(count_label(total));
            render_facts(&ui.header);
        }) as Box<dyn FnOnce(&Rc<LibraryWindowUi>)>)
    });
}

fn enrich_album(ui: &Rc<LibraryWindowUi>, album_id: String) {
    spawn_for_current(ui, move |ui| async move {
        let album = fetch_or_cached_album_detail(&ui.ctx, &album_id).await?;
        let me = super::super::ensure_current_user_id(&ui.ctx)
            .await
            .unwrap_or_default();
        Some(
            Box::new(move |ui: &Rc<LibraryWindowUi>| show_album(ui, album, &me))
                as Box<dyn FnOnce(&Rc<LibraryWindowUi>)>,
        )
    });
}

async fn fetch_or_cached_album_detail(
    ctx: &crate::app_context::AppContext,
    album_id: &str,
) -> Option<LibraryAlbum> {
    if !ctx.offline.is_offline()
        && let Ok(album) = ctx.api_client.fetch_album_detail(album_id).await
    {
        return Some(album);
    }
    if let Some(manifest) = ctx.offline.load_pinned_manifest(album_id).await {
        return Some(manifest.album);
    }
    ctx.library_state
        .lock()
        .albums
        .iter()
        .find(|a| a.id == album_id)
        .cloned()
}

fn show_album(ui: &Rc<LibraryWindowUi>, album: LibraryAlbum, me: &str) {
    let header = &ui.header;
    let offline = ui.ctx.offline.is_offline();
    set_title(ui, &album.album_name);
    *header.count.borrow_mut() = Some(count_label(album.asset_count.into()));
    let mut details = album_details(&album, me);
    if let Some(offline_status) = super::super::offline_ui::album_offline_detail(&ui.ctx, &album.id)
    {
        details.push(offline_status);
    }
    set_details(header, details);
    set_description(header, Some(&album.description));
    if !offline && super::super::album_activity::has_activity(&album) {
        header
            .actions
            .append(&super::super::album_activity::header_button(ui, &album));
    }
    let mut items = if offline {
        Vec::new()
    } else {
        album_menu(ui, &album, me)
    };
    add_album_offline_menu_item(ui, &album, &mut items, offline);
    if !offline && ui.features.get().map {
        let (weak_map, id, name) = (
            Rc::downgrade(ui),
            album.id.clone(),
            album.album_name.clone(),
        );
        let show_map: Box<dyn Fn()> = Box::new(move || {
            if let Some(ui_map) = weak_map.upgrade() {
                crate::library::map::show_album(&ui_map, id.clone(), name.clone());
            }
        });
        items.insert(0, (gettext("Show on Map"), show_map));
    }
    if !items.is_empty() {
        add_menu(header, items);
    }
    if !offline {
        add_album_actions(ui, &album, me);
    }
}

type HeaderMenuItem = (String, Box<dyn Fn()>);

fn add_album_offline_menu_item(
    ui: &Rc<LibraryWindowUi>,
    album: &LibraryAlbum,
    items: &mut Vec<HeaderMenuItem>,
    offline: bool,
) {
    let pinned = ui.ctx.offline.is_album_pinned(&album.id);
    if offline && !pinned {
        return;
    }
    let label = if pinned {
        gettext("Remove Offline Copy")
    } else {
        gettext("Make Available Offline")
    };
    let (weak, album) = (Rc::downgrade(ui), album.clone());
    let action: Box<dyn Fn()> = Box::new(move || {
        if let Some(ui) = weak.upgrade() {
            super::super::offline_ui::toggle_album_offline(&ui, album.clone());
        }
    });
    items.insert(0, (label, action));
}

/// Share (for the owner), Search, Download, and Create Share Link in the album's header.
fn add_album_actions(ui: &Rc<LibraryWindowUi>, album: &LibraryAlbum, me: &str) {
    let header = &ui.header;
    add_album_search_action(ui, &album.id);
    if owns_album(album, me) {
        let (weak_share, share_album) = (Rc::downgrade(ui), album.clone());
        add_action(
            header,
            "mimick-share-symbolic",
            &gettext("Share album"),
            move || {
                if let Some(ui_share) = weak_share.upgrade() {
                    super::super::album_share_dialog::present(ui_share, share_album.clone());
                }
            },
        );
    }
    let (weak_zip, zip_id, zip_name) = (
        Rc::downgrade(ui),
        album.id.clone(),
        album.album_name.clone(),
    );
    add_action(
        header,
        "mimick-download-symbolic",
        &gettext("Download album"),
        move || {
            if let Some(ui_zip) = weak_zip.upgrade() {
                super::super::album_download::download_album(
                    ui_zip,
                    zip_id.clone(),
                    zip_name.clone(),
                );
            }
        },
    );
    add_album_link_action(ui, &album.id);
}

fn add_album_link_action(ui: &Rc<LibraryWindowUi>, album_id: &str) {
    let (weak_link, album_id) = (Rc::downgrade(ui), album_id.to_string());
    add_action(
        &ui.header,
        "insert-link-symbolic",
        &gettext("Create share link"),
        move || {
            if let Some(ui_link) = weak_link.upgrade() {
                super::super::shared_link_dialog::present(
                    ui_link,
                    super::super::shared_link_dialog::LinkDialogMode::Create(
                        SharedLinkTarget::Album(album_id.clone()),
                    ),
                    Rc::new(|| {}),
                );
            }
        },
    );
}

fn add_album_search_action(ui: &Rc<LibraryWindowUi>, album_id: &str) {
    let (weak_search, search_id) = (Rc::downgrade(ui), album_id.to_string());
    add_action(
        &ui.header,
        "system-search-symbolic",
        &gettext("Search in album"),
        move || {
            let Some(ui_search) = weak_search.upgrade() else {
                return;
            };
            let filters = MetadataSearchFilters {
                album_ids: Some(vec![search_id.clone()]),
                ..MetadataSearchFilters::default()
            };
            super::super::navigation::navigate_source(
                &ui_search,
                LibrarySource::AdvancedSearch {
                    filters: Box::new(filters),
                },
            );
            super::super::search_view::select_album(&ui_search.search_view, &search_id);
        },
    );
}

/// The owner's album menu, or Leave Album for someone it's shared with.
fn album_menu(
    ui: &Rc<LibraryWindowUi>,
    album: &LibraryAlbum,
    me: &str,
) -> Vec<(String, Box<dyn Fn()>)> {
    if owns_album(album, me) {
        return super::super::album_edit::album_menu_items(ui, album);
    }
    if me.is_empty() {
        return Vec::new();
    }
    let (weak_leave, leave_album) = (Rc::downgrade(ui), album.clone());
    let leave: Box<dyn Fn()> = Box::new(move || {
        if let Some(ui_leave) = weak_leave.upgrade() {
            super::super::album_assets::confirm_leave(&ui_leave, leave_album.clone());
        }
    });
    vec![(gettext("Leave Album…"), leave)]
}

fn add_menu(header: &SourceHeader, items: Vec<(String, Box<dyn Fn()>)>) {
    let menu = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .tooltip_text(gettext("More"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    popover_menu(&menu, items);
    header.actions.append(&menu);
}

fn enrich_person(ui: &Rc<LibraryWindowUi>, person_id: String) {
    spawn_for_current(ui, move |ui| async move {
        let api = &ui.ctx.api_client;
        let (person, count) = tokio::join!(
            api.fetch_person(&person_id),
            api.person_asset_count(&person_id),
        );
        let person = person.ok()?;
        let count = count.ok();
        Some(Box::new(move |ui: &Rc<LibraryWindowUi>| {
            let header = &ui.header;
            let name = if person.name.is_empty() {
                gettext("Unnamed")
            } else {
                person.name.clone()
            };
            set_title(ui, &name);
            *header.count.borrow_mut() = count.map(count_label);
            let today = chrono::Local::now().date_naive();
            let mut details = person_details(person.birth_date.as_deref(), today);
            if person.is_hidden {
                details.push(gettext("Hidden"));
            }
            set_details(header, details);
            let menu = gtk::MenuButton::builder()
                .icon_name("view-more-symbolic")
                .tooltip_text(gettext("More"))
                .valign(gtk::Align::Center)
                .css_classes(["flat"])
                .build();
            add_favorite_toggle(ui, &person);
            popover_menu(
                &menu,
                super::super::people_view::person_menu_items(ui, &person),
            );
            header.actions.append(&menu);
        }) as Box<dyn FnOnce(&Rc<LibraryWindowUi>)>)
    });
}

fn add_favorite_toggle(ui: &Rc<LibraryWindowUi>, person: &crate::api_client::Person) {
    let favorite = person.is_favorite;
    let tooltip = &if favorite {
        gettext("Remove from favorites")
    } else {
        gettext("Add to favorites")
    };
    let (weak_toggle, person) = (Rc::downgrade(ui), person.clone());
    add_action(
        &ui.header,
        super::super::favorites::heart_icon(favorite),
        tooltip,
        move || {
            if let Some(ui_toggle) = weak_toggle.upgrade() {
                super::super::people_view::set_favorite(&ui_toggle, &person, !favorite);
            }
        },
    );
}

fn enrich_tag(ui: &Rc<LibraryWindowUi>, tag_id: String, value: String) {
    let mut details = Vec::new();
    if let Some(parent) = parent_path(&value) {
        details.push(fill(
            gettext("In {path}"),
            &[("path", &parent.replace('/', " / ").to_string())],
        ));
    }
    set_details(&ui.header, details);
    count_matching(
        ui,
        MetadataSearchFilters {
            tag_ids: Some(vec![tag_id.clone()]),
            ..MetadataSearchFilters::default()
        },
    );
    spawn_for_current(ui, move |ui| async move {
        let tags = ui.ctx.api_client.fetch_tags().await.ok()?;
        let tag = tags.into_iter().find(|tag| tag.id == tag_id)?;
        Some(Box::new(move |ui: &Rc<LibraryWindowUi>| {
            let header = &ui.header;
            set_title(ui, &tag.name);
            set_leading(ui, Leading::TagColor(tag.color.clone()));
            let menu = gtk::MenuButton::builder()
                .icon_name("view-more-symbolic")
                .tooltip_text(gettext("More"))
                .valign(gtk::Align::Center)
                .css_classes(["flat"])
                .build();
            popover_menu(&menu, super::super::tags_view::tag_menu_items(ui, &tag));
            header.actions.append(&menu);
        }) as Box<dyn FnOnce(&Rc<LibraryWindowUi>)>)
    });
}
