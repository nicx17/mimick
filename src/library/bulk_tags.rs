//! Bulk tagging dialog for the selection bar.
//!
//! Uses Immich v4.0.0's `POST /api/tags/assets/search` to pre-check tags (All / Some / None)
//! and `DELETE /api/tags/assets` on Apply; older v3 servers get explicit Add / Remove buttons.

use crate::i18n::{fill, plural_n};
use gettextrs::{gettext, ngettext};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::api_client::{Tag, TagAssetMembership};

use super::LibraryWindowUi;
use super::context_menu::show_error_toast;

/// Initial tag coverage across the selected assets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TagState {
    None,
    Some(usize),
    All,
}

/// Desired change for a tag in tri-state (Immich v4.0.0+) mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TagChoice {
    Keep,
    Add,
    Remove,
}

#[derive(Clone)]
struct DialogState {
    ui: Rc<LibraryWindowUi>,
    dialog: libadwaita::Dialog,
    asset_ids: Rc<Vec<String>>,
    tags: Rc<RefCell<Vec<Tag>>>,
    memberships: Rc<RefCell<Option<HashMap<String, usize>>>>,
    choices: Rc<RefCell<HashMap<String, TagChoice>>>,
    entry: gtk::SearchEntry,
    list: gtk::ListBox,
    status: gtk::Label,
    apply_btn: gtk::Button,
}

pub(super) fn present(ui: &Rc<LibraryWindowUi>, asset_ids: Vec<String>) {
    let heading = fill(
        ngettext("Tag {n} Photo", "Tag {n} Photos", plural_n(asset_ids.len())),
        &[("n", &asset_ids.len().to_string())],
    );
    let dialog = libadwaita::Dialog::builder()
        .title(&heading)
        .content_width(420)
        .content_height(480)
        .build();
    let state = build_dialog(ui, &dialog, asset_ids);
    state.wire();
    state.load();
    dialog.present(Some(&ui.window));
}

fn build_dialog(
    ui: &Rc<LibraryWindowUi>,
    dialog: &libadwaita::Dialog,
    asset_ids: Vec<String>,
) -> DialogState {
    let apply_btn = gtk::Button::builder()
        .label(gettext("Apply"))
        .css_classes(["suggested-action"])
        .visible(false)
        .sensitive(false)
        .build();
    let header = libadwaita::HeaderBar::new();
    header.pack_end(&apply_btn);
    let entry = gtk::SearchEntry::builder()
        .placeholder_text(gettext("Find or create a tag"))
        .build();
    let status = gtk::Label::builder()
        .label(gettext("Loading tags…"))
        .xalign(0.0)
        .wrap(true)
        .css_classes(["dim-label"])
        .build();
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    let content = build_dialog_body(&entry, &status, &list);
    let view = libadwaita::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&content));
    dialog.set_child(Some(&view));
    DialogState {
        ui: ui.clone(),
        dialog: dialog.clone(),
        asset_ids: Rc::new(asset_ids),
        tags: Rc::default(),
        memberships: Rc::default(),
        choices: Rc::default(),
        entry,
        list,
        status,
        apply_btn,
    }
}

fn build_dialog_body(
    entry: &gtk::SearchEntry,
    status: &gtk::Label,
    list: &gtk::ListBox,
) -> gtk::Box {
    let scroller = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .propagate_natural_height(false)
        .child(list)
        .build();
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    content.append(entry);
    content.append(status);
    content.append(&scroller);
    content
}

impl DialogState {
    fn wire(&self) {
        let on_search = self.clone();
        self.entry
            .connect_search_changed(move |_| on_search.rebuild());
        let on_apply = self.clone();
        self.apply_btn
            .connect_clicked(move |_| on_apply.apply_changes());
    }

    fn load(&self) {
        let state = self.clone();
        glib::MainContext::default().spawn_local(async move {
            let api = &state.ui.ctx.api_client;
            let (tags_res, mem_res) = tokio::join!(
                api.fetch_tags(),
                api.fetch_tags_for_assets(&state.asset_ids)
            );
            let tags = match tags_res {
                Ok(tags) => tags,
                Err(err) => {
                    state.status.set_label(&err);
                    return;
                }
            };
            let counts = match mem_res {
                Ok(Some(list)) => Some(membership_counts(&list, &state.asset_ids)),
                Ok(None) => None,
                Err(err) => {
                    log::debug!("Tag membership lookup failed; falling back to Add/Remove: {err}");
                    None
                }
            };
            let is_v4 = counts.is_some();
            *state.tags.borrow_mut() = tags;
            *state.memberships.borrow_mut() = counts;
            state.apply_btn.set_visible(is_v4);
            state.rebuild();
        });
    }

    fn rebuild(&self) {
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        let query = self.entry.text().trim().to_string();
        let needle = query.to_lowercase();
        let tags = self.tags.borrow();
        let has_exact = tags.iter().any(|t| t.value.eq_ignore_ascii_case(&query));
        if !query.is_empty() && !has_exact {
            self.list.append(&self.create_row(query));
        }
        let is_v4 = self.memberships.borrow().is_some();
        for tag in tags
            .iter()
            .filter(|t| needle.is_empty() || t.value.to_lowercase().contains(&needle))
        {
            let row = if is_v4 {
                self.check_row(tag)
            } else {
                self.action_row(tag)
            };
            self.list.append(&row);
        }
        self.update_status(tags.is_empty(), is_v4);
    }

    fn update_status(&self, empty: bool, is_v4: bool) {
        let text = if empty {
            gettext("No tags yet. Type a name to create one.")
        } else if is_v4 {
            gettext("Check tags to add or uncheck to remove, then click Apply.")
        } else {
            gettext("Use Add or Remove on each tag.")
        };
        self.status.set_label(&text);
    }

    fn create_row(&self, value: String) -> libadwaita::ActionRow {
        let title = fill(gettext("Create “{tag}”"), &[("tag", &value)]);
        let button = gtk::Button::builder()
            .icon_name("list-add-symbolic")
            .tooltip_text(&title)
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .build();
        let state = self.clone();
        button.connect_clicked(move |_| state.create_and_tag(value.clone()));
        let row = libadwaita::ActionRow::builder()
            .title(title)
            .use_markup(false)
            .activatable_widget(&button)
            .build();
        row.add_suffix(&button);
        row
    }

    fn check_row(&self, tag: &Tag) -> libadwaita::ActionRow {
        let initial = self.initial_state(&tag.id);
        let choice = self
            .choices
            .borrow()
            .get(&tag.id)
            .copied()
            .unwrap_or(TagChoice::Keep);
        let check = gtk::CheckButton::new();
        apply_checkbox_visual(&check, initial, choice);
        let state = self.clone();
        let tag_id = tag.id.clone();
        check.connect_toggled(move |btn| {
            let next = next_choice(initial, btn.is_active());
            state.record_choice(&tag_id, next);
            apply_checkbox_visual(btn, initial, next);
        });
        let row = libadwaita::ActionRow::builder()
            .title(&tag.value)
            .use_markup(false)
            .activatable_widget(&check)
            .build();
        if let TagState::Some(n) = initial {
            row.set_subtitle(&format!("{n} / {}", self.asset_ids.len()));
        }
        row.add_prefix(&check);
        row
    }

    fn action_row(&self, tag: &Tag) -> libadwaita::ActionRow {
        let add = icon_button("list-add-symbolic", &gettext("Add tag"));
        let remove = icon_button("list-remove-symbolic", &gettext("Remove tag"));
        let (st_add, id_add, val_add) = (self.clone(), tag.id.clone(), tag.value.clone());
        add.connect_clicked(move |_| st_add.run_single_tag(id_add.clone(), val_add.clone(), true));
        let (st_rm, id_rm, val_rm) = (self.clone(), tag.id.clone(), tag.value.clone());
        remove.connect_clicked(move |_| st_rm.run_single_tag(id_rm.clone(), val_rm.clone(), false));
        let row = libadwaita::ActionRow::builder()
            .title(&tag.value)
            .use_markup(false)
            .build();
        row.add_suffix(&add);
        row.add_suffix(&remove);
        row
    }

    fn initial_state(&self, tag_id: &str) -> TagState {
        let count = self
            .memberships
            .borrow()
            .as_ref()
            .and_then(|map| map.get(tag_id).copied())
            .unwrap_or(0);
        tag_state(count, self.asset_ids.len())
    }

    fn record_choice(&self, tag_id: &str, choice: TagChoice) {
        let mut choices = self.choices.borrow_mut();
        if choice == TagChoice::Keep {
            choices.remove(tag_id);
        } else {
            choices.insert(tag_id.to_string(), choice);
        }
        self.apply_btn.set_sensitive(!choices.is_empty());
    }

    fn create_and_tag(&self, value: String) {
        let state = self.clone();
        glib::MainContext::default().spawn_local(async move {
            let api = &state.ui.ctx.api_client;
            let tag = match api.create_tag(&value).await {
                Ok(tag) => tag,
                Err(err) => {
                    return show_error_toast(&state.ui, &gettext("Couldn't create tag"), &err);
                }
            };
            if let Err(err) = api.tag_assets(&tag.id, &state.asset_ids).await {
                show_error_toast(&state.ui, &gettext("Couldn't add the tag"), &err);
                return;
            }
            state.ui.toasts.add_toast(libadwaita::Toast::new(&fill(
                gettext("Added tag “{tag}”"),
                &[("tag", &tag.value)],
            )));
            state.dialog.close();
        });
    }

    fn run_single_tag(&self, tag_id: String, value: String, add: bool) {
        let state = self.clone();
        glib::MainContext::default().spawn_local(async move {
            let api = &state.ui.ctx.api_client;
            let res = if add {
                api.tag_assets(&tag_id, &state.asset_ids).await
            } else {
                api.untag_assets(&tag_id, &state.asset_ids).await
            };
            match res {
                Ok(()) => state.toast_single(&value, add),
                Err(err) => show_error_toast(&state.ui, &gettext("Couldn't update tags"), &err),
            }
        });
    }

    fn toast_single(&self, value: &str, add: bool) {
        let template = if add {
            gettext("Added “{tag}” to selected photos")
        } else {
            gettext("Removed “{tag}” from selected photos")
        };
        let message = fill(template, &[("tag", value)]);
        self.ui.toasts.add_toast(libadwaita::Toast::new(&message));
    }

    fn apply_changes(&self) {
        let (to_add, to_remove) = partition_choices(&self.choices.borrow());
        self.dialog.close();
        let state = self.clone();
        glib::MainContext::default().spawn_local(async move {
            let api = &state.ui.ctx.api_client;
            if let Err(err) = api.bulk_tag_assets(&to_add, &state.asset_ids).await {
                show_error_toast(&state.ui, &gettext("Couldn't update tags"), &err);
                return;
            }
            if let Err(err) = api.bulk_untag_assets(&to_remove, &state.asset_ids).await {
                show_error_toast(&state.ui, &gettext("Couldn't update tags"), &err);
                return;
            }
            let message = fill(
                ngettext(
                    "Updated tags on {n} photo",
                    "Updated tags on {n} photos",
                    plural_n(state.asset_ids.len()),
                ),
                &[("n", &state.asset_ids.len().to_string())],
            );
            state.ui.toasts.add_toast(libadwaita::Toast::new(&message));
        });
    }
}

fn icon_button(icon: &str, tooltip: &str) -> gtk::Button {
    gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(tooltip)
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build()
}

fn apply_checkbox_visual(check: &gtk::CheckButton, initial: TagState, choice: TagChoice) {
    let (active, inconsistent) = match (initial, choice) {
        (_, TagChoice::Add) | (TagState::All, TagChoice::Keep) => (true, false),
        (_, TagChoice::Remove) | (TagState::None, TagChoice::Keep) => (false, false),
        (TagState::Some(_), TagChoice::Keep) => (false, true),
    };
    if check.is_active() != active {
        check.set_active(active);
    }
    check.set_inconsistent(inconsistent);
}

fn next_choice(initial: TagState, active: bool) -> TagChoice {
    match (initial, active) {
        (TagState::All, true) | (TagState::None, false) => TagChoice::Keep,
        (TagState::All, false) => TagChoice::Remove,
        (TagState::None | TagState::Some(_), true) => TagChoice::Add,
        (TagState::Some(_), false) => TagChoice::Remove,
    }
}

fn tag_state(present: usize, total: usize) -> TagState {
    if present == 0 || total == 0 {
        TagState::None
    } else if present >= total {
        TagState::All
    } else {
        TagState::Some(present)
    }
}

fn membership_counts(
    memberships: &[TagAssetMembership],
    selected: &[String],
) -> HashMap<String, usize> {
    let wanted: HashSet<&str> = selected.iter().map(String::as_str).collect();
    let mut counts = HashMap::new();
    for entry in memberships {
        let matched = entry
            .asset_ids
            .iter()
            .filter(|id| wanted.contains(id.as_str()))
            .count();
        if matched > 0 {
            counts.insert(entry.tag_id.clone(), matched);
        }
    }
    counts
}

fn partition_choices(choices: &HashMap<String, TagChoice>) -> (Vec<String>, Vec<String>) {
    let mut add = Vec::new();
    let mut remove = Vec::new();
    for (id, choice) in choices {
        match choice {
            TagChoice::Add => add.push(id.clone()),
            TagChoice::Remove => remove.push(id.clone()),
            TagChoice::Keep => {}
        }
    }
    (add, remove)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_state_classifies_none_some_and_all() {
        assert_eq!(tag_state(0, 3), TagState::None);
        assert_eq!(tag_state(2, 3), TagState::Some(2));
        assert_eq!(tag_state(3, 3), TagState::All);
        assert_eq!(tag_state(0, 0), TagState::None);
    }

    #[test]
    fn next_choice_tracks_transitions_from_initial_state() {
        assert_eq!(next_choice(TagState::None, true), TagChoice::Add);
        assert_eq!(next_choice(TagState::None, false), TagChoice::Keep);
        assert_eq!(next_choice(TagState::All, false), TagChoice::Remove);
        assert_eq!(next_choice(TagState::All, true), TagChoice::Keep);
        assert_eq!(next_choice(TagState::Some(1), true), TagChoice::Add);
        assert_eq!(next_choice(TagState::Some(1), false), TagChoice::Remove);
    }

    #[test]
    fn membership_counts_filters_to_selected_ids() {
        let memberships = vec![
            TagAssetMembership {
                tag_id: "t1".into(),
                asset_ids: vec!["a1".into(), "other".into()],
            },
            TagAssetMembership {
                tag_id: "t2".into(),
                asset_ids: vec!["other".into()],
            },
        ];
        let counts = membership_counts(&memberships, &["a1".into(), "a2".into()]);
        assert_eq!(counts.get("t1"), Some(&1));
        assert!(!counts.contains_key("t2"));
    }

    #[test]
    fn partition_choices_splits_adds_and_removes() {
        let mut choices = HashMap::new();
        choices.insert("t1".into(), TagChoice::Add);
        choices.insert("t2".into(), TagChoice::Remove);
        choices.insert("t3".into(), TagChoice::Keep);
        let (add, remove) = partition_choices(&choices);
        assert_eq!(add, vec!["t1"]);
        assert_eq!(remove, vec!["t2"]);
    }
}
