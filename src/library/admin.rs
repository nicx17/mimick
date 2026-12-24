//! "Server Management" dialog in the main menu (admin-only):
//! Overview, Queues & Jobs, External Libraries, Backups, and Users.

use std::rc::Rc;

use gettextrs::gettext;
use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::i18n::fill;

use super::LibraryWindowUi;

mod backups;
mod libraries;
mod overview;
mod queue_card;
mod queue_chart;
mod queues;
mod users;

const ACTION_NAME: &str = "server-admin";

/// Register `win.server-admin`; enabled once `Account.is_admin` is confirmed true.
pub(super) fn connect(ui: &Rc<LibraryWindowUi>) {
    let action = gtk::gio::SimpleAction::new(ACTION_NAME, None);
    action.set_enabled(false);
    let weak = Rc::downgrade(ui);
    action.connect_activate(move |_, _| {
        if let Some(ui) = weak.upgrade() {
            present(&ui);
        }
    });
    ui.window.add_action(&action);
}

pub(super) fn set_enabled(ui: &LibraryWindowUi, enabled: bool) {
    if let Some(action) = ui
        .window
        .lookup_action(ACTION_NAME)
        .and_downcast::<gtk::gio::SimpleAction>()
    {
        action.set_enabled(enabled);
    }
}

fn present(ui: &Rc<LibraryWindowUi>) {
    let dialog = libadwaita::PreferencesDialog::builder()
        .title(gettext("Server Management"))
        .content_width(540)
        .content_height(640)
        .search_enabled(false)
        .build();
    dialog.add(&overview::page(ui));
    dialog.add(&queues::page(ui, &dialog));
    dialog.add(&libraries::page(ui, &dialog));
    dialog.add(&backups::page(ui, &dialog));
    dialog.add(&users::page(ui, &dialog));
    dialog.present(Some(&ui.window));
}

fn boxed_list() -> gtk::ListBox {
    gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build()
}

fn note_row(text: &str) -> libadwaita::ActionRow {
    libadwaita::ActionRow::builder()
        .title(text)
        .title_lines(0)
        .use_markup(false)
        .css_classes(["dim-label"])
        .build()
}

fn error_row(err: &str, permission: &str) -> libadwaita::ActionRow {
    note_row(&fill(
        gettext("{err} — requires the “{permission}” permission."),
        &[("err", err), ("permission", permission)],
    ))
}

fn show_error(dialog: &libadwaita::PreferencesDialog, heading: &str, body: &str) {
    let alert = libadwaita::AlertDialog::builder()
        .heading(heading)
        .body(body)
        .build();
    alert.add_response("close", &gettext("Close"));
    alert.set_default_response(Some("close"));
    alert.set_close_response("close");
    alert.present(Some(dialog));
}

fn confirm(
    dialog: &libadwaita::PreferencesDialog,
    heading: &str,
    body: &str,
    accept: &str,
    destructive: bool,
    on_accept: impl Fn() + 'static,
) {
    let alert = libadwaita::AlertDialog::builder()
        .heading(heading)
        .body(body)
        .build();
    alert.add_response("cancel", &gettext("Cancel"));
    alert.add_response("accept", accept);
    if destructive {
        alert.set_response_appearance("accept", libadwaita::ResponseAppearance::Destructive);
    }
    alert.set_default_response(Some("cancel"));
    alert.set_close_response("cancel");
    alert.connect_response(Some("accept"), move |_, _| on_accept());
    alert.present(Some(dialog));
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{size:.2} {}", UNITS[unit])
    }
}
