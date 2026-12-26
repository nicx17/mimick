//! Bulk selection and sort controls for the People page (`PUT /api/people`).

use crate::i18n::{fill, plural_n};
use gettextrs::{gettext, ngettext};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use glib::clone;
use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::api_client::{Person, PersonUpdate};
use crate::library::LibraryWindowUi;
use crate::library::context_menu::show_alert_dialog;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PeopleSort {
    Favorites,
    Name,
}

pub(super) struct BulkState {
    pub active: Cell<bool>,
    pub sort: Cell<PeopleSort>,
    pub selected: RefCell<HashSet<String>>,
    pub bar: gtk::Revealer,
    pub count: gtk::Label,
    pub share_btn: gtk::Button,
    pub hide_btn: gtk::Button,
    pub unhide_btn: gtk::Button,
    pub clear_btn: gtk::Button,
}

fn flat_button(label: &str) -> gtk::Button {
    gtk::Button::builder()
        .label(label)
        .css_classes(["flat"])
        .build()
}

fn build_bulk_bar(widgets: &[&gtk::Widget]) -> gtk::Revealer {
    let inner = libadwaita::WrapBox::builder()
        .child_spacing(6)
        .line_spacing(6)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(12)
        .margin_end(12)
        .css_classes(["toolbar"])
        .build();
    for widget in widgets {
        inner.append(*widget);
    }
    gtk::Revealer::builder()
        .transition_type(gtk::RevealerTransitionType::SlideDown)
        .reveal_child(false)
        .child(&inner)
        .build()
}

impl BulkState {
    pub(super) fn new() -> Self {
        let count = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let share_btn = flat_button(&gettext("Share…"));
        share_btn.set_visible(false);
        let hide_btn = flat_button(&gettext("Hide"));
        let unhide_btn = flat_button(&gettext("Unhide"));
        let clear_btn = gtk::Button::builder()
            .icon_name("edit-clear-symbolic")
            .tooltip_text(gettext("Clear selection"))
            .css_classes(["flat"])
            .build();
        let bar = build_bulk_bar(&[
            count.upcast_ref(),
            clear_btn.upcast_ref(),
            share_btn.upcast_ref(),
            hide_btn.upcast_ref(),
            unhide_btn.upcast_ref(),
        ]);
        Self {
            active: Cell::new(false),
            sort: Cell::new(PeopleSort::Favorites),
            selected: RefCell::default(),
            bar,
            count,
            share_btn,
            hide_btn,
            unhide_btn,
            clear_btn,
        }
    }

    pub(super) fn sync(&self) {
        let n = self.selected.borrow().len();
        self.bar.set_reveal_child(self.active.get());
        self.count.set_label(&fill(
            ngettext("{n} selected", "{n} selected", plural_n(n)),
            &[("n", &n.to_string())],
        ));
        self.share_btn.set_sensitive(n > 0);
        self.hide_btn.set_sensitive(n > 0);
        self.unhide_btn.set_sensitive(n > 0);
    }

    pub(super) fn sync_v4(&self, is_v4: bool) {
        self.share_btn.set_visible(is_v4);
    }

    pub(super) fn toggle_id(&self, id: &str) {
        let mut selected = self.selected.borrow_mut();
        if !selected.remove(id) {
            selected.insert(id.to_string());
        }
        drop(selected);
        self.sync();
    }

    pub(super) fn clear(&self) {
        self.selected.borrow_mut().clear();
        self.sync();
    }
}

pub(super) fn unnamed_toggle() -> gtk::ToggleButton {
    gtk::ToggleButton::builder()
        .icon_name("avatar-default-symbolic")
        .tooltip_text(gettext("Show unnamed people"))
        .active(true)
        .build()
}

pub(super) fn connect_unnamed(ui: &Rc<LibraryWindowUi>, toggle: &gtk::ToggleButton) {
    toggle.connect_toggled(clone!(
        #[weak]
        ui,
        move |btn| {
            let active = btn.is_active();
            btn.set_tooltip_text(Some(&if active {
                gettext("Hide unnamed people")
            } else {
                gettext("Show unnamed people")
            }));
            {
                let mut config = ui.ctx.config.write();
                if config.data.show_unnamed_faces != active {
                    config.data.show_unnamed_faces = active;
                    if !config.save() {
                        log::error!("Failed to save config after toggling show_unnamed_faces");
                    }
                }
            }
            super::render(&ui);
        }
    ));
}

pub(super) fn build_toolbar(
    show_unnamed: &gtk::ToggleButton,
) -> (
    libadwaita::WrapBox,
    gtk::SearchEntry,
    gtk::ToggleButton,
    gtk::ToggleButton,
    gtk::DropDown,
) {
    let search = gtk::SearchEntry::builder()
        .placeholder_text(gettext("Search people"))
        .hexpand(true)
        .max_width_chars(24)
        .build();
    let sort = sort_dropdown();
    let show_hidden = gtk::ToggleButton::builder()
        .icon_name("view-reveal-symbolic")
        .tooltip_text(gettext("Show hidden people"))
        .build();
    let select_toggle = gtk::ToggleButton::builder()
        .icon_name("checkbox-symbolic")
        .tooltip_text(gettext("Select people"))
        .build();
    let buttons = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(6)
        .build();
    buttons.append(&sort);
    buttons.append(show_unnamed);
    buttons.append(&show_hidden);
    buttons.append(&select_toggle);
    let toolbar = libadwaita::WrapBox::builder()
        .child_spacing(6)
        .line_spacing(6)
        .margin_top(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    toolbar.append(&search);
    toolbar.append(&buttons);
    (toolbar, search, show_hidden, select_toggle, sort)
}

pub(super) fn sort_dropdown() -> gtk::DropDown {
    let model = gtk::StringList::new(&[&gettext("Favorites"), &gettext("Name")]);
    gtk::DropDown::builder()
        .model(&model)
        .tooltip_text(gettext("Sort people"))
        .build()
}

pub(super) fn sort_people(shown: &mut [&Person], mode: PeopleSort) {
    match mode {
        PeopleSort::Favorites => {
            shown.sort_by(|a, b| {
                (!a.is_favorite)
                    .cmp(&!b.is_favorite)
                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            });
        }
        PeopleSort::Name => {
            shown.sort_by(|a, b| {
                a.name
                    .is_empty()
                    .cmp(&b.name.is_empty())
                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            });
        }
    }
}

pub(super) fn selection_badge(selected: bool) -> gtk::Image {
    let icon = if selected {
        "object-select-symbolic"
    } else {
        "checkbox-symbolic"
    };
    gtk::Image::builder()
        .icon_name(icon)
        .halign(gtk::Align::Start)
        .valign(gtk::Align::Start)
        .margin_top(6)
        .margin_start(6)
        .css_classes(if selected {
            ["circular", "suggested-action"]
        } else {
            ["circular", "osd"]
        })
        .build()
}

pub(super) fn connect(
    ui: &Rc<LibraryWindowUi>,
    select_toggle: &gtk::ToggleButton,
    sort: &gtk::DropDown,
) {
    select_toggle.connect_toggled(clone!(
        #[weak]
        ui,
        move |btn| {
            ui.people.bulk.active.set(btn.is_active());
            if !btn.is_active() {
                ui.people.bulk.clear();
            } else {
                ui.people.bulk.sync();
            }
            super::render(&ui);
        }
    ));
    sort.connect_selected_notify(clone!(
        #[weak]
        ui,
        move |dd| {
            let mode = if dd.selected() == 1 {
                PeopleSort::Name
            } else {
                PeopleSort::Favorites
            };
            ui.people.bulk.sort.set(mode);
            super::render(&ui);
        }
    ));
    ui.people.bulk.clear_btn.connect_clicked(clone!(
        #[weak]
        ui,
        move |_| {
            ui.people.bulk.clear();
            super::render(&ui);
        }
    ));
    connect_bulk_buttons(ui);
}

fn connect_bulk_buttons(ui: &Rc<LibraryWindowUi>) {
    ui.people.bulk.share_btn.connect_clicked(clone!(
        #[weak]
        ui,
        move |_| share_selected(&ui)
    ));
    ui.people.bulk.hide_btn.connect_clicked(clone!(
        #[weak]
        ui,
        move |_| apply_hidden(&ui, true)
    ));
    ui.people.bulk.unhide_btn.connect_clicked(clone!(
        #[weak]
        ui,
        move |_| apply_hidden(&ui, false)
    ));
}

fn share_selected(ui: &Rc<LibraryWindowUi>) {
    let ids = ui.people.bulk.selected.borrow();
    if ids.is_empty() {
        return;
    }
    let mut seen = HashSet::new();
    let people: Vec<Person> = ui
        .people
        .people
        .borrow()
        .iter()
        .chain(ui.people.found.borrow().iter())
        .filter(|p| ids.contains(&p.id) && seen.insert(p.id.clone()))
        .cloned()
        .collect();
    drop(ids);
    super::super::people_share_dialog::present(ui, people);
}

fn apply_hidden(ui: &Rc<LibraryWindowUi>, hidden: bool) {
    let ids: Vec<String> = ui.people.bulk.selected.borrow().iter().cloned().collect();
    if ids.is_empty() {
        return;
    }
    let ui = ui.clone();
    glib::MainContext::default().spawn_local(async move {
        if let Err(err) = ui.ctx.api_client.set_people_hidden(&ids, hidden).await {
            show_alert_dialog(&ui, &gettext("Could Not Update People"), &err);
            return;
        }
        let id_set: HashSet<&str> = ids.iter().map(String::as_str).collect();
        for list in [&ui.people.people, &ui.people.found] {
            for person in list.borrow_mut().iter_mut() {
                if id_set.contains(person.id.as_str()) {
                    person.is_hidden = hidden;
                }
            }
        }
        ui.people.bulk.clear();
        super::render(&ui);
    });
}

pub(super) fn edit_birthday(ui: &Rc<LibraryWindowUi>, person: &Person) {
    let calendar = gtk::Calendar::builder().halign(gtk::Align::Center).build();
    if let Some((year, month, day)) = person.birth_date.as_deref().and_then(parse_date) {
        calendar.set_year(year);
        calendar.set_month(month - 1);
        calendar.set_day(day);
    }
    let dialog = libadwaita::AlertDialog::builder()
        .heading(gettext("Set Birthday"))
        .body(fill(
            gettext("Immich shows {name}'s age on photos."),
            &[("name", &super::display_name(person))],
        ))
        .extra_child(&calendar)
        .build();
    dialog.add_response("cancel", &gettext("Cancel"));
    if person.birth_date.is_some() {
        dialog.add_response("clear", &gettext("Remove"));
        dialog.set_response_appearance("clear", libadwaita::ResponseAppearance::Destructive);
    }
    dialog.add_response("save", &gettext("Save"));
    dialog.set_response_appearance("save", libadwaita::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("save"));
    dialog.set_close_response("cancel");
    let (ui_save, person_id) = (ui.clone(), person.id.clone());
    dialog.connect_response(None, move |_, response| {
        let birth_date = match response {
            "save" => Some(format!(
                "{:04}-{:02}-{:02}",
                calendar.year(),
                calendar.month() + 1,
                calendar.day()
            )),
            "clear" => None,
            _ => return,
        };
        let update = PersonUpdate {
            birth_date: Some(birth_date),
            ..PersonUpdate::default()
        };
        super::save(&ui_save, &person_id, update);
    });
    dialog.present(Some(&ui.window));
}

pub(super) fn parse_date(date: &str) -> Option<(i32, i32, i32)> {
    let mut parts = date.get(..10)?.split('-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok()?;
    let day = parts.next()?.parse().ok()?;
    Some((year, month, day))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(id: &str, name: &str, fav: bool) -> Person {
        Person {
            id: id.into(),
            name: name.into(),
            is_hidden: false,
            birth_date: None,
            is_favorite: fav,
        }
    }

    #[test]
    fn sort_people_orders_by_favorites_or_name() {
        let a = person("1", "Zoe", true);
        let b = person("2", "Amy", false);
        let c = person("3", "", false);
        let mut list = vec![&b, &c, &a];
        sort_people(&mut list, PeopleSort::Favorites);
        assert_eq!(list[0].id, "1");
        sort_people(&mut list, PeopleSort::Name);
        assert_eq!(
            list.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            vec!["2", "1", "3"]
        );
    }
}
