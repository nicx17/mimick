//! Libadwaita layout builders for the Upload Staging window.

use gettextrs::gettext;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gtk::prelude::*;
use libadwaita as adw;

use crate::app_context::AppContext;
use crate::library::drop_target::build_drop_overlay;
use crate::library::masonry::build_grid_view;
use crate::library::masonry::grid_view::GridViewParts;

pub(super) struct HeaderParts {
    pub bar: adw::HeaderBar,
    pub title: adw::WindowTitle,
    pub add_btn: gtk::Button,
    pub select_toggle: gtk::ToggleButton,
    pub select_all_btn: gtk::Button,
    pub remove_btn: gtk::Button,
}

pub(super) struct ContentParts {
    pub toasts: adw::ToastOverlay,
    pub offline_banner: adw::Banner,
    pub drop_overlay: gtk::Revealer,
    pub stack: gtk::Stack,
    pub empty_add_btn: gtk::Button,
    pub done_page: adw::StatusPage,
    pub done_add_btn: gtk::Button,
    pub done_close_btn: gtk::Button,
    pub grid: GridViewParts,
}

pub(super) struct FooterParts {
    pub root: gtk::Box,
    pub album_btn: gtk::Button,
    pub album_content: adw::ButtonContent,
    pub album_clear_btn: gtk::Button,
    pub location_btn: gtk::Button,
    pub location_content: adw::ButtonContent,
    pub location_clear_btn: gtk::Button,
    pub upload_btn: gtk::Button,
    pub upload_label: gtk::Label,
    pub upload_spinner: gtk::Spinner,
}

pub(super) fn build_header() -> HeaderParts {
    let title = adw::WindowTitle::new(&gettext("Upload to Immich"), "");
    let bar = adw::HeaderBar::builder()
        .title_widget(&title)
        .show_start_title_buttons(true)
        .show_end_title_buttons(true)
        .build();
    let add_btn = gtk::Button::builder()
        .icon_name("list-add-symbolic")
        .tooltip_text(gettext("Add Files…"))
        .build();
    let select_toggle = gtk::ToggleButton::builder()
        .icon_name("selection-mode-symbolic")
        .tooltip_text(gettext("Select files"))
        .build();
    let select_all_btn = gtk::Button::builder()
        .icon_name("edit-select-all-symbolic")
        .tooltip_text(gettext("Select all"))
        .visible(false)
        .build();
    let remove_btn = gtk::Button::builder()
        .icon_name("user-trash-symbolic")
        .tooltip_text(gettext("Remove selected from upload"))
        .css_classes(["destructive-action"])
        .visible(false)
        .build();
    bar.pack_start(&add_btn);
    bar.pack_end(&select_toggle);
    bar.pack_end(&select_all_btn);
    bar.pack_end(&remove_btn);
    HeaderParts {
        bar,
        title,
        add_btn,
        select_toggle,
        select_all_btn,
        remove_btn,
    }
}

pub(super) fn build_content(
    ctx: &Arc<AppContext>,
    select_toggle: &gtk::ToggleButton,
    narrow: Rc<Cell<bool>>,
) -> ContentParts {
    let grid = build_grid_view(ctx.clone(), select_toggle.clone(), narrow);
    grid.canvas.set_show_file_sizes(true);

    let (empty_page, empty_add_btn) = build_empty_page();
    let (done_page, done_add_btn, done_close_btn) = build_done_page();
    let stack = build_content_stack(&grid.scrolled, &empty_page, &done_page);

    let offline_banner = adw::Banner::builder()
        .title(gettext(
            "Server offline — uploads will queue until reconnected",
        ))
        .revealed(ctx.offline.is_offline())
        .build();
    let inner = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .vexpand(true)
        .hexpand(true)
        .build();
    inner.append(&offline_banner);
    inner.append(&stack);

    let (overlay, drop_overlay) = build_drop_overlay(inner);
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&overlay));

    ContentParts {
        toasts,
        offline_banner,
        drop_overlay,
        stack,
        empty_add_btn,
        done_page,
        done_add_btn,
        done_close_btn,
        grid,
    }
}

fn build_content_stack(
    scrolled: &gtk::ScrolledWindow,
    empty_page: &adw::StatusPage,
    done_page: &adw::StatusPage,
) -> gtk::Stack {
    let stack = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::Crossfade)
        .vexpand(true)
        .hexpand(true)
        .build();
    stack.add_named(scrolled, Some("grid"));
    stack.add_named(empty_page, Some("empty"));
    stack.add_named(done_page, Some("done"));
    stack
}

fn build_empty_page() -> (adw::StatusPage, gtk::Button) {
    let add_btn = gtk::Button::builder()
        .label(gettext("Add Files…"))
        .halign(gtk::Align::Center)
        .css_classes(["suggested-action", "pill"])
        .build();
    let page = adw::StatusPage::builder()
        .icon_name("mimick-upload-symbolic")
        .title(gettext("No Files Staged"))
        .description(gettext(
            "Drop photos or videos here, or choose files to upload.",
        ))
        .child(&add_btn)
        .build();
    (page, add_btn)
}

fn build_done_page() -> (adw::StatusPage, gtk::Button, gtk::Button) {
    let add_btn = gtk::Button::builder()
        .label(gettext("Add More Files…"))
        .css_classes(["pill"])
        .build();
    let close_btn = gtk::Button::builder()
        .label(gettext("Close"))
        .css_classes(["suggested-action", "pill"])
        .build();
    let buttons = adw::WrapBox::builder()
        .child_spacing(10)
        .line_spacing(10)
        .justify(adw::JustifyMode::None)
        .halign(gtk::Align::Center)
        .build();
    buttons.append(&add_btn);
    buttons.append(&close_btn);
    let page = adw::StatusPage::builder()
        .icon_name("mimick-check-circle-symbolic")
        .title(gettext("Uploads Queued"))
        .description(gettext("Progress is visible in the queue inspector."))
        .child(&buttons)
        .build();
    (page, add_btn, close_btn)
}

pub(super) fn build_footer() -> FooterParts {
    let (album_group, album_btn, album_content, album_clear_btn) = build_chip(
        "mimick-library-symbolic",
        &gettext("Library"),
        &gettext("Choose destination album"),
        &gettext("Upload to Library (no album)"),
    );
    let (location_group, location_btn, location_content, location_clear_btn) = build_chip(
        "mark-location-symbolic",
        &gettext("Location"),
        &gettext("Tag staged uploads with a specific location"),
        &gettext("Clear upload location"),
    );

    let options_box = adw::WrapBox::builder()
        .child_spacing(8)
        .line_spacing(8)
        .hexpand(true)
        .valign(gtk::Align::Center)
        .build();
    options_box.append(&album_group);
    options_box.append(&location_group);

    let (upload_btn, upload_label, upload_spinner) = build_upload_button();
    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .margin_top(10)
        .margin_bottom(10)
        .margin_start(12)
        .margin_end(12)
        .css_classes(["toolbar"])
        .build();
    root.append(&options_box);
    root.append(&upload_btn);

    FooterParts {
        root,
        album_btn,
        album_content,
        album_clear_btn,
        location_btn,
        location_content,
        location_clear_btn,
        upload_btn,
        upload_label,
        upload_spinner,
    }
}

fn build_chip(
    icon: &str,
    label: &str,
    tooltip: &str,
    clear_tooltip: &str,
) -> (gtk::Box, gtk::Button, adw::ButtonContent, gtk::Button) {
    let content = adw::ButtonContent::builder()
        .icon_name(icon)
        .label(label)
        .can_shrink(true)
        .build();
    let main_btn = gtk::Button::builder()
        .child(&content)
        .tooltip_text(tooltip)
        .build();
    let clear_btn = gtk::Button::builder()
        .icon_name("window-close-symbolic")
        .tooltip_text(clear_tooltip)
        .visible(false)
        .build();
    let group = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .css_classes(["linked"])
        .build();
    group.append(&main_btn);
    group.append(&clear_btn);
    (group, main_btn, content, clear_btn)
}

fn build_upload_button() -> (gtk::Button, gtk::Label, gtk::Spinner) {
    let spinner = gtk::Spinner::builder().visible(false).build();
    let icon = gtk::Image::builder()
        .icon_name("mimick-upload-symbolic")
        .build();
    let label = gtk::Label::builder().label(gettext("Upload")).build();
    let inner = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(6)
        .halign(gtk::Align::Center)
        .build();
    inner.append(&spinner);
    inner.append(&icon);
    inner.append(&label);
    let btn = gtk::Button::builder()
        .child(&inner)
        .valign(gtk::Align::Center)
        .css_classes(["suggested-action", "pill", "mimick-pressable"])
        .build();
    (btn, label, spinner)
}
