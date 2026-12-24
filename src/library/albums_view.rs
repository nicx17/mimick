//! Albums landing page with Recent / Owned / Shared sections, list view, and year grouping.

use crate::i18n::{fill, gettext_noop, plural_n};
use gettextrs::{gettext, ngettext};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use gtk::prelude::*;

use crate::api_client::LibraryAlbum;
use crate::app_context::AppContext;

use super::context_menu::{Menu, connect_context_menu, menu_key};

mod controls;
mod list;
mod stats;
mod tile;
pub use controls::{AlbumsFilter, AlbumsSort};
pub(super) use stats::refresh_stats;
pub(super) use tile::spawn_thumbnail;

pub type AlbumClick = Rc<dyn Fn(&str, String)>;
/// Context-menu actions on album tiles and rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlbumAction {
    TogglePin,
    Share,
    CreateLink,
    Rename,
    EditDescription,
    Leave,
    Download,
    Delete,
}

const ACTION_ICONS: [(AlbumAction, &str); 8] = [
    (AlbumAction::TogglePin, "view-pin-symbolic"),
    (AlbumAction::Share, "mimick-share-symbolic"),
    (AlbumAction::CreateLink, "insert-link-symbolic"),
    (AlbumAction::Rename, "document-edit-symbolic"),
    (AlbumAction::EditDescription, "format-justify-left-symbolic"),
    (AlbumAction::Leave, "system-log-out-symbolic"),
    (AlbumAction::Download, "mimick-download-symbolic"),
    (AlbumAction::Delete, "user-trash-symbolic"),
];

impl AlbumAction {
    fn icon(self) -> &'static str {
        ACTION_ICONS
            .iter()
            .find(|(action, _)| *action == self)
            .map_or("view-more-symbolic", |(_, icon)| icon)
    }
}

const OWN_ALBUM_ACTIONS: &[(&str, AlbumAction)] = &[
    (gettext_noop("Pin Album"), AlbumAction::TogglePin),
    (gettext_noop("Share…"), AlbumAction::Share),
    (gettext_noop("Create Share Link…"), AlbumAction::CreateLink),
    (gettext_noop("Rename…"), AlbumAction::Rename),
    (
        gettext_noop("Edit Description…"),
        AlbumAction::EditDescription,
    ),
    (gettext_noop("Download"), AlbumAction::Download),
    (gettext_noop("Delete Album…"), AlbumAction::Delete),
];

const SHARED_ALBUM_ACTIONS: &[(&str, AlbumAction)] = &[
    (gettext_noop("Pin Album"), AlbumAction::TogglePin),
    (gettext_noop("Download"), AlbumAction::Download),
    (gettext_noop("Leave Album…"), AlbumAction::Leave),
];

type TileMenu = (AlbumShare, Vec<(&'static str, AlbumAction)>);

/// Runs a context-menu action on an album tile or row.
pub type AlbumShare = Rc<dyn Fn(LibraryAlbum, AlbumAction)>;

pub struct AlbumsViewParts {
    pub root: gtk::ScrolledWindow,
    pub populated: Rc<Cell<bool>>,
    pub create_button: gtk::Button,
    stats: gtk::Label,
    controls: controls::AlbumsControls,
    sections_box: gtk::Box,
    shared_only: Rc<Cell<bool>>,
    pin_supported: Rc<Cell<bool>>,
    cached_share: Rc<RefCell<Option<AlbumShare>>>,
    empty: libadwaita::StatusPage,
    cached_albums: Rc<RefCell<Vec<LibraryAlbum>>>,
    cached_click: Rc<RefCell<Option<AlbumClick>>>,
    pub search_query: Rc<RefCell<String>>,
    pub filter_entry: gtk::SearchEntry,
    pub sort_mode: Rc<Cell<AlbumsSort>>,
    cached_ctx: Rc<RefCell<Option<Arc<AppContext>>>>,
}

struct AlbumsShell {
    root: gtk::ScrolledWindow,
    create_button: gtk::Button,
    stats: gtk::Label,
    controls: controls::AlbumsControls,
    sections_box: gtk::Box,
    empty: libadwaita::StatusPage,
    filter_entry: gtk::SearchEntry,
}

fn build_albums_shell() -> AlbumsShell {
    let outer = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(16)
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(16)
        .margin_end(16)
        .build();
    let (header_row, filter_entry, create_button) = build_header();
    let stats = stats::label();
    header_row.prepend(&stats);
    let controls = controls::AlbumsControls::new();
    header_row.append(&controls.row);
    outer.append(&header_row);
    let sections_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(24)
        .build();
    outer.append(&sections_box);
    let empty = libadwaita::StatusPage::builder()
        .icon_name("folder-publicshare-symbolic")
        .visible(false)
        .build();
    outer.append(&empty);
    let root = gtk::ScrolledWindow::builder()
        .child(&outer)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build();
    AlbumsShell {
        root,
        create_button,
        stats,
        controls,
        sections_box,
        empty,
        filter_entry,
    }
}

/// Construct the hierarchical panels and containers for the albums listing page.
pub fn build_albums_view() -> AlbumsViewParts {
    let shell = build_albums_shell();
    let parts = AlbumsViewParts {
        root: shell.root,
        populated: Rc::new(Cell::new(false)),
        create_button: shell.create_button,
        stats: shell.stats,
        controls: shell.controls,
        sections_box: shell.sections_box,
        shared_only: Rc::default(),
        pin_supported: Rc::new(Cell::new(false)),
        cached_share: Rc::default(),
        empty: shell.empty,
        cached_albums: Rc::default(),
        cached_click: Rc::default(),
        search_query: Rc::default(),
        filter_entry: shell.filter_entry,
        sort_mode: Rc::new(Cell::new(AlbumsSort::default())),
        cached_ctx: Rc::default(),
    };
    let state = RenderState::from_parts(&parts);
    parts
        .controls
        .connect(Rc::new(move || render_state(&state)));
    parts
}

#[derive(Clone)]
struct RenderState {
    sections_box: gtk::Box,
    empty: libadwaita::StatusPage,
    controls: controls::AlbumsControls,
    shared_only: Rc<Cell<bool>>,
    pin_supported: Rc<Cell<bool>>,
    cached_share: Rc<RefCell<Option<AlbumShare>>>,
    cached_albums: Rc<RefCell<Vec<LibraryAlbum>>>,
    cached_click: Rc<RefCell<Option<AlbumClick>>>,
    search_query: Rc<RefCell<String>>,
    sort_mode: Rc<Cell<AlbumsSort>>,
    cached_ctx: Rc<RefCell<Option<Arc<AppContext>>>>,
    populated: Rc<Cell<bool>>,
}

impl RenderState {
    fn from_parts(parts: &AlbumsViewParts) -> Self {
        Self {
            sections_box: parts.sections_box.clone(),
            empty: parts.empty.clone(),
            controls: parts.controls.clone(),
            shared_only: parts.shared_only.clone(),
            pin_supported: parts.pin_supported.clone(),
            cached_share: parts.cached_share.clone(),
            cached_albums: parts.cached_albums.clone(),
            cached_click: parts.cached_click.clone(),
            search_query: parts.search_query.clone(),
            sort_mode: parts.sort_mode.clone(),
            cached_ctx: parts.cached_ctx.clone(),
            populated: parts.populated.clone(),
        }
    }
}

fn build_header() -> (gtk::Box, gtk::SearchEntry, gtk::Button) {
    let header_row = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .build();
    let create_button = gtk::Button::builder()
        .label(gettext("Create album"))
        .css_classes(vec!["suggested-action".to_string()])
        .build();
    let filter_entry = gtk::SearchEntry::builder()
        .placeholder_text(gettext("Filter albums"))
        .hexpand(true)
        .max_width_chars(20)
        .build();
    let filter_row = libadwaita::WrapBox::builder()
        .child_spacing(8)
        .line_spacing(8)
        .build();
    filter_row.append(&filter_entry);
    filter_row.append(&create_button);
    header_row.append(&filter_row);
    (header_row, filter_entry, create_button)
}

pub fn populate_albums(
    parts: &AlbumsViewParts,
    ctx: Arc<AppContext>,
    albums: Vec<LibraryAlbum>,
    on_click: AlbumClick,
) {
    *parts.cached_albums.borrow_mut() = albums;
    *parts.cached_click.borrow_mut() = Some(on_click);
    *parts.cached_ctx.borrow_mut() = Some(ctx);
    render_albums(parts);
}

pub fn set_pin_supported(parts: &AlbumsViewParts, supported: bool) {
    parts.pin_supported.set(supported);
}

pub fn set_shared_only(parts: &AlbumsViewParts, shared_only: bool) {
    parts.shared_only.set(shared_only);
    parts.create_button.set_visible(!shared_only);
    parts.controls.filter_box.set_visible(!shared_only);
    render_albums(parts);
}

pub fn set_share_handler(parts: &AlbumsViewParts, share: AlbumShare) {
    *parts.cached_share.borrow_mut() = Some(share);
}

fn shared_by_you(owned: Vec<&LibraryAlbum>) -> Vec<&LibraryAlbum> {
    owned.into_iter().filter(|a| a.is_shared()).collect()
}

pub fn set_search_filter(parts: &AlbumsViewParts, query: &str) {
    *parts.search_query.borrow_mut() = query.to_string();
    render_albums(parts);
}

pub fn set_sort_mode(parts: &AlbumsViewParts, mode: AlbumsSort) {
    parts.sort_mode.set(mode);
    render_albums(parts);
}

pub(crate) fn project_albums_sorted<'a>(
    albums: &'a [LibraryAlbum],
    current_user: &str,
    query: &str,
    sort: AlbumsSort,
    ascending: bool,
) -> (
    Vec<&'a LibraryAlbum>,
    Vec<&'a LibraryAlbum>,
    Vec<&'a LibraryAlbum>,
) {
    let query = query.to_ascii_lowercase();
    let filtered: Vec<&LibraryAlbum> = albums
        .iter()
        .filter(|a| query.is_empty() || a.album_name.to_ascii_lowercase().contains(&query))
        .collect();
    let mut sorted = filtered.clone();
    controls::sort_albums(&mut sorted, sort, ascending);
    let recent: Vec<&LibraryAlbum> = {
        let mut by_date = filtered;
        controls::sort_albums(&mut by_date, AlbumsSort::Newest, false);
        by_date.into_iter().take(8).collect()
    };
    let owned: Vec<&LibraryAlbum> = sorted
        .iter()
        .copied()
        .filter(|a| !current_user.is_empty() && a.owner_id() == current_user)
        .collect();
    let shared: Vec<&LibraryAlbum> = sorted
        .iter()
        .copied()
        .filter(|a| !current_user.is_empty() && a.owner_id() != current_user)
        .collect();
    (recent, owned, shared)
}

fn render_albums(parts: &AlbumsViewParts) {
    render_state(&RenderState::from_parts(parts));
}

fn apply_album_filter<'a>(
    state: &RenderState,
    recent: &mut Vec<&'a LibraryAlbum>,
    owned: &mut Vec<&'a LibraryAlbum>,
    shared: &mut Vec<&'a LibraryAlbum>,
) {
    if state.shared_only.get() {
        recent.clear();
        *owned = shared_by_you(std::mem::take(owned));
        return;
    }
    match state.controls.filter.get() {
        AlbumsFilter::All => {}
        AlbumsFilter::Owned => {
            recent.clear();
            shared.clear();
        }
        AlbumsFilter::Shared => {
            recent.clear();
            owned.clear();
        }
    }
}

fn render_state(state: &RenderState) {
    let (Some(ctx), Some(on_click)) = (
        state.cached_ctx.borrow().clone(),
        state.cached_click.borrow().clone(),
    ) else {
        return;
    };
    while let Some(child) = state.sections_box.first_child() {
        state.sections_box.remove(&child);
    }
    state.controls.expanded_years.borrow_mut().clear();

    let current_user = ctx.current_user_id.lock().clone().unwrap_or_default();
    let query = state.search_query.borrow().clone();
    let (sort, asc) = (state.sort_mode.get(), state.controls.ascending.get());
    let albums = state.cached_albums.borrow();
    let (mut recent, mut owned, mut shared) =
        project_albums_sorted(&albums, &current_user, &query, sort, asc);
    apply_album_filter(state, &mut recent, &mut owned, &mut shared);
    let share = state.cached_share.borrow().clone();
    let pin_ok = state.pin_supported.get();
    let menu_for = |album: &LibraryAlbum| {
        let actions = tile_actions(album, &current_user, pin_ok)?;
        share.clone().map(|share| (share, actions))
    };

    if state.controls.grouped.get() {
        let mut combined = owned;
        combined.extend(shared);
        controls::sort_albums(&mut combined, sort, asc);
        render_year_groups(state, &combined, &ctx, &current_user, &on_click, &menu_for);
        show_empty_state(
            state,
            state.shared_only.get() && combined.is_empty(),
            current_user.is_empty(),
        );
    } else {
        let nothing_shared = state.shared_only.get() && owned.is_empty() && shared.is_empty();
        render_sections(
            state,
            (&recent, &owned, &shared),
            &ctx,
            &current_user,
            &on_click,
            &menu_for,
        );
        show_empty_state(state, nothing_shared, current_user.is_empty());
    }
    state.populated.set(true);
}

fn render_sections(
    state: &RenderState,
    (recent, owned, shared): (&[&LibraryAlbum], &[&LibraryAlbum], &[&LibraryAlbum]),
    ctx: &Arc<AppContext>,
    current_user: &str,
    on_click: &AlbumClick,
    menu_for: &dyn Fn(&LibraryAlbum) -> Option<TileMenu>,
) {
    let owned_title = if state.shared_only.get() {
        gettext("Shared by you")
    } else {
        gettext("Your albums")
    };
    for (title, items) in [
        (gettext("Recent"), recent),
        (owned_title, owned),
        (gettext("Shared with you"), shared),
    ] {
        if items.is_empty() {
            continue;
        }
        let section = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .build();
        section.append(&list::section_heading(&title));
        section.append(&list::items_widget(
            state.controls.list_mode.get(),
            items,
            ctx,
            current_user,
            on_click,
            menu_for,
        ));
        state.sections_box.append(&section);
    }
}

fn render_year_groups(
    state: &RenderState,
    albums: &[&LibraryAlbum],
    ctx: &Arc<AppContext>,
    current_user: &str,
    on_click: &AlbumClick,
    menu_for: &dyn Fn(&LibraryAlbum) -> Option<TileMenu>,
) {
    for (year, items) in controls::group_albums_by_year(albums) {
        let count_text = fill(
            ngettext("{n} album", "{n} albums", plural_n(items.len())),
            &[("n", &items.len().to_string())],
        );
        let label = gtk::Label::builder()
            .label(format!("{year} · {count_text}"))
            .xalign(0.0)
            .css_classes(["title-3"])
            .build();
        let body = list::items_widget(
            state.controls.list_mode.get(),
            &items,
            ctx,
            current_user,
            on_click,
            menu_for,
        );
        body.set_margin_top(8);
        let expander = gtk::Expander::builder()
            .label_widget(&label)
            .expanded(true)
            .child(&body)
            .build();
        state
            .controls
            .expanded_years
            .borrow_mut()
            .push(expander.clone());
        state.sections_box.append(&expander);
    }
}

fn show_empty_state(state: &RenderState, visible: bool, user_unknown: bool) {
    let (title, description) = if user_unknown {
        (
            &gettext("Couldn't Tell Which Albums Are Yours"),
            &gettext("Your API key needs the 'user.read' permission."),
        )
    } else {
        (
            &gettext("No Shared Albums"),
            &gettext("Share one of your albums, or ask someone to share one with you."),
        )
    };
    state.empty.set_title(title);
    state.empty.set_description(Some(description));
    state.empty.set_visible(visible);
}

fn tile_actions(
    album: &LibraryAlbum,
    current_user: &str,
    pin_supported: bool,
) -> Option<Vec<(&'static str, AlbumAction)>> {
    let base = if current_user.is_empty() {
        return None;
    } else if album.owner_id() == current_user {
        OWN_ALBUM_ACTIONS
    } else {
        SHARED_ALBUM_ACTIONS
    };
    Some(
        base.iter()
            .copied()
            .filter(|(_, action)| pin_supported || *action != AlbumAction::TogglePin)
            .collect(),
    )
}

pub(super) fn attach_menu_to_widget(
    widget: &impl IsA<gtk::Widget>,
    album: &LibraryAlbum,
    share: AlbumShare,
    actions: Vec<(&'static str, AlbumAction)>,
) {
    let (weak, album) = (widget.downgrade(), album.clone());
    let open = Rc::new(move |x, y| {
        if let Some(w) = weak.upgrade() {
            show_tile_menu(w.upcast_ref(), &album, &share, &actions, x, y);
        }
    });
    let on_secondary = open.clone();
    connect_context_menu(widget, move |x, y| on_secondary(x, y));
    let weak = widget.downgrade();
    widget.add_controller(menu_key(move || {
        if let Some(w) = weak.upgrade() {
            open(f64::from(w.width()) / 2.0, f64::from(w.height()) / 2.0);
        }
    }));
}

fn show_tile_menu(
    widget: &gtk::Widget,
    album: &LibraryAlbum,
    share: &AlbumShare,
    actions: &[(&'static str, AlbumAction)],
    x: f64,
    y: f64,
) {
    let menu = Menu::new(widget, x, y);
    for &(raw_label, action) in actions {
        let destructive = matches!(action, AlbumAction::Delete | AlbumAction::Leave);
        let label = match action {
            AlbumAction::TogglePin => list::menu_label(album, action),
            _ => gettext(raw_label),
        };
        let (share, album) = (share.clone(), album.clone());
        menu.add_with_icon(action.icon(), &label, destructive, move || {
            share(album.clone(), action)
        });
    }
    menu.popup();
}

#[cfg(test)]
mod tests;
