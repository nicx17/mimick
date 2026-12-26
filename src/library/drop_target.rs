use gettextrs::gettext;
use std::rc::Rc;

use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::library::staging_view;

use super::{LibraryWindowUi, state::LibrarySource, upload_picker};

/// Build a drop overlay widget and wrap `content` in a `gtk::Overlay`.
pub(super) fn build_drop_overlay(content: gtk::Box) -> (gtk::Overlay, gtk::Revealer) {
    let drop_icon = gtk::Image::builder()
        .icon_name("document-send-symbolic")
        .pixel_size(48)
        .halign(gtk::Align::Center)
        .build();
    let drop_label = gtk::Label::builder()
        .label(gettext("Drop files to upload"))
        .halign(gtk::Align::Center)
        .build();
    let inner = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .vexpand(true)
        .build();
    inner.append(&drop_icon);
    inner.append(&drop_label);

    let drop_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .halign(gtk::Align::Fill)
        .valign(gtk::Align::Fill)
        .vexpand(true)
        .hexpand(true)
        .css_classes(["mimick-drop-overlay"])
        .build();
    drop_box.append(&inner);

    let revealer = gtk::Revealer::builder()
        .transition_type(gtk::RevealerTransitionType::Crossfade)
        .transition_duration(180)
        .reveal_child(false)
        .can_target(false)
        .vexpand(true)
        .hexpand(true)
        .child(&drop_box)
        .build();
    let overlay = gtk::Overlay::builder().build();
    overlay.set_child(Some(&content));
    overlay.add_overlay(&revealer);
    (overlay, revealer)
}

pub(super) fn connect_drop_target(ui: Rc<LibraryWindowUi>) {
    let drop_target = gtk::DropTarget::new(
        gtk::gdk::FileList::static_type(),
        gtk::gdk::DragAction::COPY,
    );

    let weak_enter = Rc::downgrade(&ui);
    drop_target.connect_enter(move |target, _x, _y| {
        if is_internal_drag(target) {
            return gtk::gdk::DragAction::empty();
        }
        if let Some(ui_enter) = weak_enter.upgrade() {
            ui_enter.drop_overlay.set_reveal_child(true);
        }
        gtk::gdk::DragAction::COPY
    });

    let weak_leave = Rc::downgrade(&ui);
    drop_target.connect_leave(move |_target| {
        if let Some(ui_leave) = weak_leave.upgrade() {
            ui_leave.drop_overlay.set_reveal_child(false);
        }
    });

    let weak_drop = Rc::downgrade(&ui);
    drop_target.connect_drop(move |target, value, _x, _y| {
        let Some(ui_drop) = weak_drop.upgrade() else {
            return false;
        };
        ui_drop.drop_overlay.set_reveal_child(false);
        if is_internal_drag(target) {
            return false;
        }
        handle_drop(&ui_drop, value)
    });

    ui.window.add_controller(drop_target);
}

pub(super) fn setup_album_drop_target(
    ui: &Rc<LibraryWindowUi>,
    row: &gtk::ListBoxRow,
    album_id: String,
    album_name: String,
) {
    let row_drop = gtk::DropTarget::new(
        gtk::gdk::FileList::static_type(),
        gtk::gdk::DragAction::COPY,
    );
    let row_enter = row.clone();
    row_drop.connect_enter(move |target, _x, _y| {
        if is_internal_drag(target) {
            return gtk::gdk::DragAction::empty();
        }
        row_enter.add_css_class("mimick-album-drop-hover");
        gtk::gdk::DragAction::COPY
    });
    let row_leave = row.clone();
    row_drop.connect_leave(move |_target| {
        row_leave.remove_css_class("mimick-album-drop-hover");
    });
    let row_ref = row.clone();
    let weak_drop = Rc::downgrade(ui);
    row_drop.connect_drop(move |target, value, _x, _y| {
        row_ref.remove_css_class("mimick-album-drop-hover");
        if is_internal_drag(target) {
            return false;
        }
        let Some(ui_drop) = weak_drop.upgrade() else {
            return false;
        };
        drop_files_into_album(&ui_drop, value, &album_id, &album_name)
    });
    row.add_controller(row_drop);
}

fn is_internal_drag(target: &gtk::DropTarget) -> bool {
    target.current_drop().is_some_and(|d| d.drag().is_some())
}

fn extract_supported_drop_paths(value: &gtk::glib::Value) -> Option<Vec<std::path::PathBuf>> {
    let file_list = value.get::<gtk::gdk::FileList>().ok()?;
    let paths = file_list
        .files()
        .iter()
        .filter_map(gtk::gio::prelude::FileExt::path)
        .filter(|p| crate::media_kinds::is_supported_path(p))
        .collect();
    Some(paths)
}

fn handle_drop(ui: &LibraryWindowUi, value: &gtk::glib::Value) -> bool {
    let Some(paths) = extract_supported_drop_paths(value) else {
        return false;
    };
    if paths.is_empty() {
        show_unsupported_drop_toast(ui);
        return true;
    }

    let album = match ui.ctx.library_state.lock().source.clone() {
        LibrarySource::Album { id, name }
        | LibrarySource::AlbumLocal { id, name }
        | LibrarySource::AlbumUnified { id, name } => Some((id, name)),
        _ => None,
    };

    if let Some(album) = album {
        handle_album_drop_upload(ui, album, paths);
    } else {
        handle_library_drop_upload(ui, paths);
    }
    true
}

fn drop_files_into_album(
    ui: &LibraryWindowUi,
    value: &glib::Value,
    album_id: &str,
    album_name: &str,
) -> bool {
    let Some(paths) = extract_supported_drop_paths(value) else {
        return false;
    };
    if paths.is_empty() {
        show_unsupported_drop_toast(ui);
        return true;
    }
    handle_album_drop_upload(ui, (album_id.to_string(), album_name.to_string()), paths);
    true
}

pub(super) fn show_unsupported_drop_toast(ui: &LibraryWindowUi) {
    let toast = libadwaita::Toast::new(&gettext("No supported media files in drop"));
    if let Some(overlay) = ui
        .window
        .content()
        .and_then(|w| w.first_child())
        .and_downcast::<libadwaita::ToastOverlay>()
    {
        overlay.add_toast(toast);
    } else {
        log::info!("No supported media files in drop");
    }
}

pub(super) fn handle_album_drop_upload(
    ui: &LibraryWindowUi,
    album: (String, String),
    paths: Vec<std::path::PathBuf>,
) {
    let count = paths.len();
    upload_picker::spawn_enqueue_with_callback(
        ui.ctx.clone(),
        Some(album.clone()),
        paths,
        move |queued, _skipped| {
            log::info!(
                "Drop upload to album '{}': queued {}/{} file(s)",
                album.1,
                queued,
                count
            );
        },
    );
}

fn handle_library_drop_upload(ui: &LibraryWindowUi, paths: Vec<std::path::PathBuf>) {
    let count = paths.len();
    let ctx_for_album = ui.ctx.clone();
    let window_for_album = ui.window.clone();
    let paths_for_album = paths.clone();

    upload_picker::spawn_enqueue_with_callback(
        ui.ctx.clone(),
        None,
        paths,
        move |queued, _skipped| {
            log::info!(
                "Drop upload to library: queued {}/{} file(s)",
                queued,
                count
            );
            if queued > 0 {
                staging_view::show_album_picker(window_for_album, ctx_for_album, paths_for_album);
            }
        },
    );
}
