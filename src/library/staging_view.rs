//! Staging view for files opened via "Open With" or the `--upload` CLI flag.
//!
//! Presents staged local files in a responsive Libadwaita window with library-like
//! click-to-preview, toggleable selection mode, file-size badges, album & optional
//! location pickers, drag-and-drop overlay, and a post-upload completion state.

use gettextrs::gettext;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gtk::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

use crate::app_context::AppContext;
use crate::config::FixedLocation;
use crate::library::style;

mod actions;
mod album_picker;
mod layout;
mod model_helpers;
mod preview;

pub(crate) use album_picker::show_album_picker;

use actions::{
    append_paths, open_add_files_dialog, pick_destination_album, pick_staging_location,
    remove_selected, run_upload, show_tile_menu, sync_ui_state, toggle_select_all,
};
use layout::{ContentParts, FooterParts, HeaderParts, build_content, build_footer, build_header};
use preview::present_preview;

struct StagingUi {
    pub window: adw::ApplicationWindow,
    pub ctx: Arc<AppContext>,
    pub header: HeaderParts,
    pub content: ContentParts,
    pub footer: FooterParts,
    pub narrow: Rc<Cell<bool>>,
    pub target_album: RefCell<Option<(String, String)>>,
    pub target_location: RefCell<Option<FixedLocation>>,
    pub uploading: Cell<bool>,
}

/// Build and present the staging window populated with the given file paths.
///
/// When `auto_upload` is true (the `--upload` Desktop Action), an album
/// picker dialog is presented immediately after the window opens.
pub fn build_staging_window(
    app: &adw::Application,
    ctx: Arc<AppContext>,
    files: Vec<PathBuf>,
    auto_upload: bool,
    startup_id: Option<&str>,
) {
    style::ensure_registered();
    crate::library::register_app_icons();

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title(gettext("Upload to Immich"))
        .name("mimick-staging-window")
        .default_width(920)
        .default_height(640)
        .width_request(360)
        .height_request(420)
        .build();

    let ui = build_ui(&window, ctx);
    connect_all(&ui);
    append_paths(&ui, files, true);
    present_window(&ui, auto_upload, startup_id);
}

fn build_ui(window: &adw::ApplicationWindow, ctx: Arc<AppContext>) -> Rc<StagingUi> {
    let narrow = Rc::new(Cell::new(false));
    let header = build_header();
    let content = build_content(&ctx, &header.select_toggle, narrow.clone());
    let footer = build_footer();

    let toolbar = adw::ToolbarView::builder().content(&content.toasts).build();
    toolbar.add_top_bar(&header.bar);
    toolbar.add_bottom_bar(&footer.root);
    window.set_content(Some(&toolbar));

    Rc::new(StagingUi {
        window: window.clone(),
        ctx,
        header,
        content,
        footer,
        narrow,
        target_album: RefCell::new(None),
        target_location: RefCell::new(None),
        uploading: Cell::new(false),
    })
}

fn connect_all(ui: &Rc<StagingUi>) {
    setup_narrow_breakpoint(ui);
    connect_header_buttons(ui);
    connect_footer_buttons(ui);
    connect_grid_interactions(ui);
    connect_drop_target(ui);
    connect_shortcuts(ui);
    connect_offline_banner(ui);
}

fn present_window(ui: &Rc<StagingUi>, auto_upload: bool, startup_id: Option<&str>) {
    if let Some(id) = startup_id {
        ui.window.set_startup_id(id);
    }
    ui.window.present();
    if auto_upload && ui.content.grid.model.n_items() > 0 {
        let ui_auto = ui.clone();
        glib::idle_add_local_once(move || pick_destination_album(&ui_auto));
    }
}

/// Adapt grid density and footer orientation at the 600sp narrow breakpoint (360×720 phones).
fn setup_narrow_breakpoint(ui: &Rc<StagingUi>) {
    let bp = adw::Breakpoint::new(
        adw::BreakpointCondition::parse("max-width: 600sp").expect("valid breakpoint condition"),
    );
    let ui_apply = Rc::downgrade(ui);
    bp.connect_apply(move |_| {
        if let Some(ui) = ui_apply.upgrade() {
            apply_narrow(&ui, true);
        }
    });
    let ui_unapply = Rc::downgrade(ui);
    bp.connect_unapply(move |_| {
        if let Some(ui) = ui_unapply.upgrade() {
            apply_narrow(&ui, false);
        }
    });
    ui.window.add_breakpoint(bp);
}

fn apply_narrow(ui: &StagingUi, is_narrow: bool) {
    ui.narrow.set(is_narrow);
    ui.content.grid.canvas.set_narrow(is_narrow);
    let orientation = if is_narrow {
        gtk::Orientation::Vertical
    } else {
        gtk::Orientation::Horizontal
    };
    ui.footer.root.set_orientation(orientation);
    ui.footer.upload_btn.set_hexpand(is_narrow);
}

fn connect_header_buttons(ui: &Rc<StagingUi>) {
    let ui_add = ui.clone();
    ui.header
        .add_btn
        .connect_clicked(move |_| open_add_files_dialog(&ui_add));
    let ui_empty = ui.clone();
    ui.content
        .empty_add_btn
        .connect_clicked(move |_| open_add_files_dialog(&ui_empty));
    let ui_done_add = ui.clone();
    ui.content
        .done_add_btn
        .connect_clicked(move |_| open_add_files_dialog(&ui_done_add));
    let win_close = ui.window.clone();
    ui.content
        .done_close_btn
        .connect_clicked(move |_| win_close.close());

    let ui_sel = ui.clone();
    ui.header.select_toggle.connect_toggled(move |toggle| {
        if !toggle.is_active() {
            ui_sel.content.grid.selection.unselect_all();
        }
        sync_ui_state(&ui_sel);
    });
    let ui_all = ui.clone();
    ui.header
        .select_all_btn
        .connect_clicked(move |_| toggle_select_all(&ui_all));
    let ui_rm = ui.clone();
    ui.header
        .remove_btn
        .connect_clicked(move |_| remove_selected(&ui_rm));
}

fn connect_footer_buttons(ui: &Rc<StagingUi>) {
    let ui_alb = ui.clone();
    ui.footer
        .album_btn
        .connect_clicked(move |_| pick_destination_album(&ui_alb));
    let ui_alb_clr = ui.clone();
    ui.footer.album_clear_btn.connect_clicked(move |_| {
        *ui_alb_clr.target_album.borrow_mut() = None;
        sync_ui_state(&ui_alb_clr);
    });

    let ui_loc = ui.clone();
    ui.footer
        .location_btn
        .connect_clicked(move |_| pick_staging_location(&ui_loc));
    let ui_loc_clr = ui.clone();
    ui.footer.location_clear_btn.connect_clicked(move |_| {
        *ui_loc_clr.target_location.borrow_mut() = None;
        sync_ui_state(&ui_loc_clr);
    });

    let ui_up = ui.clone();
    ui.footer
        .upload_btn
        .connect_clicked(move |_| run_upload(&ui_up));
}

fn connect_grid_interactions(ui: &Rc<StagingUi>) {
    let ui_sel = ui.clone();
    ui.content
        .grid
        .selection
        .connect_selection_changed(move |_, _, _| sync_ui_state(&ui_sel));

    let ui_act = ui.clone();
    ui.content
        .grid
        .canvas
        .set_activate_handler(move |idx| present_preview(&ui_act, idx));

    let ui_ctx = ui.clone();
    *ui.content.grid.context_menu_handler.borrow_mut() = Some(Box::new(move |idx, x, y| {
        show_tile_menu(&ui_ctx, idx, x, y)
    }));
}

fn connect_drop_target(ui: &Rc<StagingUi>) {
    let drop_target = gtk::DropTarget::new(
        gtk::gdk::FileList::static_type(),
        gtk::gdk::DragAction::COPY,
    );
    let overlay_in = ui.content.drop_overlay.clone();
    drop_target.connect_enter(move |target, _, _| {
        if target.current_drop().is_some_and(|d| d.drag().is_some()) {
            return gtk::gdk::DragAction::empty();
        }
        overlay_in.set_reveal_child(true);
        gtk::gdk::DragAction::COPY
    });
    let overlay_out = ui.content.drop_overlay.clone();
    drop_target.connect_leave(move |_| overlay_out.set_reveal_child(false));

    let ui_drop = ui.clone();
    drop_target.connect_drop(move |target, value, _, _| {
        ui_drop.content.drop_overlay.set_reveal_child(false);
        if target.current_drop().is_some_and(|d| d.drag().is_some()) {
            return false;
        }
        let Ok(file_list) = value.get::<gtk::gdk::FileList>() else {
            return false;
        };
        let paths: Vec<PathBuf> = file_list
            .files()
            .iter()
            .filter_map(gtk::gio::prelude::FileExt::path)
            .collect();
        if !paths.is_empty() {
            append_paths(&ui_drop, paths, true);
        }
        true
    });
    ui.window.add_controller(drop_target);
}

fn connect_shortcuts(ui: &Rc<StagingUi>) {
    let keys = gtk::EventControllerKey::new();
    let ui_keys = ui.clone();
    keys.connect_key_pressed(move |_, key, _, mods| handle_shortcut(&ui_keys, key, mods));
    ui.window.add_controller(keys);
}

fn handle_shortcut(
    ui: &Rc<StagingUi>,
    key: gtk::gdk::Key,
    mods: gtk::gdk::ModifierType,
) -> glib::Propagation {
    let ctrl = mods.contains(gtk::gdk::ModifierType::CONTROL_MASK);
    match key {
        gtk::gdk::Key::o | gtk::gdk::Key::O if ctrl => open_add_files_dialog(ui),
        gtk::gdk::Key::a | gtk::gdk::Key::A if ctrl => toggle_select_all(ui),
        gtk::gdk::Key::Return | gtk::gdk::Key::KP_Enter if ctrl => run_upload(ui),
        gtk::gdk::Key::Delete | gtk::gdk::Key::BackSpace => remove_selected(ui),
        gtk::gdk::Key::Escape if ui.header.select_toggle.is_active() => {
            ui.header.select_toggle.set_active(false);
        }
        _ => return glib::Propagation::Proceed,
    }
    glib::Propagation::Stop
}

fn connect_offline_banner(ui: &Rc<StagingUi>) {
    let mut rx = ui.ctx.offline.subscribe();
    let banner = ui.content.offline_banner.downgrade();
    glib::MainContext::default().spawn_local(async move {
        while rx.changed().await.is_ok() {
            let Some(banner) = banner.upgrade() else {
                break;
            };
            banner.set_revealed(rx.borrow_and_update().is_offline());
        }
    });
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::PathBuf;

    use gtk::prelude::ObjectExt;

    use super::model_helpers::{
        build_staging_assets, header_subtitle, partition_incoming, upload_button_label,
    };

    #[test]
    fn build_staging_assets_filters_unsupported() {
        let files = vec![
            PathBuf::from("/tmp/photo.jpg"),
            PathBuf::from("/tmp/document.pdf"),
            PathBuf::from("/tmp/video.mp4"),
            PathBuf::from("/tmp/readme.txt"),
        ];
        let assets = build_staging_assets(&files);
        assert_eq!(assets.len(), 2);
        assert_eq!(assets[0].property::<String>("filename"), "photo.jpg");
        assert_eq!(assets[1].property::<String>("filename"), "video.mp4");
    }

    #[test]
    fn build_staging_assets_sets_asset_type() {
        let files = vec![
            PathBuf::from("/tmp/photo.png"),
            PathBuf::from("/tmp/clip.mkv"),
        ];
        let assets = build_staging_assets(&files);
        assert_eq!(assets.len(), 2);
        assert_eq!(assets[0].property::<String>("asset-type"), "IMAGE");
        assert_eq!(assets[1].property::<String>("asset-type"), "VIDEO");
    }

    #[test]
    fn partition_incoming_deduplicates_and_counts_unsupported() {
        let existing: HashSet<String> = ["/tmp/already.jpg".to_string()].into_iter().collect();
        let incoming = vec![
            PathBuf::from("/tmp/already.jpg"),
            PathBuf::from("/tmp/new.jpg"),
            PathBuf::from("/tmp/new.jpg"),
            PathBuf::from("/tmp/notes.txt"),
        ];
        let (accepted, unsupported, duplicates) = partition_incoming(incoming, &existing);
        assert_eq!(accepted, vec![PathBuf::from("/tmp/new.jpg")]);
        assert_eq!(unsupported, 1);
        assert_eq!(duplicates, 2);
    }

    #[test]
    fn subtitle_and_button_labels_reflect_selection_and_state() {
        assert_eq!(header_subtitle(0, 0, 0), "No files staged");
        assert_eq!(header_subtitle(0, 3, 0), "3 files");
        assert_eq!(header_subtitle(2, 5, 0), "2 of 5 selected");
        assert_eq!(upload_button_label(0, 3, false), "Upload 3 Files");
        assert_eq!(upload_button_label(2, 5, false), "Upload 2 Selected");
        assert_eq!(upload_button_label(2, 5, true), "Queuing…");
    }
}
