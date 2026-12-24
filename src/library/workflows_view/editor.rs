//! Create and edit dialog for Immich workflows.

use std::cell::RefCell;
use std::rc::Rc;

use crate::api_client::{PluginMethod, PluginTemplate, Workflow, WorkflowDraft, WorkflowStep};
use crate::i18n::fill;
use crate::library::LibraryWindowUi;
use crate::library::context_menu::show_alert_dialog;
use gettextrs::gettext;
use gtk::prelude::*;
use libadwaita::prelude::*;

use super::step_row::{StepRow, build_step_row, parse_step_config};

const FALLBACK_TRIGGERS: [&str; 4] = [
    "AssetCreate",
    "AssetMetadataExtraction",
    "AssetOcrExtraction",
    "AssetTagged",
];

#[derive(Clone)]
struct EditorState {
    ui: Rc<LibraryWindowUi>,
    dialog: libadwaita::Dialog,
    editing_id: Option<String>,
    name: libadwaita::EntryRow,
    description: libadwaita::EntryRow,
    trigger: libadwaita::ComboRow,
    trigger_keys: Rc<RefCell<Vec<String>>>,
    enabled: libadwaita::SwitchRow,
    logging: libadwaita::SwitchRow,
    steps_box: gtk::Box,
    steps: Rc<RefCell<Vec<StepRow>>>,
    methods: Vec<PluginMethod>,
}

pub(super) fn present(ui: &Rc<LibraryWindowUi>, existing: Option<&Workflow>) {
    let methods = ui.workflows.methods.borrow().clone();
    let templates = ui.workflows.templates.borrow().clone();
    let trigger_keys = collect_triggers(ui, existing);
    let state = build_editor(ui, existing, trigger_keys, methods, &templates);
    if let Some(wf) = existing {
        for step in &wf.steps {
            add_step(&state, step.clone());
        }
    }
    state.dialog.present(Some(&ui.window));
}

fn collect_triggers(ui: &LibraryWindowUi, existing: Option<&Workflow>) -> Vec<String> {
    let mut keys: Vec<String> = ui
        .workflows
        .triggers
        .borrow()
        .iter()
        .map(|t| t.trigger.clone())
        .collect();
    if keys.is_empty() {
        keys = FALLBACK_TRIGGERS.iter().map(ToString::to_string).collect();
    }
    if let Some(wf) = existing
        && !keys.contains(&wf.trigger)
    {
        keys.push(wf.trigger.clone());
    }
    keys
}

fn build_editor(
    ui: &Rc<LibraryWindowUi>,
    existing: Option<&Workflow>,
    trigger_keys: Vec<String>,
    methods: Vec<PluginMethod>,
    templates: &[PluginTemplate],
) -> EditorState {
    let (name, description, trigger, enabled, logging) = build_meta_rows(existing, &trigger_keys);
    let meta = libadwaita::PreferencesGroup::new();
    meta.add(&name);
    meta.add(&description);
    meta.add(&trigger);
    meta.add(&enabled);
    meta.add(&logging);
    let (steps_group, steps_box, add_step_btn) = build_steps_group();
    let body = editor_body(&meta, &steps_group);
    let (dialog, save_btn) = build_dialog(existing.is_some(), &body);
    let state = EditorState {
        ui: ui.clone(),
        dialog,
        editing_id: existing.map(|w| w.id.clone()),
        name,
        description,
        trigger,
        trigger_keys: Rc::new(RefCell::new(trigger_keys)),
        enabled,
        logging,
        steps_box,
        steps: Rc::default(),
        methods,
    };
    if existing.is_none() && !templates.is_empty() {
        body.prepend(&template_group(&state, templates));
    }
    wire_editor(&state, &add_step_btn, &save_btn);
    state
}

fn build_meta_rows(
    existing: Option<&Workflow>,
    trigger_keys: &[String],
) -> (
    libadwaita::EntryRow,
    libadwaita::EntryRow,
    libadwaita::ComboRow,
    libadwaita::SwitchRow,
    libadwaita::SwitchRow,
) {
    let name = libadwaita::EntryRow::builder()
        .title(gettext("Name"))
        .text(existing.and_then(|w| w.name.as_deref()).unwrap_or(""))
        .build();
    let description = libadwaita::EntryRow::builder()
        .title(gettext("Description"))
        .text(
            existing
                .and_then(|w| w.description.as_deref())
                .unwrap_or(""),
        )
        .build();
    let labels: Vec<&str> = trigger_keys.iter().map(String::as_str).collect();
    let selected = existing
        .and_then(|wf| trigger_keys.iter().position(|k| k == &wf.trigger))
        .unwrap_or(0) as u32;
    let trigger = libadwaita::ComboRow::builder()
        .title(gettext("Trigger"))
        .model(&gtk::StringList::new(&labels))
        .selected(selected)
        .build();
    let enabled = libadwaita::SwitchRow::builder()
        .title(gettext("Enabled"))
        .active(existing.is_none_or(|w| w.enabled))
        .build();
    let logging = libadwaita::SwitchRow::builder()
        .title(gettext("Log runs"))
        .subtitle(gettext("Available on Immich v4 and newer"))
        .active(existing.is_some_and(|w| w.logging))
        .build();
    (name, description, trigger, enabled, logging)
}

fn build_steps_group() -> (libadwaita::PreferencesGroup, gtk::Box, gtk::Button) {
    let add_step_btn = gtk::Button::builder()
        .icon_name("list-add-symbolic")
        .tooltip_text(gettext("Add step"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let group = libadwaita::PreferencesGroup::builder()
        .title(gettext("Steps"))
        .description(gettext("Plugin method and optional JSON object config."))
        .header_suffix(&add_step_btn)
        .build();
    let steps_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .build();
    group.add(&steps_box);
    (group, steps_box, add_step_btn)
}

fn editor_body(
    meta: &libadwaita::PreferencesGroup,
    steps: &libadwaita::PreferencesGroup,
) -> gtk::Box {
    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(18)
        .margin_top(12)
        .margin_bottom(16)
        .margin_start(12)
        .margin_end(12)
        .build();
    body.append(meta);
    body.append(steps);
    body
}

fn build_dialog(editing: bool, body: &gtk::Box) -> (libadwaita::Dialog, gtk::Button) {
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(body)
        .build();
    let save_label = if editing {
        gettext("Save")
    } else {
        gettext("Create")
    };
    let save_btn = gtk::Button::builder()
        .label(save_label)
        .css_classes(["suggested-action"])
        .build();
    let header = libadwaita::HeaderBar::builder().build();
    header.pack_end(&save_btn);
    let toolbar = libadwaita::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&scroller));
    let title = if editing {
        gettext("Edit Workflow")
    } else {
        gettext("New Workflow")
    };
    let dialog = libadwaita::Dialog::builder()
        .title(title)
        .content_width(460)
        .content_height(620)
        .child(&toolbar)
        .build();
    (dialog, save_btn)
}

fn template_group(
    state: &EditorState,
    templates: &[PluginTemplate],
) -> libadwaita::PreferencesGroup {
    let mut names = vec![gettext("Blank workflow")];
    names.extend(templates.iter().map(|t| t.title.clone()));
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let combo = libadwaita::ComboRow::builder()
        .title(gettext("Template"))
        .model(&gtk::StringList::new(&refs))
        .selected(0)
        .build();
    let (state, templates) = (state.clone(), templates.to_vec());
    combo.connect_selected_notify(move |row| {
        let idx = row.selected() as usize;
        if idx == 0 {
            return;
        }
        if let Some(tpl) = templates.get(idx - 1) {
            apply_template(&state, tpl);
        }
    });
    let group = libadwaita::PreferencesGroup::new();
    group.add(&combo);
    group
}

fn apply_template(state: &EditorState, tpl: &PluginTemplate) {
    state.name.set_text(&tpl.title);
    state.description.set_text(&tpl.description);
    let mut keys = state.trigger_keys.borrow_mut();
    let pos = keys
        .iter()
        .position(|k| k == &tpl.trigger)
        .unwrap_or_else(|| {
            keys.push(tpl.trigger.clone());
            let labels: Vec<&str> = keys.iter().map(String::as_str).collect();
            state
                .trigger
                .set_model(Some(&gtk::StringList::new(&labels)));
            keys.len() - 1
        });
    drop(keys);
    state.trigger.set_selected(pos as u32);
    clear_steps(state);
    for step in &tpl.steps {
        add_step(state, step.clone());
    }
}

fn wire_editor(state: &EditorState, add_step_btn: &gtk::Button, save_btn: &gtk::Button) {
    let s_add = state.clone();
    add_step_btn.connect_clicked(move |_| {
        let default_method = s_add
            .methods
            .first()
            .map(|m| m.key.clone())
            .unwrap_or_default();
        add_step(
            &s_add,
            WorkflowStep {
                method: default_method,
                config: None,
                enabled: true,
            },
        );
    });
    let s_save = state.clone();
    save_btn.connect_clicked(move |_| save(&s_save));
}

fn clear_steps(state: &EditorState) {
    for row in state.steps.borrow_mut().drain(..) {
        state.steps_box.remove(&row.widget);
    }
}

fn add_step(state: &EditorState, step: WorkflowStep) {
    let row = build_step_row(&state.steps_box, &state.steps, &state.methods, &step);
    state.steps_box.append(&row.widget);
    state.steps.borrow_mut().push(row);
}

fn collect_draft(state: &EditorState) -> Result<WorkflowDraft, String> {
    let keys = state.trigger_keys.borrow();
    let trigger = keys
        .get(state.trigger.selected() as usize)
        .cloned()
        .unwrap_or_else(|| "AssetCreate".to_string());
    let mut steps = Vec::new();
    for (idx, row) in state.steps.borrow().iter().enumerate() {
        let method = row.method.text().trim().to_string();
        if method.is_empty() {
            return Err(fill(
                gettext("Step {n} needs a plugin method key."),
                &[("n", &(idx + 1).to_string())],
            ));
        }
        let buf = row.config.buffer();
        let text = buf.text(&buf.start_iter(), &buf.end_iter(), false);
        let config = parse_step_config(&text).map_err(|err| {
            fill(
                gettext("Step {n} config is invalid: {err}"),
                &[("n", &(idx + 1).to_string()), ("err", &err)],
            )
        })?;
        steps.push(WorkflowStep {
            method,
            config,
            enabled: row.enabled.is_active(),
        });
    }
    Ok(WorkflowDraft {
        name: non_empty(&state.name.text()),
        description: non_empty(&state.description.text()),
        enabled: state.enabled.is_active(),
        logging: state.logging.is_active(),
        trigger,
        steps,
    })
}

fn non_empty(text: &str) -> Option<String> {
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn save(state: &EditorState) {
    let draft = match collect_draft(state) {
        Ok(draft) => draft,
        Err(msg) => {
            show_alert_dialog(&state.ui, &gettext("Invalid Workflow"), &msg);
            return;
        }
    };
    let (ui, dialog, editing_id) = (
        state.ui.clone(),
        state.dialog.clone(),
        state.editing_id.clone(),
    );
    glib::MainContext::default().spawn_local(async move {
        let is_edit = editing_id.is_some();
        let result = match editing_id {
            Some(id) => {
                let body = serde_json::to_value(&draft).unwrap_or_default();
                ui.ctx.api_client.update_workflow(&id, body).await
            }
            None => ui.ctx.api_client.create_workflow(&draft).await,
        };
        match result {
            Ok(saved) => {
                dialog.close();
                super::replace_workflow(&ui, saved);
            }
            Err(err) => {
                let perm = if is_edit {
                    "workflow.update"
                } else {
                    "workflow.create"
                };
                show_alert_dialog(
                    &ui,
                    &gettext("Could Not Save Workflow"),
                    &fill(
                        gettext("{err}\n\nYour API key needs the '{permission}' permission."),
                        &[("err", &err), ("permission", perm)],
                    ),
                );
            }
        }
    });
}
