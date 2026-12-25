//! Dialog listing flagged integrity report items (`GET /api/admin/integrity/report`).

use std::rc::Rc;

use gettextrs::gettext;
use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::api_client::IntegrityItem;
use crate::library::LibraryWindowUi;

use super::{boxed_list, note_row, show_error};

pub(super) fn present(ui: &Rc<LibraryWindowUi>, report_type: &'static str, title: &str) {
    let list = boxed_list();
    list.append(&note_row(&gettext("Loading…")));
    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .margin_top(12)
        .margin_bottom(16)
        .margin_start(12)
        .margin_end(12)
        .build();
    body.append(&list);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&body)
        .build();
    let toolbar = libadwaita::ToolbarView::new();
    toolbar.add_top_bar(&libadwaita::HeaderBar::new());
    toolbar.set_content(Some(&scroller));
    let dialog = libadwaita::Dialog::builder()
        .title(title)
        .content_width(500)
        .content_height(520)
        .child(&toolbar)
        .build();
    reload(ui.clone(), list, report_type);
    dialog.present(Some(&ui.window));
}

fn reload(ui: Rc<LibraryWindowUi>, list: gtk::ListBox, report_type: &'static str) {
    glib::MainContext::default().spawn_local(async move {
        match ui
            .ctx
            .api_client
            .fetch_integrity_report(report_type, 100)
            .await
        {
            Ok(items) => {
                list.remove_all();
                if items.is_empty() {
                    list.append(&note_row(&gettext("No items flagged.")));
                    return;
                }
                for item in &items {
                    list.append(&item_row(&ui, &list, report_type, item));
                }
            }
            Err(err) => {
                list.remove_all();
                list.append(&note_row(&err));
            }
        }
    });
}

fn item_row(
    ui: &Rc<LibraryWindowUi>,
    list: &gtk::ListBox,
    report_type: &'static str,
    item: &IntegrityItem,
) -> libadwaita::ActionRow {
    let row = libadwaita::ActionRow::builder()
        .title(&item.path)
        .use_markup(false)
        .title_lines(2)
        .build();
    let copy = gtk::Button::builder()
        .icon_name("edit-copy-symbolic")
        .tooltip_text(gettext("Copy path"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let path = item.path.clone();
    let ui_copy = ui.clone();
    copy.connect_clicked(move |_| {
        if let Some(display) = gtk::gdk::Display::default() {
            display.clipboard().set_text(&path);
        }
        ui_copy
            .toasts
            .add_toast(libadwaita::Toast::new(&gettext("Path copied")));
    });
    let del = gtk::Button::builder()
        .icon_name("user-trash-symbolic")
        .tooltip_text(gettext("Remove entry"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let (ui_d, list_d, id) = (ui.clone(), list.clone(), item.id.clone());
    del.connect_clicked(move |_| {
        let (ui, list, id) = (ui_d.clone(), list_d.clone(), id.clone());
        glib::MainContext::default().spawn_local(async move {
            match ui.ctx.api_client.delete_integrity_item(&id).await {
                Ok(()) => reload(ui, list, report_type),
                Err(err) => show_error(&ui.window, &gettext("Could Not Remove Entry"), &err),
            }
        });
    });
    row.add_suffix(&copy);
    row.add_suffix(&del);
    row
}
