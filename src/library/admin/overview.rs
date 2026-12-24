//! Server Management → Overview: storage, integrity summary, maintenance state, version history.

use std::rc::Rc;

use gettextrs::gettext;
use libadwaita::prelude::*;

use crate::api_client::{IntegritySummary, MaintenanceStatus, ServerStorage, VersionHistoryEntry};
use crate::i18n::fill;
use crate::library::LibraryWindowUi;
use crate::library::lightbox::format_datetime_display;

use super::{boxed_list, error_row, note_row};

pub(super) fn page(ui: &Rc<LibraryWindowUi>) -> libadwaita::PreferencesPage {
    let page = libadwaita::PreferencesPage::builder()
        .title(gettext("Overview"))
        .icon_name("preferences-system-symbolic")
        .build();
    let storage_list = boxed_list();
    let storage_group = libadwaita::PreferencesGroup::builder()
        .title(gettext("Storage"))
        .build();
    storage_group.add(&storage_list);
    let integrity_list = boxed_list();
    let integrity_group = libadwaita::PreferencesGroup::builder()
        .title(gettext("Integrity Report"))
        .build();
    integrity_group.add(&integrity_list);
    let maint_list = boxed_list();
    let maint_group = libadwaita::PreferencesGroup::builder()
        .title(gettext("Maintenance"))
        .build();
    maint_group.add(&maint_list);
    let history_list = boxed_list();
    let history_group = libadwaita::PreferencesGroup::builder()
        .title(gettext("Version History"))
        .build();
    history_group.add(&history_list);
    page.add(&storage_group);
    page.add(&integrity_group);
    page.add(&maint_group);
    page.add(&history_group);
    for list in [&storage_list, &integrity_list, &maint_list, &history_list] {
        list.append(&note_row(&gettext("Loading…")));
    }
    load(
        ui.clone(),
        storage_list,
        integrity_list,
        maint_list,
        history_list,
    );
    page
}

fn load(
    ui: Rc<LibraryWindowUi>,
    storage_list: gtk::ListBox,
    integrity_list: gtk::ListBox,
    maint_list: gtk::ListBox,
    history_list: gtk::ListBox,
) {
    glib::MainContext::default().spawn_local(async move {
        let api = &ui.ctx.api_client;
        render_storage(&storage_list, api.fetch_server_storage().await);
        render_integrity(&integrity_list, api.fetch_integrity_summary().await);
        render_maintenance(&maint_list, api.fetch_maintenance_status().await);
        render_history(&history_list, api.fetch_version_history().await);
    });
}

fn render_storage(list: &gtk::ListBox, res: Result<ServerStorage, String>) {
    list.remove_all();
    match res {
        Ok(storage) => {
            let row = libadwaita::ActionRow::builder()
                .title(fill(
                    gettext("{used} of {total}"),
                    &[("used", &storage.disk_use), ("total", &storage.disk_size)],
                ))
                .subtitle(fill(
                    gettext("{free} available ({pct}%)"),
                    &[
                        ("free", &storage.disk_available),
                        ("pct", &format!("{:.1}", storage.disk_usage_percentage)),
                    ],
                ))
                .use_markup(false)
                .build();
            let bar = gtk::ProgressBar::builder()
                .fraction((storage.disk_usage_percentage / 100.0).clamp(0.0, 1.0))
                .valign(gtk::Align::Center)
                .build();
            row.add_suffix(&bar);
            list.append(&row);
        }
        Err(err) => list.append(&error_row(&err, "server.storage")),
    }
}

fn render_integrity(list: &gtk::ListBox, res: Result<IntegritySummary, String>) {
    list.remove_all();
    match res {
        Ok(summary) => {
            let rows = [
                (gettext("Missing files"), summary.missing_file),
                (gettext("Untracked files"), summary.untracked_file),
                (gettext("Checksum mismatches"), summary.checksum_mismatch),
            ];
            for (title, count) in rows {
                let row = libadwaita::ActionRow::builder()
                    .title(title)
                    .use_markup(false)
                    .build();
                row.add_suffix(&gtk::Label::new(Some(&count.to_string())));
                list.append(&row);
            }
        }
        Err(err) => list.append(&note_row(&err)),
    }
}

fn render_maintenance(list: &gtk::ListBox, res: Result<MaintenanceStatus, String>) {
    list.remove_all();
    match res {
        Ok(status) => {
            let title = if status.active {
                gettext("Maintenance mode active")
            } else {
                gettext("Running normally")
            };
            let mut subtitle = status.action;
            if let Some(task) = status.task.filter(|t| !t.is_empty()) {
                subtitle.push_str(&format!(" · {task}"));
            }
            if let Some(pct) = status.progress {
                subtitle.push_str(&format!(" ({pct}%)"));
            }
            list.append(
                &libadwaita::ActionRow::builder()
                    .title(title)
                    .subtitle(subtitle)
                    .use_markup(false)
                    .build(),
            );
        }
        Err(err) => list.append(&note_row(&err)),
    }
}

fn render_history(list: &gtk::ListBox, res: Result<Vec<VersionHistoryEntry>, String>) {
    list.remove_all();
    match res {
        Ok(entries) if entries.is_empty() => {
            list.append(&note_row(&gettext("No version history recorded.")));
        }
        Ok(entries) => {
            for entry in entries.iter().take(10) {
                list.append(
                    &libadwaita::ActionRow::builder()
                        .title(&entry.version)
                        .subtitle(format_datetime_display(&entry.created_at))
                        .use_markup(false)
                        .build(),
                );
            }
        }
        Err(err) => list.append(&note_row(&err)),
    }
}
