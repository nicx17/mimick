//! Workflows management page (`/api/workflows`, Immich v3+ and v4+ logs).

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::{gettext, ngettext};
use glib::clone;
use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::api_client::{PluginMethod, PluginTemplate, Workflow, WorkflowTriggerInfo};
use crate::i18n::{fill, plural_n};

use super::LibraryWindowUi;
use super::context_menu::show_alert_dialog;
use super::dialogs::{confirm, popover_menu};

mod editor;
mod logs;
mod step_row;

pub(super) struct WorkflowsView {
    pub root: gtk::ScrolledWindow,
    group: libadwaita::PreferencesGroup,
    status: libadwaita::StatusPage,
    add_btn: gtk::Button,
    rows: RefCell<Vec<gtk::Widget>>,
    workflows: RefCell<Vec<Workflow>>,
    triggers: RefCell<Vec<WorkflowTriggerInfo>>,
    methods: RefCell<Vec<PluginMethod>>,
    templates: RefCell<Vec<PluginTemplate>>,
}

pub(super) fn build_workflows_view() -> WorkflowsView {
    let add_btn = gtk::Button::builder()
        .icon_name("list-add-symbolic")
        .tooltip_text(gettext("New workflow"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let group = libadwaita::PreferencesGroup::builder()
        .title(gettext("Workflows"))
        .description(gettext(
            "Automate actions when photos are created or updated.",
        ))
        .header_suffix(&add_btn)
        .build();
    let status = libadwaita::StatusPage::builder()
        .icon_name("preferences-system-symbolic")
        .vexpand(true)
        .visible(false)
        .build();
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(16)
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(12)
        .margin_end(12)
        .build();
    content.append(&group);
    content.append(&status);
    let clamp = libadwaita::Clamp::builder()
        .maximum_size(820)
        .child(&content)
        .build();
    let root = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&clamp)
        .build();
    WorkflowsView {
        root,
        group,
        status,
        add_btn,
        rows: RefCell::default(),
        workflows: RefCell::default(),
        triggers: RefCell::default(),
        methods: RefCell::default(),
        templates: RefCell::default(),
    }
}

pub(super) fn connect_workflows_view(ui: Rc<LibraryWindowUi>) {
    ui.workflows.add_btn.connect_clicked(clone!(
        #[weak]
        ui,
        move |_| editor::present(&ui, None)
    ));
}

pub(super) fn show(ui: &Rc<LibraryWindowUi>) {
    ui.content_stack.set_visible_child_name("workflows");
    reload(ui.clone());
}

fn reload(ui: Rc<LibraryWindowUi>) {
    glib::MainContext::default().spawn_local(async move {
        let api = &ui.ctx.api_client;
        match api.fetch_workflows().await {
            Ok(list) => {
                *ui.workflows.workflows.borrow_mut() = list;
                render(&ui);
                load_metadata(ui.clone());
            }
            Err(err) => show_error(&ui, &err),
        }
    });
}

fn load_metadata(ui: Rc<LibraryWindowUi>) {
    glib::MainContext::default().spawn_local(async move {
        let api = &ui.ctx.api_client;
        let (triggers, methods, templates) = tokio::join!(
            api.fetch_workflow_triggers(),
            api.fetch_plugin_methods(),
            api.fetch_plugin_templates(),
        );
        if let Ok(triggers) = triggers {
            *ui.workflows.triggers.borrow_mut() = triggers;
        }
        if let Ok(methods) = methods {
            *ui.workflows.methods.borrow_mut() = methods;
        }
        if let Ok(templates) = templates {
            *ui.workflows.templates.borrow_mut() = templates;
        }
    });
}

fn clear_rows(view: &WorkflowsView) {
    for row in view.rows.borrow_mut().drain(..) {
        view.group.remove(&row);
    }
}

fn show_error(ui: &LibraryWindowUi, err: &str) {
    let view = &ui.workflows;
    clear_rows(view);
    view.group.set_visible(true);
    if ui.ctx.offline.is_offline() {
        super::offline_ui::show_offline_status(&view.status);
        return;
    }
    view.status.set_visible(true);
    view.status.set_title(&gettext("Could Not Load Workflows"));
    view.status
        .set_description(Some(&super::offline_ui::format_page_error(
            err,
            Some("workflow.read"),
        )));
}

fn render(ui: &Rc<LibraryWindowUi>) {
    let view = &ui.workflows;
    clear_rows(view);
    let workflows = view.workflows.borrow();
    if workflows.is_empty() {
        view.status.set_visible(true);
        view.status.set_title(&gettext("No Workflows"));
        view.status
            .set_description(Some(&gettext("Use + to create a workflow.")));
        return;
    }
    view.status.set_visible(false);
    let mut rows = view.rows.borrow_mut();
    for wf in workflows.iter() {
        let row = workflow_row(ui, wf);
        view.group.add(&row);
        rows.push(row.upcast());
    }
}

fn workflow_title(wf: &Workflow) -> &str {
    wf.name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or("Untitled Workflow")
}

fn workflow_subtitle(wf: &Workflow) -> String {
    let steps = fill(
        ngettext("{n} step", "{n} steps", plural_n(wf.steps.len())),
        &[("n", &wf.steps.len().to_string())],
    );
    let summary = format!("{} · {steps}", wf.trigger);
    match wf.description.as_deref().map(str::trim) {
        Some(desc) if !desc.is_empty() => format!("{summary} — {desc}"),
        _ => summary,
    }
}

fn workflow_row(ui: &Rc<LibraryWindowUi>, wf: &Workflow) -> libadwaita::ActionRow {
    let title = if wf.name.as_deref().is_some_and(|s| !s.trim().is_empty()) {
        workflow_title(wf).to_string()
    } else {
        gettext("Untitled Workflow")
    };
    let row = libadwaita::ActionRow::builder()
        .title(&title)
        .subtitle(workflow_subtitle(wf))
        .use_markup(false)
        .title_lines(1)
        .subtitle_lines(2)
        .build();
    row.add_suffix(&enabled_switch(ui, wf));
    row.add_suffix(&menu_button(ui, wf));
    row
}

fn enabled_switch(ui: &Rc<LibraryWindowUi>, wf: &Workflow) -> gtk::Switch {
    let switch = gtk::Switch::builder()
        .active(wf.enabled)
        .tooltip_text(gettext("Enable workflow"))
        .valign(gtk::Align::Center)
        .build();
    let id = wf.id.clone();
    switch.connect_active_notify(clone!(
        #[weak]
        ui,
        move |btn| {
            let enabled = btn.is_active();
            let (ui, id) = (ui.clone(), id.clone());
            glib::MainContext::default().spawn_local(async move {
                let body = serde_json::json!({ "enabled": enabled });
                match ui.ctx.api_client.update_workflow(&id, body).await {
                    Ok(updated) => {
                        replace_workflow(&ui, updated);
                    }
                    Err(err) => {
                        show_alert_dialog(
                            &ui,
                            &gettext("Could Not Update Workflow"),
                            &fill(
                                gettext(
                                    "{err}\n\nYour API key needs the '{permission}' permission.",
                                ),
                                &[("err", &err), ("permission", "workflow.update")],
                            ),
                        );
                        reload(ui);
                    }
                }
            });
        }
    ));
    switch
}

fn menu_button(ui: &Rc<LibraryWindowUi>, wf: &Workflow) -> gtk::MenuButton {
    let button = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .tooltip_text(gettext("Workflow options"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    popover_menu(
        &button,
        vec![
            workflow_menu_item(ui, wf, gettext("Edit…"), |ui, wf| {
                editor::present(ui, Some(wf))
            }),
            workflow_menu_item(ui, wf, gettext("View Logs…"), logs::present),
            workflow_menu_item(ui, wf, gettext("Copy Share JSON"), |ui, wf| {
                copy_share(ui, &wf.id)
            }),
            workflow_menu_item(ui, wf, gettext("Delete…"), confirm_delete),
        ],
    );
    button
}

fn workflow_menu_item(
    ui: &Rc<LibraryWindowUi>,
    wf: &Workflow,
    label: String,
    action: fn(&Rc<LibraryWindowUi>, &Workflow),
) -> (String, Box<dyn Fn()>) {
    let (weak, wf) = (Rc::downgrade(ui), wf.clone());
    (
        label,
        Box::new(move || {
            if let Some(ui) = weak.upgrade() {
                action(&ui, &wf);
            }
        }),
    )
}

fn copy_share(ui: &Rc<LibraryWindowUi>, workflow_id: &str) {
    let (ui, id) = (ui.clone(), workflow_id.to_string());
    glib::MainContext::default().spawn_local(async move {
        match ui.ctx.api_client.export_workflow_share(&id).await {
            Ok(json) => {
                let text = serde_json::to_string_pretty(&json).unwrap_or_else(|_| json.to_string());
                if let Some(display) = gtk::gdk::Display::default() {
                    display.clipboard().set_text(&text);
                }
                ui.toasts
                    .add_toast(libadwaita::Toast::new(&gettext("Workflow JSON copied")));
            }
            Err(err) => show_alert_dialog(&ui, &gettext("Could Not Export Workflow"), &err),
        }
    });
}

fn confirm_delete(ui: &Rc<LibraryWindowUi>, wf: &Workflow) {
    let (ui_del, id) = (ui.clone(), wf.id.clone());
    let title = if wf.name.as_deref().is_some_and(|s| !s.trim().is_empty()) {
        workflow_title(wf).to_string()
    } else {
        gettext("Untitled Workflow")
    };
    confirm(
        ui,
        &fill(gettext("Delete {name}?"), &[("name", &title)]),
        &gettext("This workflow will stop running and be removed."),
        &gettext("Delete"),
        move || {
            let (ui, id) = (ui_del.clone(), id.clone());
            glib::MainContext::default().spawn_local(async move {
                match ui.ctx.api_client.delete_workflow(&id).await {
                    Ok(()) => {
                        ui.workflows.workflows.borrow_mut().retain(|w| w.id != id);
                        render(&ui);
                    }
                    Err(err) => show_alert_dialog(
                        &ui,
                        &gettext("Could Not Delete Workflow"),
                        &fill(
                            gettext("{err}\n\nYour API key needs the '{permission}' permission."),
                            &[("err", &err), ("permission", "workflow.delete")],
                        ),
                    ),
                }
            });
        },
    );
}

fn replace_workflow(ui: &Rc<LibraryWindowUi>, updated: Workflow) {
    let mut list = ui.workflows.workflows.borrow_mut();
    if let Some(slot) = list.iter_mut().find(|w| w.id == updated.id) {
        *slot = updated;
    } else {
        list.push(updated);
    }
    drop(list);
    render(ui);
}
