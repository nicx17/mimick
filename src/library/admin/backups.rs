//! Server Management → Database Backups tab: list, trigger, download, and delete.

use std::rc::Rc;

use gettextrs::gettext;
use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::api_client::DatabaseBackup;
use crate::i18n::fill;
use crate::library::LibraryWindowUi;

use super::{boxed_list, confirm, format_bytes, note_row, show_error};

pub(super) struct BackupsTab {
    pub(super) root: gtk::ScrolledWindow,
    ui: Rc<LibraryWindowUi>,
    list: gtk::ListBox,
}

impl BackupsTab {
    pub(super) fn reload(&self) {
        reload(self.ui.clone(), self.list.clone());
    }
}

pub(super) fn build(ui: &Rc<LibraryWindowUi>) -> BackupsTab {
    let create = gtk::Button::builder()
        .label(gettext("Back Up Now"))
        .valign(gtk::Align::Center)
        .build();
    let list = boxed_list();
    let group = libadwaita::PreferencesGroup::builder()
        .title(gettext("Database Backups"))
        .header_suffix(&create)
        .build();
    group.add(&list);
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .margin_top(16)
        .margin_bottom(24)
        .margin_start(12)
        .margin_end(12)
        .build();
    content.append(&group);
    let clamp = libadwaita::Clamp::builder()
        .maximum_size(1040)
        .child(&content)
        .build();
    let root = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&clamp)
        .build();
    list.append(&note_row(&gettext("Loading…")));
    let (ui_c, list_c) = (ui.clone(), list.clone());
    create.connect_clicked(move |_| {
        let (ui, list) = (ui_c.clone(), list_c.clone());
        glib::MainContext::default().spawn_local(async move {
            match ui.ctx.api_client.create_manual_job("backup-database").await {
                Ok(()) => {
                    ui.toasts
                        .add_toast(libadwaita::Toast::new(&gettext("Database backup queued")));
                    reload(ui, list);
                }
                Err(err) => show_error(&ui.window, &gettext("Could Not Start Backup"), &err),
            }
        });
    });
    BackupsTab {
        root,
        ui: ui.clone(),
        list,
    }
}

fn reload(ui: Rc<LibraryWindowUi>, list: gtk::ListBox) {
    glib::MainContext::default().spawn_local(async move {
        match ui.ctx.api_client.fetch_database_backups().await {
            Ok(backups) => {
                list.remove_all();
                for backup in &backups {
                    list.append(&backup_row(&ui, &list, backup));
                }
                if backups.is_empty() {
                    list.append(&note_row(&gettext("No database backups found.")));
                }
            }
            Err(err) => {
                list.remove_all();
                list.append(&note_row(&err));
            }
        }
    });
}

fn backup_row(
    ui: &Rc<LibraryWindowUi>,
    list: &gtk::ListBox,
    backup: &DatabaseBackup,
) -> libadwaita::ActionRow {
    let subtitle = if backup.timezone.is_empty() {
        format_bytes(backup.filesize)
    } else {
        format!("{} · {}", format_bytes(backup.filesize), backup.timezone)
    };
    let row = libadwaita::ActionRow::builder()
        .title(&backup.filename)
        .subtitle(subtitle)
        .use_markup(false)
        .build();
    let dl = gtk::Button::builder()
        .icon_name("mimick-download-symbolic")
        .tooltip_text(gettext("Download backup"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let (ui_dl, name_dl) = (ui.clone(), backup.filename.clone());
    dl.connect_clicked(move |_| save_backup(ui_dl.clone(), name_dl.clone()));
    let del = gtk::Button::builder()
        .icon_name("user-trash-symbolic")
        .tooltip_text(gettext("Delete backup"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let (ui_del, list_del, name_del) = (ui.clone(), list.clone(), backup.filename.clone());
    del.connect_clicked(move |_| {
        let (ui_c, list_c, name) = (ui_del.clone(), list_del.clone(), name_del.clone());
        confirm(
            &ui_del.window,
            &fill(gettext("Delete {name}?"), &[("name", &name_del)]),
            &gettext("This database backup will be permanently removed."),
            &gettext("Delete"),
            true,
            move || {
                let (ui, list, name) = (ui_c.clone(), list_c.clone(), name.clone());
                glib::MainContext::default().spawn_local(async move {
                    match ui.ctx.api_client.delete_database_backups(&[name]).await {
                        Ok(()) => reload(ui, list),
                        Err(err) => {
                            show_error(&ui.window, &gettext("Could Not Delete Backup"), &err)
                        }
                    }
                });
            },
        );
    });
    row.add_suffix(&dl);
    row.add_suffix(&del);
    row
}

fn save_backup(ui: Rc<LibraryWindowUi>, filename: String) {
    let picker = gtk::FileDialog::builder()
        .title(gettext("Save Database Backup"))
        .initial_name(&filename)
        .build();
    let window = ui.window.clone();
    picker.save(Some(&window), None::<&gtk::gio::Cancellable>, move |res| {
        let Ok(target) = res else {
            return;
        };
        let Some(path) = target.path() else {
            return;
        };
        let (ui, filename) = (ui.clone(), filename.clone());
        glib::MainContext::default().spawn_local(async move {
            match ui.ctx.api_client.download_database_backup(&filename).await {
                Ok(bytes) => match tokio::fs::write(&path, bytes).await {
                    Ok(()) => ui
                        .toasts
                        .add_toast(libadwaita::Toast::new(&gettext("Backup saved"))),
                    Err(err) => show_error(
                        &ui.window,
                        &gettext("Could Not Save Backup"),
                        &err.to_string(),
                    ),
                },
                Err(err) => show_error(&ui.window, &gettext("Could Not Download Backup"), &err),
            }
        });
    });
}
