//! Quick local preview dialog for files in the staging view.

use crate::i18n::fill;
use gettextrs::gettext;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;

use crate::library::asset_object::AssetObject;
use crate::library::download::open_with_chooser;
use crate::library::load_texture_oriented;

use super::StagingUi;
use super::actions::remove_single;

struct PreviewState {
    ui: Rc<StagingUi>,
    dialog: adw::Dialog,
    title: adw::WindowTitle,
    stack: gtk::Stack,
    picture: gtk::Picture,
    video_page: adw::StatusPage,
    select_btn: gtk::ToggleButton,
    prev_btn: gtk::Button,
    next_btn: gtk::Button,
    index: Cell<u32>,
    generation: Cell<u32>,
    syncing_select: Cell<bool>,
}

/// Open a quick preview sheet for staged item `index` with Prev/Next navigation.
pub(super) fn present_preview(ui: &Rc<StagingUi>, index: u32) {
    if index >= ui.content.grid.model.n_items() {
        return;
    }
    let state = build_preview_dialog(ui, index);
    connect_preview_controls(&state);
    render_current(&state);
    state.dialog.present(Some(&ui.window));
}

fn build_preview_dialog(ui: &Rc<StagingUi>, initial: u32) -> Rc<PreviewState> {
    let title = adw::WindowTitle::new("", "");
    let header = adw::HeaderBar::builder().title_widget(&title).build();
    let select_btn = gtk::ToggleButton::builder()
        .icon_name("object-select-symbolic")
        .tooltip_text(gettext("Select for upload"))
        .build();
    let open_btn = gtk::Button::builder()
        .icon_name("document-open-symbolic")
        .tooltip_text(gettext("Open in external app"))
        .build();
    let remove_btn = gtk::Button::builder()
        .icon_name("user-trash-symbolic")
        .tooltip_text(gettext("Remove from upload"))
        .css_classes(["destructive-action"])
        .build();
    header.pack_start(&select_btn);
    header.pack_end(&remove_btn);
    header.pack_end(&open_btn);

    let (stack, picture, video_page, video_open_btn) = build_preview_stack();
    let (nav_bar, prev_btn, next_btn) = build_nav_bar();

    let toolbar = adw::ToolbarView::builder().content(&stack).build();
    toolbar.add_top_bar(&header);
    toolbar.add_bottom_bar(&nav_bar);

    let dialog = adw::Dialog::builder()
        .content_width(760)
        .content_height(620)
        .child(&toolbar)
        .build();

    let state = Rc::new(PreviewState {
        ui: ui.clone(),
        dialog,
        title,
        stack,
        picture,
        video_page,
        select_btn,
        prev_btn,
        next_btn,
        index: Cell::new(initial),
        generation: Cell::new(0),
        syncing_select: Cell::new(false),
    });
    wire_header_buttons(&state, &open_btn, &video_open_btn, &remove_btn);
    state
}

fn build_preview_stack() -> (gtk::Stack, gtk::Picture, adw::StatusPage, gtk::Button) {
    let spinner = gtk::Spinner::builder()
        .spinning(true)
        .width_request(32)
        .height_request(32)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    let picture = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Contain)
        .can_shrink(true)
        .hexpand(true)
        .vexpand(true)
        .margin_top(8)
        .margin_bottom(8)
        .margin_start(8)
        .margin_end(8)
        .build();
    let video_open_btn = gtk::Button::builder()
        .label(gettext("Open in External Player"))
        .halign(gtk::Align::Center)
        .css_classes(["pill"])
        .build();
    let video_page = adw::StatusPage::builder()
        .icon_name("mimick-video-symbolic")
        .title(gettext("Video File"))
        .child(&video_open_btn)
        .build();
    let error_page = adw::StatusPage::builder()
        .icon_name("image-missing-symbolic")
        .title(gettext("Preview Unavailable"))
        .build();

    let stack = gtk::Stack::builder().vexpand(true).hexpand(true).build();
    stack.add_named(&spinner, Some("loading"));
    stack.add_named(&picture, Some("image"));
    stack.add_named(&video_page, Some("video"));
    stack.add_named(&error_page, Some("error"));
    (stack, picture, video_page, video_open_btn)
}

fn build_nav_bar() -> (gtk::Box, gtk::Button, gtk::Button) {
    let prev_btn = gtk::Button::builder()
        .icon_name("go-previous-symbolic")
        .tooltip_text(gettext("Previous file"))
        .build();
    let next_btn = gtk::Button::builder()
        .icon_name("go-next-symbolic")
        .tooltip_text(gettext("Next file"))
        .build();
    let bar = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .halign(gtk::Align::Center)
        .margin_top(8)
        .margin_bottom(8)
        .build();
    bar.append(&prev_btn);
    bar.append(&next_btn);
    (bar, prev_btn, next_btn)
}

fn wire_header_buttons(
    state: &Rc<PreviewState>,
    open_btn: &gtk::Button,
    video_open_btn: &gtk::Button,
    remove_btn: &gtk::Button,
) {
    let open_current = {
        let state = state.clone();
        move || {
            if let Some(item) = current_asset(&state) {
                let path = PathBuf::from(item.local_path());
                open_with_chooser(&state.ui.window, &path);
            }
        }
    };
    let open_a = open_current.clone();
    open_btn.connect_clicked(move |_| open_a());
    video_open_btn.connect_clicked(move |_| open_current());

    let state_rm = state.clone();
    remove_btn.connect_clicked(move |_| {
        let Some(item) = current_asset(&state_rm) else {
            return;
        };
        remove_single(&state_rm.ui, &item.id());
        let total = state_rm.ui.content.grid.model.n_items();
        if total == 0 {
            state_rm.dialog.close();
            return;
        }
        state_rm.index.set(state_rm.index.get().min(total - 1));
        render_current(&state_rm);
    });
}

fn connect_preview_controls(state: &Rc<PreviewState>) {
    let st_prev = state.clone();
    state.prev_btn.connect_clicked(move |_| step(&st_prev, -1));
    let st_next = state.clone();
    state.next_btn.connect_clicked(move |_| step(&st_next, 1));

    let st_sel = state.clone();
    state.select_btn.connect_toggled(move |btn| {
        if st_sel.syncing_select.get() {
            return;
        }
        let idx = st_sel.index.get();
        let sel = &st_sel.ui.content.grid.selection;
        if btn.is_active() {
            st_sel.ui.header.select_toggle.set_active(true);
            sel.select_item(idx, false);
        } else {
            sel.unselect_item(idx);
        }
    });

    let keys = gtk::EventControllerKey::new();
    let st_keys = state.clone();
    keys.connect_key_pressed(move |_, key, _, _| match key {
        gtk::gdk::Key::Left => {
            step(&st_keys, -1);
            glib::Propagation::Stop
        }
        gtk::gdk::Key::Right => {
            step(&st_keys, 1);
            glib::Propagation::Stop
        }
        _ => glib::Propagation::Proceed,
    });
    state.dialog.add_controller(keys);
}

fn step(state: &Rc<PreviewState>, delta: i32) {
    let total = state.ui.content.grid.model.n_items();
    if total == 0 {
        return;
    }
    let next = (state.index.get() as i32 + delta).clamp(0, total as i32 - 1) as u32;
    if next != state.index.get() {
        state.index.set(next);
        render_current(state);
    }
}

fn current_asset(state: &PreviewState) -> Option<AssetObject> {
    state
        .ui
        .content
        .grid
        .model
        .item(state.index.get())
        .and_downcast::<AssetObject>()
}

fn render_current(state: &Rc<PreviewState>) {
    let total = state.ui.content.grid.model.n_items();
    let Some(item) = current_asset(state) else {
        state.dialog.close();
        return;
    };
    let idx = state.index.get();
    state.prev_btn.set_sensitive(idx > 0);
    state.next_btn.set_sensitive(idx + 1 < total);

    state.syncing_select.set(true);
    state
        .select_btn
        .set_active(state.ui.content.grid.selection.is_selected(idx));
    state.syncing_select.set(false);

    let size_text = glib::format_size(item.file_size());
    let subtitle = fill(
        gettext("{pos} of {total} · {size}"),
        &[
            ("pos", &(idx + 1).to_string()),
            ("total", &total.to_string()),
            ("size", size_text.as_str()),
        ],
    );
    state.title.set_title(&item.filename());
    state.title.set_subtitle(&subtitle);

    let generation = state.generation.get().wrapping_add(1);
    state.generation.set(generation);
    if item.asset_type() == "VIDEO" {
        state.video_page.set_description(Some(&item.filename()));
        state.stack.set_visible_child_name("video");
        return;
    }
    load_preview_image(state, PathBuf::from(item.local_path()), generation);
}

fn load_preview_image(state: &Rc<PreviewState>, path: PathBuf, generation: u32) {
    state.picture.set_paintable(gtk::gdk::Paintable::NONE);
    state.stack.set_visible_child_name("loading");
    let weak = Rc::downgrade(state);
    glib::MainContext::default().spawn_local(async move {
        let texture = load_texture_oriented(&path).await;
        let Some(state) = weak.upgrade() else {
            return;
        };
        if state.generation.get() != generation {
            return;
        }
        match texture {
            Some(tex) => {
                state.picture.set_paintable(Some(&tex));
                state.stack.set_visible_child_name("image");
            }
            None => state.stack.set_visible_child_name("error"),
        }
    });
}
