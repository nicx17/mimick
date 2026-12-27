//! Context-menu actions, icon lookup, and popup wiring for album tiles and rows.

use std::rc::Rc;

use gettextrs::gettext;
use gtk::prelude::*;

use crate::api_client::LibraryAlbum;
use crate::i18n::gettext_noop;
use crate::library::context_menu::{Menu, connect_context_menu, menu_key};

use super::{AlbumAction, AlbumShare, list};

const ACTION_ICONS: [(AlbumAction, &str); 9] = [
    (AlbumAction::TogglePin, "mimick-pin-symbolic"),
    (AlbumAction::ToggleOffline, "folder-download-symbolic"),
    (AlbumAction::Share, "mimick-share-symbolic"),
    (AlbumAction::CreateLink, "insert-link-symbolic"),
    (AlbumAction::Rename, "document-edit-symbolic"),
    (AlbumAction::EditDescription, "format-justify-left-symbolic"),
    (AlbumAction::Leave, "system-log-out-symbolic"),
    (AlbumAction::Download, "mimick-download-symbolic"),
    (AlbumAction::Delete, "user-trash-symbolic"),
];

pub(super) const OWN_ALBUM_ACTIONS: &[(&str, AlbumAction)] = &[
    (gettext_noop("Pin Album"), AlbumAction::TogglePin),
    (
        gettext_noop("Make Available Offline"),
        AlbumAction::ToggleOffline,
    ),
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

pub(super) const SHARED_ALBUM_ACTIONS: &[(&str, AlbumAction)] = &[
    (gettext_noop("Pin Album"), AlbumAction::TogglePin),
    (
        gettext_noop("Make Available Offline"),
        AlbumAction::ToggleOffline,
    ),
    (gettext_noop("Download"), AlbumAction::Download),
    (gettext_noop("Leave Album…"), AlbumAction::Leave),
];

fn action_icon(action: AlbumAction) -> &'static str {
    ACTION_ICONS
        .iter()
        .find(|(item, _)| *item == action)
        .map_or("view-more-symbolic", |(_, icon)| icon)
}

#[cfg(test)]
pub(super) fn tile_actions(
    album: &LibraryAlbum,
    current_user: &str,
    pin_supported: bool,
) -> Option<Vec<(&'static str, AlbumAction)>> {
    tile_actions_for_state(album, current_user, pin_supported, false, false)
}

pub(super) fn tile_actions_for_state(
    album: &LibraryAlbum,
    current_user: &str,
    pin_supported: bool,
    offline_mode: bool,
    is_offline_pinned: bool,
) -> Option<Vec<(&'static str, AlbumAction)>> {
    if offline_mode {
        return is_offline_pinned.then(|| {
            vec![(
                gettext_noop("Remove Offline Copy"),
                AlbumAction::ToggleOffline,
            )]
        });
    }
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

pub(in crate::library) fn attach_menu_to_widget(
    widget: &impl IsA<gtk::Widget>,
    album: &LibraryAlbum,
    share: AlbumShare,
    actions: Vec<(&'static str, AlbumAction)>,
    is_offline_pinned: bool,
) {
    let (weak, album) = (widget.downgrade(), album.clone());
    let open = Rc::new(move |x, y| {
        if let Some(w) = weak.upgrade() {
            show_tile_menu(
                w.upcast_ref(),
                &album,
                &share,
                &actions,
                is_offline_pinned,
                x,
                y,
            );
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
    is_offline_pinned: bool,
    x: f64,
    y: f64,
) {
    let menu = Menu::new(widget, x, y);
    for &(raw_label, action) in actions {
        let destructive = matches!(action, AlbumAction::Delete | AlbumAction::Leave);
        let label = match action {
            AlbumAction::TogglePin => list::menu_label(album, action),
            AlbumAction::ToggleOffline if is_offline_pinned => gettext("Remove Offline Copy"),
            AlbumAction::ToggleOffline => gettext("Make Available Offline"),
            _ => gettext(raw_label),
        };
        let (share, album) = (share.clone(), album.clone());
        menu.add_with_icon(action_icon(action), &label, destructive, move || {
            share(album.clone(), action)
        });
    }
    menu.popup();
}
