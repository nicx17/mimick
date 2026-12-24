//! Bulk rating dialog for the selection bar: set 1–5 stars or clear the rating on owned photos.

use crate::i18n::{fill, plural_n};
use gettextrs::{gettext, ngettext};
use std::rc::Rc;

use gtk::prelude::*;
use libadwaita::prelude::*;

use super::LibraryWindowUi;
use super::context_menu::show_error_toast;

const STAR_COUNT: u8 = 5;

pub(super) fn present(ui: &Rc<LibraryWindowUi>, ids: Vec<String>) {
    let heading = fill(
        ngettext("Rate {n} Photo", "Rate {n} Photos", plural_n(ids.len())),
        &[("n", &ids.len().to_string())],
    );
    let dialog = libadwaita::Dialog::builder()
        .title(&heading)
        .content_width(340)
        .build();
    let header = libadwaita::HeaderBar::new();
    let content = build_body(ui, &dialog, ids);
    let view = libadwaita::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&content));
    dialog.set_child(Some(&view));
    dialog.present(Some(&ui.window));
}

fn build_body(ui: &Rc<LibraryWindowUi>, dialog: &libadwaita::Dialog, ids: Vec<String>) -> gtk::Box {
    let subtitle = gtk::Label::builder()
        .label(gettext("Choose a rating to apply to the selected photos."))
        .wrap(true)
        .xalign(0.0)
        .css_classes(["dim-label"])
        .build();
    let stars = gtk::Box::builder()
        .spacing(4)
        .halign(gtk::Align::Center)
        .margin_top(6)
        .margin_bottom(6)
        .build();
    for value in 1..=STAR_COUNT {
        let button = star_button(value);
        let (ui, dialog, ids) = (ui.clone(), dialog.clone(), ids.clone());
        button.connect_clicked(move |_| apply(&ui, &dialog, ids.clone(), Some(value)));
        stars.append(&button);
    }
    let clear = gtk::Button::builder()
        .label(gettext("Clear Rating"))
        .halign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let (ui, dialog) = (ui.clone(), dialog.clone());
    clear.connect_clicked(move |_| apply(&ui, &dialog, ids.clone(), None));
    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(12)
        .margin_bottom(18)
        .margin_start(18)
        .margin_end(18)
        .build();
    body.append(&subtitle);
    body.append(&stars);
    body.append(&clear);
    body
}

fn star_button(value: u8) -> gtk::Button {
    let tooltip = fill(
        ngettext("{n} star", "{n} stars", u32::from(value)),
        &[("n", &value.to_string())],
    );
    let label = gtk::Label::new(Some(&value.to_string()));
    let icon = gtk::Image::from_icon_name("starred-symbolic");
    let inner = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .build();
    inner.append(&icon);
    inner.append(&label);
    gtk::Button::builder()
        .child(&inner)
        .tooltip_text(tooltip)
        .css_classes(["flat", "accent"])
        .build()
}

fn apply(
    ui: &Rc<LibraryWindowUi>,
    dialog: &libadwaita::Dialog,
    ids: Vec<String>,
    rating: Option<u8>,
) {
    dialog.close();
    let ui = ui.clone();
    glib::MainContext::default().spawn_local(async move {
        if let Err(err) = ui.ctx.api_client.set_assets_rating(&ids, rating).await {
            show_error_toast(&ui, &gettext("Couldn't save the rating"), &err);
            return;
        }
        let message = toast_message(rating, ids.len());
        ui.toasts.add_toast(libadwaita::Toast::new(&message));
    });
}

fn toast_message(rating: Option<u8>, count: usize) -> String {
    match rating {
        Some(value) => fill(
            ngettext(
                "Rated {n} photo {stars} stars",
                "Rated {n} photos {stars} stars",
                plural_n(count),
            ),
            &[("n", &count.to_string()), ("stars", &value.to_string())],
        ),
        None => fill(
            ngettext(
                "Cleared rating on {n} photo",
                "Cleared rating on {n} photos",
                plural_n(count),
            ),
            &[("n", &count.to_string())],
        ),
    }
}
