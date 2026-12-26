//! Server Management → Database Backups tab: list, trigger, download, and delete.

use std::rc::{Rc, Weak};

use gettextrs::gettext;
use glib::clone;
use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::api_client::DatabaseBackup;
use crate::i18n::fill;
use crate::library::LibraryWindowUi;

use super::{boxed_list, confirm, format_bytes, note_row, show_error, single_group_tab};

pub(super) struct BackupsTab {
    pub(super) root: gtk::ScrolledWindow,
    ui: Weak<LibraryWindowUi>,
    list: gtk::ListBox,
}

impl BackupsTab {
    pub(super) fn reload(&self) {
        if let Some(ui) = self.ui.upgrade() {
            reload(ui, self.list.clone());
        }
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
    let root = single_group_tab(&group);
    list.append(&note_row(&gettext("Loading…")));
    let list_c = list.clone();
    create.connect_clicked(clone!(
        #[weak]
        ui,
        move |_| {
            let (ui, list) = (ui.clone(), list_c.clone());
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
        }
    ));
    BackupsTab {
        root,
        ui: Rc::downgrade(ui),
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
    let name_dl = backup.filename.clone();
    dl.connect_clicked(clone!(
        #[weak]
        ui,
        move |_| save_backup(ui.clone(), name_dl.clone())
    ));
    row.add_suffix(&dl);
    row.add_suffix(&delete_backup_button(ui, list, &backup.filename));
    row
}

fn delete_backup_button(
    ui: &Rc<LibraryWindowUi>,
    list: &gtk::ListBox,
    filename: &str,
) -> gtk::Button {
    let del = gtk::Button::builder()
        .icon_name("user-trash-symbolic")
        .tooltip_text(gettext("Delete backup"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let (list_del, name_del) = (list.clone(), filename.to_string());
    del.connect_clicked(clone!(
        #[weak]
        ui,
        move |_| {
            let (ui_c, list_c, name) = (ui.clone(), list_del.clone(), name_del.clone());
            confirm(
                &ui.window,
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
        }
    ));
    del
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
