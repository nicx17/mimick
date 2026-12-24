//! Step row widgets and config JSON parsing for the workflow editor.

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use gtk::prelude::*;
use serde_json::Value;

use crate::api_client::{PluginMethod, WorkflowStep};

#[derive(Clone)]
pub(super) struct StepRow {
    pub(super) widget: gtk::Box,
    pub(super) method: gtk::Entry,
    pub(super) enabled: gtk::Switch,
    pub(super) config: gtk::TextView,
}

pub(super) fn build_step_row(
    steps_box: &gtk::Box,
    steps: &Rc<RefCell<Vec<StepRow>>>,
    methods: &[PluginMethod],
    step: &WorkflowStep,
) -> StepRow {
    let widget = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(8)
        .margin_end(8)
        .css_classes(["card"])
        .build();
    let method = gtk::Entry::builder()
        .placeholder_text(gettext("Plugin method key"))
        .text(&step.method)
        .hexpand(true)
        .build();
    let enabled = gtk::Switch::builder()
        .active(step.enabled)
        .tooltip_text(gettext("Enable step"))
        .valign(gtk::Align::Center)
        .build();
    let top = step_header(steps_box, steps, &widget, &method, &enabled);
    let config = config_view(step.config.as_ref());
    let frame = gtk::Frame::builder().child(&config).build();
    widget.append(&top);
    if !methods.is_empty() {
        widget.append(&method_picker(methods, &method));
    }
    widget.append(&frame);
    StepRow {
        widget,
        method,
        enabled,
        config,
    }
}

fn step_header(
    steps_box: &gtk::Box,
    steps: &Rc<RefCell<Vec<StepRow>>>,
    widget: &gtk::Box,
    method: &gtk::Entry,
    enabled: &gtk::Switch,
) -> libadwaita::WrapBox {
    let remove = gtk::Button::builder()
        .icon_name("user-trash-symbolic")
        .tooltip_text(gettext("Remove step"))
        .css_classes(["flat"])
        .build();
    let (box_rm, list_rm, w_rm) = (steps_box.clone(), steps.clone(), widget.clone());
    remove.connect_clicked(move |_| {
        box_rm.remove(&w_rm);
        list_rm.borrow_mut().retain(|r| r.widget != w_rm);
    });
    let top = libadwaita::WrapBox::builder()
        .child_spacing(6)
        .line_spacing(6)
        .build();
    top.append(method);
    top.append(enabled);
    top.append(&remove);
    top
}

fn method_picker(methods: &[PluginMethod], target: &gtk::Entry) -> gtk::DropDown {
    let mut items = vec![gettext("Choose method…")];
    items.extend(methods.iter().map(|m| {
        if m.title.is_empty() {
            m.key.clone()
        } else {
            format!("{} ({})", m.title, m.key)
        }
    }));
    let refs: Vec<&str> = items.iter().map(String::as_str).collect();
    let dropdown = gtk::DropDown::builder()
        .model(&gtk::StringList::new(&refs))
        .selected(0)
        .build();
    let keys: Vec<String> = methods.iter().map(|m| m.key.clone()).collect();
    let entry = target.clone();
    dropdown.connect_selected_notify(move |dd| {
        let idx = dd.selected() as usize;
        if idx > 0
            && let Some(key) = keys.get(idx - 1)
        {
            entry.set_text(key);
        }
    });
    dropdown
}

fn config_view(config: Option<&Value>) -> gtk::TextView {
    let view = gtk::TextView::builder()
        .monospace(true)
        .wrap_mode(gtk::WrapMode::WordChar)
        .height_request(72)
        .top_margin(6)
        .bottom_margin(6)
        .left_margin(6)
        .right_margin(6)
        .build();
    if let Some(cfg) = config
        && !cfg.is_null()
        && let Ok(text) = serde_json::to_string_pretty(cfg)
    {
        view.buffer().set_text(&text);
    }
    view
}

pub(super) fn parse_step_config(raw: &str) -> Result<Option<Value>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return Ok(None);
    }
    let val: Value = serde_json::from_str(trimmed).map_err(|err| err.to_string())?;
    if !val.is_object() {
        return Err(gettext("Step config must be a JSON object or empty."));
    }
    Ok(Some(val))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_empty_or_object_step_config() {
        assert_eq!(parse_step_config("  ").unwrap(), None);
        assert_eq!(parse_step_config("null").unwrap(), None);
        assert!(parse_step_config(r#"{"tag":"raw"}"#).unwrap().is_some());
        assert!(parse_step_config("[1, 2]").is_err());
        assert!(parse_step_config("{bad").is_err());
    }
}
