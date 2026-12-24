//! Bulk selection and sort controls for the People page (`PUT /api/people`).

use crate::i18n::{fill, plural_n};
use gettextrs::{gettext, ngettext};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use gtk::prelude::*;

use crate::api_client::Person;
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
    pub hide_btn: gtk::Button,
    pub unhide_btn: gtk::Button,
    pub clear_btn: gtk::Button,
}

impl BulkState {
    pub(super) fn new() -> Self {
        let count = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let hide_btn = gtk::Button::builder()
            .label(gettext("Hide"))
            .css_classes(["flat"])
            .build();
        let unhide_btn = gtk::Button::builder()
            .label(gettext("Unhide"))
            .css_classes(["flat"])
            .build();
        let clear_btn = gtk::Button::builder()
            .icon_name("edit-clear-symbolic")
            .tooltip_text(gettext("Clear selection"))
            .css_classes(["flat"])
            .build();
        let inner = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(6)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(12)
            .margin_end(12)
            .css_classes(["toolbar"])
            .build();
        inner.append(&count);
        inner.append(&clear_btn);
        inner.append(&hide_btn);
        inner.append(&unhide_btn);
        let bar = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideDown)
            .reveal_child(false)
            .child(&inner)
            .build();
        Self {
            active: Cell::new(false),
            sort: Cell::new(PeopleSort::Favorites),
            selected: RefCell::default(),
            bar,
            count,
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
        self.hide_btn.set_sensitive(n > 0);
        self.unhide_btn.set_sensitive(n > 0);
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
    let ui = ui.clone();
    toggle.connect_toggled(move |btn| {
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
    });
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
    let ui_sel = ui.clone();
    select_toggle.connect_toggled(move |btn| {
        ui_sel.people.bulk.active.set(btn.is_active());
        if !btn.is_active() {
            ui_sel.people.bulk.clear();
        } else {
            ui_sel.people.bulk.sync();
        }
        super::render(&ui_sel);
    });
    let ui_sort = ui.clone();
    sort.connect_selected_notify(move |dd| {
        let mode = if dd.selected() == 1 {
            PeopleSort::Name
        } else {
            PeopleSort::Favorites
        };
        ui_sort.people.bulk.sort.set(mode);
        super::render(&ui_sort);
    });
    let ui_clear = ui.clone();
    ui.people.bulk.clear_btn.connect_clicked(move |_| {
        ui_clear.people.bulk.clear();
        super::render(&ui_clear);
    });
    let ui_hide = ui.clone();
    ui.people
        .bulk
        .hide_btn
        .connect_clicked(move |_| apply_hidden(&ui_hide, true));
    let ui_unhide = ui.clone();
    ui.people
        .bulk
        .unhide_btn
        .connect_clicked(move |_| apply_hidden(&ui_unhide, false));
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
