//! Admin-only Server Management page with Overview and live Queues tabs.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gettextrs::gettext;
use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::i18n::fill;

use super::LibraryWindowUi;
use super::state::{LibraryPage, Location};

mod integrity_dialog;
mod overview;
mod queue_card;
mod queue_chart;
mod queues;

const ACTION_NAME: &str = "server-admin";

pub(super) struct AdminView {
    pub(super) root: gtk::Box,
    stack: libadwaita::ViewStack,
    initialized: Cell<bool>,
    queues: RefCell<Option<queues::QueuesTab>>,
    overview: RefCell<Option<overview::OverviewTab>>,
}

pub(super) fn build_admin_view() -> AdminView {
    let stack = libadwaita::ViewStack::new();
    let switcher = libadwaita::ViewSwitcher::builder()
        .stack(&stack)
        .policy(libadwaita::ViewSwitcherPolicy::Wide)
        .halign(gtk::Align::Center)
        .build();
    let switcher_bar = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .halign(gtk::Align::Center)
        .css_classes(["mimick-admin-tabs"])
        .build();
    switcher_bar.append(&switcher);
    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();
    root.append(&switcher_bar);
    root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    root.append(&stack);
    stack.set_vexpand(true);
    AdminView {
        root,
        stack,
        initialized: Cell::new(false),
        queues: RefCell::default(),
        overview: RefCell::default(),
    }
}

/// Register `win.server-admin` and hide the sidebar entry until `Account.is_admin` is true.
pub(super) fn connect(ui: &Rc<LibraryWindowUi>) {
    super::sidebar::set_row_visible(&ui.sidebar, "server-admin", false);
    let action = gtk::gio::SimpleAction::new(ACTION_NAME, None);
    action.set_enabled(false);
    let weak = Rc::downgrade(ui);
    action.connect_activate(move |_, _| {
        if let Some(ui) = weak.upgrade() {
            super::navigation::navigate(&ui, Location::Page(LibraryPage::ServerAdmin));
        }
    });
    ui.window.add_action(&action);
}

pub(super) fn set_enabled(ui: &LibraryWindowUi, enabled: bool) {
    super::sidebar::set_row_visible(&ui.sidebar, "server-admin", enabled);
    if let Some(action) = ui
        .window
        .lookup_action(ACTION_NAME)
        .and_downcast::<gtk::gio::SimpleAction>()
    {
        action.set_enabled(enabled);
    }
}

pub(super) fn show(ui: &Rc<LibraryWindowUi>) {
    ensure_built(ui);
    ui.content_stack.set_visible_child_name("server-admin");
    sync_active_tab(ui, true);
}

pub(super) fn on_leave(ui: &LibraryWindowUi) {
    sync_queue_polling(ui, false);
}

fn ensure_built(ui: &Rc<LibraryWindowUi>) {
    if ui.admin.initialized.replace(true) {
        return;
    }
    populate_tabs(ui);
    wire_tab_switches(ui);
}

fn populate_tabs(ui: &Rc<LibraryWindowUi>) {
    let stack = &ui.admin.stack;
    let ov = overview::build(ui);
    add_tab(
        stack,
        &ov.root,
        "overview",
        &gettext("Overview"),
        "preferences-system-symbolic",
    );
    let q = queues::build(ui);
    add_tab(
        stack,
        &q.root,
        "queues",
        &gettext("Queues"),
        "view-refresh-symbolic",
    );
    *ui.admin.overview.borrow_mut() = Some(ov);
    *ui.admin.queues.borrow_mut() = Some(q);
}

fn wire_tab_switches(ui: &Rc<LibraryWindowUi>) {
    let weak = Rc::downgrade(ui);
    ui.admin.stack.connect_visible_child_name_notify(move |_| {
        if let Some(ui) = weak.upgrade() {
            let on_admin =
                super::navigation::current(&ui) == Location::Page(LibraryPage::ServerAdmin);
            sync_active_tab(&ui, on_admin);
        }
    });
}

fn add_tab(
    stack: &libadwaita::ViewStack,
    child: &impl IsA<gtk::Widget>,
    name: &str,
    title: &str,
    icon: &str,
) {
    let page = stack.add_titled(child, Some(name), title);
    page.set_icon_name(Some(icon));
}

fn sync_active_tab(ui: &LibraryWindowUi, on_admin_page: bool) {
    let tab = ui.admin.stack.visible_child_name();
    if on_admin_page
        && tab.as_deref() == Some("overview")
        && let Some(ov) = ui.admin.overview.borrow().as_ref()
    {
        ov.reload();
    }
    sync_queue_polling(ui, on_admin_page);
}

fn sync_queue_polling(ui: &LibraryWindowUi, on_admin_page: bool) {
    let on_queues =
        on_admin_page && ui.admin.stack.visible_child_name().as_deref() == Some("queues");
    if let Some(q) = ui.admin.queues.borrow().as_ref() {
        q.set_active(on_queues);
    }
}

fn tab_scroller(children: &[&gtk::Widget]) -> gtk::ScrolledWindow {
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(20)
        .margin_top(16)
        .margin_bottom(24)
        .margin_start(12)
        .margin_end(12)
        .build();
    for child in children {
        content.append(*child);
    }
    let clamp = libadwaita::Clamp::builder()
        .maximum_size(1040)
        .child(&content)
        .build();
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&clamp)
        .build()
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

fn show_error(window: &libadwaita::ApplicationWindow, heading: &str, body: &str) {
    let alert = libadwaita::AlertDialog::builder()
        .heading(heading)
        .body(body)
        .build();
    alert.add_response("close", &gettext("Close"));
    alert.set_default_response(Some("close"));
    alert.set_close_response("close");
    alert.present(Some(window));
}

fn confirm(
    window: &libadwaita::ApplicationWindow,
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
    alert.present(Some(window));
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
