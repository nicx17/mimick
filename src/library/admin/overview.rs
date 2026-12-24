//! Server Management → Overview: Resources-inspired KPI dashboard, features, quotas, and history.

use std::collections::BTreeMap;
use std::rc::Rc;

use gettextrs::{gettext, ngettext};
use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::api_client::{
    IntegritySummary, MaintenanceStatus, ServerAbout, ServerStatistics, ServerStorage,
    VersionCheckState, VersionHistoryEntry,
};
use crate::i18n::{fill, plural_n};
use crate::library::LibraryWindowUi;
use crate::library::lightbox::format_datetime_display;

use super::{boxed_list, error_row, format_bytes, integrity_dialog, note_row, show_error};

pub(super) struct OverviewTab {
    pub(super) root: gtk::ScrolledWindow,
    ui: Rc<LibraryWindowUi>,
    kpi_grid: gtk::FlowBox,
    features_box: libadwaita::WrapBox,
    usage_list: gtk::ListBox,
    integrity_list: gtk::ListBox,
    runtime_list: gtk::ListBox,
    history_list: gtk::ListBox,
}

impl OverviewTab {
    pub(super) fn reload(&self) {
        let ui = self.ui.clone();
        let (kpi, feat, usage, integ, runtime, history) = (
            self.kpi_grid.clone(),
            self.features_box.clone(),
            self.usage_list.clone(),
            self.integrity_list.clone(),
            self.runtime_list.clone(),
            self.history_list.clone(),
        );
        glib::MainContext::default().spawn_local(async move {
            let api = &ui.ctx.api_client;
            let storage = api.fetch_server_storage().await;
            let stats = api.fetch_server_statistics().await;
            let about = api.fetch_server_about().await;
            let check = api.fetch_version_check().await;
            let maint = api.fetch_maintenance_status().await;
            let integ_res = api.fetch_integrity_summary().await;
            let features = api.fetch_raw_server_features().await;
            let ver_history = api.fetch_version_history().await;

            render_kpis(&kpi, &storage, &stats, &about, &check, &maint);
            render_features(&feat, features);
            render_usage(&usage, stats);
            render_integrity(&ui, &integ, integ_res);
            render_runtime(&runtime, about);
            render_history(&history, ver_history);
        });
    }
}

pub(super) fn build(ui: &Rc<LibraryWindowUi>) -> OverviewTab {
    let kpi_grid = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .homogeneous(true)
        .min_children_per_line(1)
        .max_children_per_line(2)
        .column_spacing(12)
        .row_spacing(12)
        .build();
    let features_box = libadwaita::WrapBox::builder()
        .child_spacing(8)
        .line_spacing(8)
        .build();
    let usage_list = boxed_list();
    let integrity_list = boxed_list();
    let runtime_list = boxed_list();
    let history_list = boxed_list();
    for list in [&usage_list, &integrity_list, &runtime_list, &history_list] {
        list.append(&note_row(&gettext("Loading…")));
    }

    OverviewTab {
        root: build_layout(
            ui,
            &kpi_grid,
            &features_box,
            &usage_list,
            &integrity_list,
            &runtime_list,
            &history_list,
        ),
        ui: ui.clone(),
        kpi_grid,
        features_box,
        usage_list,
        integrity_list,
        runtime_list,
        history_list,
    }
}

fn build_layout(
    ui: &Rc<LibraryWindowUi>,
    kpi_grid: &gtk::FlowBox,
    features_box: &libadwaita::WrapBox,
    usage_list: &gtk::ListBox,
    integrity_list: &gtk::ListBox,
    runtime_list: &gtk::ListBox,
    history_list: &gtk::ListBox,
) -> gtk::ScrolledWindow {
    let test_email = gtk::Button::builder()
        .label(gettext("Send Test Email"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let ui_mail = ui.clone();
    test_email.connect_clicked(move |_| send_test_email(ui_mail.clone()));

    let integ_group = libadwaita::PreferencesGroup::builder()
        .title(gettext("Integrity Report"))
        .header_suffix(&test_email)
        .build();
    integ_group.add(integrity_list);
    let usage_group = libadwaita::PreferencesGroup::builder()
        .title(gettext("Storage by User"))
        .build();
    usage_group.add(usage_list);
    let feat_group = libadwaita::PreferencesGroup::builder()
        .title(gettext("Server Features"))
        .build();
    feat_group.add(features_box);
    let runtime_group = libadwaita::PreferencesGroup::builder()
        .title(gettext("Server Runtime"))
        .build();
    runtime_group.add(runtime_list);
    let history_group = libadwaita::PreferencesGroup::builder()
        .title(gettext("Version History"))
        .build();
    history_group.add(history_list);

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(20)
        .margin_top(16)
        .margin_bottom(24)
        .margin_start(12)
        .margin_end(12)
        .build();
    content.append(kpi_grid);
    content.append(&integ_group);
    content.append(&usage_group);
    content.append(&feat_group);
    content.append(&runtime_group);
    content.append(&history_group);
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

fn send_test_email(ui: Rc<LibraryWindowUi>) {
    glib::MainContext::default().spawn_local(async move {
        match ui.ctx.api_client.send_test_email().await {
            Ok(()) => ui
                .toasts
                .add_toast(libadwaita::Toast::new(&gettext("Test email sent"))),
            Err(err) => show_error(&ui.window, &gettext("Could Not Send Test Email"), &err),
        }
    });
}

fn render_kpis(
    grid: &gtk::FlowBox,
    storage: &Result<ServerStorage, String>,
    stats: &Result<ServerStatistics, String>,
    about: &Result<ServerAbout, String>,
    check: &Result<VersionCheckState, String>,
    maint: &Result<MaintenanceStatus, String>,
) {
    while let Some(child) = grid.first_child() {
        grid.remove(&child);
    }
    grid.insert(&storage_card(storage), -1);
    grid.insert(&library_totals_card(stats), -1);
    grid.insert(&version_card(about, check), -1);
    grid.insert(&maintenance_card(maint), -1);
}

fn kpi_card(title: &str, headline: &str, subtitle: &str) -> gtk::Box {
    let card = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .css_classes(["card", "mimick-admin-kpi"])
        .build();
    card.append(
        &gtk::Label::builder()
            .label(title)
            .xalign(0.0)
            .css_classes(["caption-heading", "dim-label"])
            .build(),
    );
    card.append(
        &gtk::Label::builder()
            .label(headline)
            .xalign(0.0)
            .css_classes(["title-1", "numeric"])
            .build(),
    );
    card.append(
        &gtk::Label::builder()
            .label(subtitle)
            .xalign(0.0)
            .wrap(true)
            .css_classes(["caption", "dim-label"])
            .build(),
    );
    card
}

fn storage_card(res: &Result<ServerStorage, String>) -> gtk::Box {
    match res {
        Ok(s) => {
            let card = kpi_card(
                &gettext("Storage"),
                &format!("{:.1}%", s.disk_usage_percentage),
                &fill(
                    gettext("{used} of {total} · {free} free"),
                    &[
                        ("used", &s.disk_use),
                        ("total", &s.disk_size),
                        ("free", &s.disk_available),
                    ],
                ),
            );
            card.append(
                &gtk::ProgressBar::builder()
                    .fraction((s.disk_usage_percentage / 100.0).clamp(0.0, 1.0))
                    .css_classes(["mimick-admin-bar"])
                    .build(),
            );
            card
        }
        Err(err) => kpi_card(&gettext("Storage"), "—", err),
    }
}

fn library_totals_card(res: &Result<ServerStatistics, String>) -> gtk::Box {
    match res {
        Ok(s) => kpi_card(
            &gettext("Library Totals"),
            &format_bytes(s.usage),
            &format!(
                "{} · {}",
                fill(
                    ngettext("{n} photo", "{n} photos", plural_n(s.photos)),
                    &[("n", &s.photos.to_string())],
                ),
                fill(
                    ngettext("{n} video", "{n} videos", plural_n(s.videos)),
                    &[("n", &s.videos.to_string())],
                ),
            ),
        ),
        Err(err) => kpi_card(&gettext("Library Totals"), "—", err),
    }
}

fn version_card(
    about: &Result<ServerAbout, String>,
    check: &Result<VersionCheckState, String>,
) -> gtk::Box {
    let current = about.as_ref().map(|a| a.version.as_str()).unwrap_or("—");
    let sub = match (about.as_ref().ok(), check.as_ref().ok()) {
        (Some(a), Some(c)) => match c.release_version.as_deref() {
            Some(latest) if latest != a.version => fill(
                gettext("Update available: {version}"),
                &[("version", latest)],
            ),
            Some(_) => gettext("Up to date"),
            None => gettext("Version check unavailable"),
        },
        _ => gettext("Version check unavailable"),
    };
    kpi_card(&gettext("Immich Server"), current, &sub)
}

fn maintenance_card(res: &Result<MaintenanceStatus, String>) -> gtk::Box {
    match res {
        Ok(m) => {
            let headline = if m.active {
                gettext("Active")
            } else {
                gettext("Healthy")
            };
            let mut sub = if m.action.is_empty() {
                gettext("Running normally")
            } else {
                m.action.clone()
            };
            if let Some(pct) = m.progress {
                sub.push_str(&format!(" ({pct}%)"));
            }
            kpi_card(&gettext("Maintenance"), &headline, &sub)
        }
        Err(err) => kpi_card(&gettext("Maintenance"), "—", err),
    }
}

fn render_integrity(
    ui: &Rc<LibraryWindowUi>,
    list: &gtk::ListBox,
    res: Result<IntegritySummary, String>,
) {
    list.remove_all();
    match res {
        Ok(s) => {
            let rows = [
                ("missing_file", gettext("Missing files"), s.missing_file),
                (
                    "untracked_file",
                    gettext("Untracked files"),
                    s.untracked_file,
                ),
                (
                    "checksum_mismatch",
                    gettext("Checksum mismatches"),
                    s.checksum_mismatch,
                ),
            ];
            for (kind, title, count) in rows {
                let row = libadwaita::ActionRow::builder()
                    .title(&title)
                    .use_markup(false)
                    .build();
                let badge = gtk::Label::builder()
                    .label(count.to_string())
                    .valign(gtk::Align::Center)
                    .css_classes([
                        "mimick-queue-pill",
                        if count == 0 { "is-idle" } else { "is-failed" },
                    ])
                    .build();
                row.add_suffix(&badge);
                if count > 0 {
                    let inspect = gtk::Button::builder()
                        .label(gettext("Inspect…"))
                        .valign(gtk::Align::Center)
                        .css_classes(["flat"])
                        .build();
                    let (ui_i, title_i) = (ui.clone(), title.clone());
                    inspect.connect_clicked(move |_| {
                        integrity_dialog::present(&ui_i, kind, &title_i);
                    });
                    row.add_suffix(&inspect);
                }
                list.append(&row);
            }
        }
        Err(err) => list.append(&note_row(&err)),
    }
}

fn render_usage(list: &gtk::ListBox, res: Result<ServerStatistics, String>) {
    list.remove_all();
    match res {
        Ok(stats) if !stats.usage_by_user.is_empty() => {
            for user in &stats.usage_by_user {
                let sub = match user.quota_size_in_bytes {
                    Some(q) if q > 0 => {
                        format!("{} / {}", format_bytes(user.usage), format_bytes(q))
                    }
                    _ => format_bytes(user.usage),
                };
                let row = libadwaita::ActionRow::builder()
                    .title(&user.user_name)
                    .subtitle(sub)
                    .use_markup(false)
                    .build();
                if let Some(q) = user.quota_size_in_bytes
                    && q > 0
                {
                    row.add_suffix(
                        &gtk::ProgressBar::builder()
                            .fraction((user.usage as f64 / q as f64).clamp(0.0, 1.0))
                            .valign(gtk::Align::Center)
                            .width_request(88)
                            .build(),
                    );
                }
                list.append(&row);
            }
        }
        Ok(_) => list.append(&note_row(&gettext("No user usage data."))),
        Err(err) => list.append(&error_row(&err, "server.statistics")),
    }
}

fn render_features(wrap: &libadwaita::WrapBox, res: Result<BTreeMap<String, bool>, String>) {
    while let Some(child) = wrap.first_child() {
        wrap.remove(&child);
    }
    let Ok(map) = res else {
        return;
    };
    for (key, enabled) in map {
        let chip = gtk::Label::builder()
            .label(super::queue_chart::human_queue_name(&key))
            .css_classes([
                "mimick-queue-pill",
                if enabled { "is-active" } else { "is-idle" },
            ])
            .build();
        wrap.append(&chip);
    }
}

fn render_runtime(list: &gtk::ListBox, res: Result<ServerAbout, String>) {
    list.remove_all();
    let Ok(about) = res else {
        list.append(&note_row(&gettext("Runtime versions unavailable.")));
        return;
    };
    let entries = [
        ("Node.js", about.nodejs),
        ("FFmpeg", about.ffmpeg),
        ("ImageMagick", about.imagemagick),
        ("libvips", about.libvips),
        ("ExifTool", about.exiftool),
    ];
    for (name, ver) in entries {
        if let Some(v) = ver {
            let row = libadwaita::ActionRow::builder()
                .title(name)
                .use_markup(false)
                .build();
            row.add_suffix(&gtk::Label::new(Some(&v)));
            list.append(&row);
        }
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
