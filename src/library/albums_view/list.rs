//! Compact list rows for the Albums page List view toggle.

use crate::i18n::{fill, plural_n};
use gettextrs::{gettext, ngettext};
use std::sync::Arc;

use gtk::prelude::*;

use crate::api_client::LibraryAlbum;
use crate::app_context::AppContext;

use super::tile::spawn_thumbnail;
use super::{AlbumAction, AlbumClick, TileMenu, attach_menu_to_widget};

const THUMB_SIZE: i32 = 48;

pub(super) fn build_list_row(
    ctx: Arc<AppContext>,
    album: &LibraryAlbum,
    current_user: &str,
    on_click: AlbumClick,
    menu: Option<TileMenu>,
) -> gtk::ListBoxRow {
    let inner = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(8)
        .margin_end(8)
        .build();
    let is_offline_pinned = ctx.offline.is_album_pinned(&album.id);
    let offline_tip = super::super::offline_ui::album_offline_detail(&ctx, &album.id);
    inner.append(&cover_thumb(ctx, album));
    inner.append(&text_column(album, current_user));
    let trailing = trailing_box(album);
    if let Some(tip) = offline_tip {
        let badge = gtk::Image::builder()
            .icon_name("folder-download-symbolic")
            .pixel_size(14)
            .tooltip_text(&tip)
            .css_classes(["dim-label"])
            .build();
        trailing.prepend(&badge);
    }
    inner.append(&trailing);
    let row = gtk::ListBoxRow::builder()
        .activatable(true)
        .child(&inner)
        .build();
    let (id, name) = (album.id.clone(), album.album_name.clone());
    row.connect_activate(move |_| on_click(&id, name.clone()));
    if let Some((share, actions)) = menu {
        attach_menu_to_widget(&row, album, share, actions, is_offline_pinned);
    }
    row
}

fn cover_thumb(ctx: Arc<AppContext>, album: &LibraryAlbum) -> gtk::Frame {
    let frame = gtk::Frame::builder()
        .width_request(THUMB_SIZE)
        .height_request(THUMB_SIZE)
        .overflow(gtk::Overflow::Hidden)
        .valign(gtk::Align::Center)
        .build();
    match album.thumbnail_asset_id.clone() {
        Some(thumb_id) => {
            let picture = gtk::Picture::builder()
                .content_fit(gtk::ContentFit::Cover)
                .can_shrink(true)
                .width_request(THUMB_SIZE)
                .height_request(THUMB_SIZE)
                .build();
            frame.set_child(Some(&picture));
            spawn_thumbnail(ctx, thumb_id, picture);
        }
        None => {
            let icon = gtk::Image::builder()
                .icon_name("folder-pictures-symbolic")
                .pixel_size(20)
                .css_classes(["dim-label"])
                .build();
            frame.set_child(Some(&icon));
        }
    }
    frame
}

fn text_column(album: &LibraryAlbum, current_user: &str) -> gtk::Box {
    let col = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .hexpand(true)
        .valign(gtk::Align::Center)
        .build();
    let title = gtk::Label::builder()
        .label(&album.album_name)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["heading"])
        .build();
    let meta = row_subtitle(album, current_user);
    let sub = gtk::Label::builder()
        .label(meta)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["caption", "dim-label"])
        .build();
    col.append(&title);
    col.append(&sub);
    if !album.description.trim().is_empty() {
        let desc = gtk::Label::builder()
            .label(album.description.trim())
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["caption"])
            .build();
        col.append(&desc);
    }
    col
}

fn trailing_box(album: &LibraryAlbum) -> gtk::Box {
    let box_ = gtk::Box::builder()
        .spacing(6)
        .valign(gtk::Align::Center)
        .build();
    if album.is_pinned {
        box_.append(
            &gtk::Image::builder()
                .icon_name("mimick-pin-symbolic")
                .tooltip_text(gettext("Pinned"))
                .css_classes(["dim-label"])
                .build(),
        );
    }
    let count = gtk::Label::builder()
        .label(fill(
            ngettext("{n} item", "{n} items", plural_n(album.asset_count)),
            &[("n", &album.asset_count.to_string())],
        ))
        .css_classes(["caption", "dim-label"])
        .build();
    box_.append(&count);
    box_
}

fn row_subtitle(album: &LibraryAlbum, current_user: &str) -> String {
    let mut parts = Vec::new();
    if !current_user.is_empty() {
        if album.owner_id() == current_user {
            if album.is_shared() {
                parts.push(gettext("Shared"));
            } else {
                parts.push(gettext("Owned"));
            }
        } else {
            let owner = album
                .album_users
                .iter()
                .find(|u| u.role == "owner")
                .map(|u| u.user.name.trim())
                .filter(|n| !n.is_empty());
            match owner {
                Some(name) => parts.push(name.to_string()),
                None => parts.push(gettext("Shared with you")),
            }
        }
    }
    if let Some(range) = date_range(album.start_date.as_deref(), album.end_date.as_deref()) {
        parts.push(range);
    }
    parts.join(" · ")
}

fn date_range(start: Option<&str>, end: Option<&str>) -> Option<String> {
    let fmt = |iso: &str| iso.get(..10).map(str::to_string);
    match (start.and_then(fmt), end.and_then(fmt)) {
        (Some(s), Some(e)) if s != e => Some(format!("{s} – {e}")),
        (Some(s), _) => Some(s),
        (None, Some(e)) => Some(e),
        (None, None) => None,
    }
}

pub(super) fn list_box() -> gtk::ListBox {
    gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build()
}

pub(super) fn menu_label(album: &LibraryAlbum, action: AlbumAction) -> String {
    match action {
        AlbumAction::TogglePin if album.is_pinned => gettext("Unpin Album"),
        AlbumAction::TogglePin => gettext("Pin Album"),
        _ => String::new(),
    }
}

pub(super) fn section_heading(title: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(title)
        .xalign(0.0)
        .css_classes(vec!["title-3".to_string()])
        .build()
}

pub(super) fn flow_grid() -> gtk::FlowBox {
    gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .max_children_per_line(20)
        .min_children_per_line(2)
        .row_spacing(12)
        .column_spacing(8)
        .homogeneous(true)
        .halign(gtk::Align::Start)
        .build()
}

pub(super) fn items_widget(
    list_mode: bool,
    albums: &[&LibraryAlbum],
    ctx: &Arc<AppContext>,
    current_user: &str,
    on_click: &AlbumClick,
    menu_for: &dyn Fn(&LibraryAlbum) -> Option<TileMenu>,
) -> gtk::Widget {
    if list_mode {
        let lb = list_box();
        for album in albums {
            lb.append(&build_list_row(
                ctx.clone(),
                album,
                current_user,
                on_click.clone(),
                menu_for(album),
            ));
        }
        return lb.upcast();
    }
    let grid = flow_grid();
    for album in albums {
        let is_offline_pinned = ctx.offline.is_album_pinned(&album.id);
        let widget = super::tile::album_tile(ctx.clone(), album, on_click.clone());
        if let Some((share, actions)) = menu_for(album) {
            attach_menu_to_widget(&widget, album, share, actions, is_offline_pinned);
        }
        grid.insert(&widget, -1);
    }
    grid.upcast()
}
