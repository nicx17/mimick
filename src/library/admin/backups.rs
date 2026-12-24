//! Server Management → Database Backups: list, trigger, download, and delete.

use std::rc::Rc;

use gettextrs::gettext;
use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::api_client::DatabaseBackup;
use crate::i18n::fill;
use crate::library::LibraryWindowUi;

use super::{boxed_list, confirm, format_bytes, note_row, show_error};

pub(super) fn page(
    ui: &Rc<LibraryWindowUi>,
    dialog: &libadwaita::PreferencesDialog,
) -> libadwaita::PreferencesPage {
    let page = libadwaita::PreferencesPage::builder()
        .title(gettext("Backups"))
        .icon_name("drive-harddisk-symbolic")
        .build();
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
    page.add(&group);
    list.append(&note_row(&gettext("Loading…")));
    let (ui_c, dlg_c, list_c) = (ui.clone(), dialog.clone(), list.clone());
    create.connect_clicked(move |_| {
        let (ui, dlg, list) = (ui_c.clone(), dlg_c.clone(), list_c.clone());
        glib::MainContext::default().spawn_local(async move {
            match ui.ctx.api_client.create_manual_job("backup-database").await {
                Ok(()) => {
                    ui.toasts
                        .add_toast(libadwaita::Toast::new(&gettext("Database backup queued")));
                    reload(ui, dlg, list);
                }
                Err(err) => show_error(&dlg, &gettext("Could Not Start Backup"), &err),
            }
        });
    });
    reload(ui.clone(), dialog.clone(), list);
    page
}

fn reload(ui: Rc<LibraryWindowUi>, dialog: libadwaita::PreferencesDialog, list: gtk::ListBox) {
    glib::MainContext::default().spawn_local(async move {
        match ui.ctx.api_client.fetch_database_backups().await {
            Ok(backups) => {
                list.remove_all();
                for backup in &backups {
                    list.append(&backup_row(&ui, &dialog, &list, backup));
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
    dialog: &libadwaita::PreferencesDialog,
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
    let (ui_dl, dlg_dl, name_dl) = (ui.clone(), dialog.clone(), backup.filename.clone());
    dl.connect_clicked(move |_| save_backup(ui_dl.clone(), dlg_dl.clone(), name_dl.clone()));
    let del = gtk::Button::builder()
        .icon_name("user-trash-symbolic")
        .tooltip_text(gettext("Delete backup"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let (ui_del, dlg_del, list_del, name_del) = (
        ui.clone(),
        dialog.clone(),
        list.clone(),
        backup.filename.clone(),
    );
    del.connect_clicked(move |_| {
        let (ui_c, dlg_c, list_c, name) = (
            ui_del.clone(),
            dlg_del.clone(),
            list_del.clone(),
            name_del.clone(),
        );
        confirm(
            &dlg_del,
            &fill(gettext("Delete {name}?"), &[("name", &name_del)]),
            &gettext("This database backup will be permanently removed."),
            &gettext("Delete"),
            true,
            move || {
                let (ui, dlg, list, name) =
                    (ui_c.clone(), dlg_c.clone(), list_c.clone(), name.clone());
                glib::MainContext::default().spawn_local(async move {
                    match ui.ctx.api_client.delete_database_backups(&[name]).await {
                        Ok(()) => reload(ui, dlg, list),
                        Err(err) => show_error(&dlg, &gettext("Could Not Delete Backup"), &err),
                    }
                });
            },
        );
    });
    row.add_suffix(&dl);
    row.add_suffix(&del);
    row
}

fn save_backup(ui: Rc<LibraryWindowUi>, dialog: libadwaita::PreferencesDialog, filename: String) {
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
        let (ui, dlg, filename) = (ui.clone(), dialog.clone(), filename.clone());
        glib::MainContext::default().spawn_local(async move {
            match ui.ctx.api_client.download_database_backup(&filename).await {
                Ok(bytes) => match tokio::fs::write(&path, bytes).await {
                    Ok(()) => ui
                        .toasts
                        .add_toast(libadwaita::Toast::new(&gettext("Backup saved"))),
                    Err(err) => {
                        show_error(&dlg, &gettext("Could Not Save Backup"), &err.to_string())
                    }
                },
                Err(err) => show_error(&dlg, &gettext("Could Not Download Backup"), &err),
            }
        });
    });
}
