//! Server Management → Overview: sleek KPI dashboard, integrity report, and storage by user.

use std::rc::{Rc, Weak};

use gettextrs::{gettext, ngettext};
use glib::clone;
use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::api_client::{
    IntegritySummary, MaintenanceStatus, ServerAbout, ServerStatistics, ServerStorage,
    VersionCheckState,
};
use crate::i18n::{fill, plural_n};
use crate::library::LibraryWindowUi;

use super::{boxed_list, error_row, format_bytes, integrity_dialog, note_row};

#[derive(Clone)]
struct OverviewState {
    ui: Weak<LibraryWindowUi>,
    kpi_grid: gtk::FlowBox,
    usage_list: gtk::ListBox,
    integrity_list: gtk::ListBox,
}

pub(super) struct OverviewTab {
    pub(super) root: gtk::ScrolledWindow,
    state: OverviewState,
}

impl OverviewTab {
    pub(super) fn reload(&self) {
        reload_overview(&self.state);
    }
}

fn reload_overview(state: &OverviewState) {
    let Some(ui) = state.ui.upgrade() else {
        return;
    };
    let (kpi, usage, integ) = (
        state.kpi_grid.clone(),
        state.usage_list.clone(),
        state.integrity_list.clone(),
    );
    glib::MainContext::default().spawn_local(async move {
        let api = &ui.ctx.api_client;
        let (storage, stats, about, check, maint, integ_res) = tokio::join!(
            api.fetch_server_storage(),
            api.fetch_server_statistics(),
            api.fetch_server_about(),
            api.fetch_version_check(),
            api.fetch_maintenance_status(),
            api.fetch_integrity_summary(),
        );
        render_kpis(&kpi, &storage, &stats, &about, &check, &maint);
        render_integrity(&ui, &integ, integ_res);
        render_usage(&usage, stats);
    });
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
    let usage_list = boxed_list();
    let integrity_list = boxed_list();
    for list in [&usage_list, &integrity_list] {
        list.append(&note_row(&gettext("Loading…")));
    }
    let state = OverviewState {
        ui: Rc::downgrade(ui),
        kpi_grid: kpi_grid.clone(),
        usage_list: usage_list.clone(),
        integrity_list: integrity_list.clone(),
    };
    let refresh = gtk::Button::builder()
        .icon_name("view-refresh-symbolic")
        .tooltip_text(gettext("Refresh overview"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let state_ref = state.clone();
    refresh.connect_clicked(move |_| reload_overview(&state_ref));

    let health_group = titled_group(&gettext("Server Health"), &kpi_grid);
    health_group.set_header_suffix(Some(&refresh));
    let integ_group = titled_group(&gettext("Integrity Report"), &integrity_list);
    let usage_group = titled_group(&gettext("Storage by User"), &usage_list);
    let root = super::tab_scroller(&[
        health_group.upcast_ref(),
        integ_group.upcast_ref(),
        usage_group.upcast_ref(),
    ]);
    OverviewTab { root, state }
}

fn titled_group(title: &str, child: &impl IsA<gtk::Widget>) -> libadwaita::PreferencesGroup {
    let group = libadwaita::PreferencesGroup::builder().title(title).build();
    group.add(child);
    group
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
            .ellipsize(gtk::pango::EllipsizeMode::End)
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
    let s = match res {
        Ok(s) => s,
        Err(err) => {
            list.append(&note_row(&err));
            return;
        }
    };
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
        list.append(&integrity_row(ui, kind, &title, count));
    }
}

fn integrity_row(
    ui: &Rc<LibraryWindowUi>,
    kind: &'static str,
    title: &str,
    count: u64,
) -> libadwaita::ActionRow {
    let row = libadwaita::ActionRow::builder()
        .title(title)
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
        let title_i = title.to_string();
        inspect.connect_clicked(clone!(
            #[weak]
            ui,
            move |_| integrity_dialog::present(&ui, kind, &title_i)
        ));
        row.add_suffix(&inspect);
    }
    row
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
                    .title_lines(1)
                    .subtitle_lines(1)
                    .use_markup(false)
                    .build();
                if let Some(q) = user.quota_size_in_bytes
                    && q > 0
                {
                    row.add_suffix(
                        &gtk::ProgressBar::builder()
                            .fraction((user.usage as f64 / q as f64).clamp(0.0, 1.0))
                            .valign(gtk::Align::Center)
                            .width_request(72)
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
