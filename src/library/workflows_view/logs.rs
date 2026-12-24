//! Workflow execution logs dialog (`GET /api/workflows/{id}/logs`, Immich v4+).

use std::rc::Rc;

use gettextrs::gettext;
use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::api_client::{Workflow, WorkflowLogEntry, WorkflowLogs};
use crate::i18n::fill;
use crate::library::LibraryWindowUi;
use crate::library::lightbox::format_datetime_display;

pub(super) fn present(ui: &Rc<LibraryWindowUi>, wf: &Workflow) {
    let filter = gtk::DropDown::builder()
        .model(&gtk::StringList::new(&[
            &gettext("All"),
            &gettext("Completed"),
            &gettext("Halted"),
            &gettext("Error"),
        ]))
        .selected(0)
        .halign(gtk::Align::Start)
        .build();
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    let status = gtk::Label::builder()
        .label(gettext("Loading logs…"))
        .wrap(true)
        .css_classes(["dim-label"])
        .build();
    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(12)
        .margin_bottom(16)
        .margin_start(12)
        .margin_end(12)
        .build();
    body.append(&filter);
    body.append(&status);
    body.append(&list);
    let dialog = logs_dialog(wf, &body);
    let wf_id = wf.id.clone();
    load_logs(
        ui.clone(),
        wf_id.clone(),
        None,
        list.clone(),
        status.clone(),
    );
    let ui_filter = ui.clone();
    filter.connect_selected_notify(move |dd| {
        let result = result_filter(dd.selected());
        load_logs(
            ui_filter.clone(),
            wf_id.clone(),
            result,
            list.clone(),
            status.clone(),
        );
    });
    dialog.present(Some(&ui.window));
}

fn logs_dialog(wf: &Workflow, body: &gtk::Box) -> libadwaita::Dialog {
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(body)
        .build();
    let toolbar = libadwaita::ToolbarView::new();
    toolbar.add_top_bar(&libadwaita::HeaderBar::new());
    toolbar.set_content(Some(&scroller));
    let name = wf
        .name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| gettext("Untitled Workflow"));
    libadwaita::Dialog::builder()
        .title(fill(gettext("Logs — {name}"), &[("name", &name)]))
        .content_width(460)
        .content_height(560)
        .child(&toolbar)
        .build()
}

fn result_filter(index: u32) -> Option<&'static str> {
    match index {
        1 => Some("completed"),
        2 => Some("halted"),
        3 => Some("error"),
        _ => None,
    }
}

fn load_logs(
    ui: Rc<LibraryWindowUi>,
    workflow_id: String,
    result_filter: Option<&'static str>,
    list: gtk::ListBox,
    status: gtk::Label,
) {
    status.set_label(&gettext("Loading logs…"));
    status.set_visible(true);
    list.remove_all();
    glib::MainContext::default().spawn_local(async move {
        match ui
            .ctx
            .api_client
            .fetch_workflow_logs(&workflow_id, 50, result_filter)
            .await
        {
            Ok(WorkflowLogs::Entries(entries)) if entries.is_empty() => {
                status.set_label(&gettext("No workflow runs recorded yet."));
            }
            Ok(WorkflowLogs::Entries(entries)) => {
                status.set_visible(false);
                for entry in &entries {
                    list.append(&log_row(entry));
                }
            }
            Ok(WorkflowLogs::Unsupported) => {
                status.set_label(&gettext("Workflow logs require Immich v4 or newer."));
            }
            Err(err) => {
                status.set_label(&fill(
                    gettext("Could not load logs: {err}"),
                    &[("err", &err)],
                ));
            }
        }
    });
}

fn log_row(entry: &WorkflowLogEntry) -> libadwaita::ActionRow {
    let icon = match entry.result.as_str() {
        "completed" => "emblem-ok-symbolic",
        "error" => "dialog-error-symbolic",
        _ => "media-playback-pause-symbolic",
    };
    let mut subtitle = format_datetime_display(&entry.at);
    if let Some(step) = &entry.last_step {
        subtitle.push_str(&format!(
            " · {}",
            fill(
                gettext("Step {index}: {method}"),
                &[("index", &step.index.to_string()), ("method", &step.method)],
            )
        ));
    }
    let row = libadwaita::ActionRow::builder()
        .title(&entry.result)
        .subtitle(subtitle)
        .use_markup(false)
        .subtitle_lines(2)
        .build();
    row.add_prefix(&gtk::Image::from_icon_name(icon));
    row
}
