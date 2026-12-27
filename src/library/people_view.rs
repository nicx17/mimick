use crate::i18n::fill;
use gettextrs::gettext;
use std::cell::RefCell;
use std::rc::Rc;

use glib::clone;
use gtk::prelude::*;

use crate::api_client::{Person, PersonUpdate};

mod bulk;

use super::LibraryWindowUi;
use super::context_menu::show_alert_dialog;
use super::dialogs::{TextPrompt, popover_menu, prompt_text};
use super::explore_view::spawn_person_thumbnail;
use super::state::LibrarySource;

const AVATAR_SIZE_WIDE: i32 = 136;
const AVATAR_SIZE_NARROW: i32 = 112;

pub(super) struct PeopleView {
    pub root: gtk::Box,
    search: gtk::SearchEntry,
    show_hidden: gtk::ToggleButton,
    show_unnamed: gtk::ToggleButton,
    select_toggle: gtk::ToggleButton,
    sort: gtk::DropDown,
    bulk: bulk::BulkState,
    grid: gtk::FlowBox,
    empty: libadwaita::StatusPage,
    pub people: RefCell<Vec<Person>>,
    /// People the server found by name who weren't among those loaded, for the current search.
    found: RefCell<Vec<Person>>,
}

pub(super) fn build_people_view() -> PeopleView {
    let show_unnamed = bulk::unnamed_toggle();
    let (toolbar, search, show_hidden, select_toggle, sort) = build_toolbar(&show_unnamed);
    let bulk = bulk::BulkState::new();
    let grid = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .homogeneous(true)
        .min_children_per_line(2)
        .max_children_per_line(30)
        .column_spacing(4)
        .row_spacing(12)
        .valign(gtk::Align::Start)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(8)
        .margin_end(8)
        .build();
    let empty = libadwaita::StatusPage::builder()
        .icon_name("avatar-default-symbolic")
        .vexpand(true)
        .visible(false)
        .build();
    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();
    root.append(&toolbar);
    root.append(&bulk.bar);
    root.append(&scrolled(&grid, &empty));
    PeopleView {
        root,
        search,
        show_hidden,
        show_unnamed,
        select_toggle,
        sort,
        bulk,
        grid,
        empty,
        people: RefCell::default(),
        found: RefCell::default(),
    }
}

fn build_toolbar(
    show_unnamed: &gtk::ToggleButton,
) -> (
    libadwaita::WrapBox,
    gtk::SearchEntry,
    gtk::ToggleButton,
    gtk::ToggleButton,
    gtk::DropDown,
) {
    bulk::build_toolbar(show_unnamed)
}

fn scrolled(grid: &gtk::FlowBox, empty: &libadwaita::StatusPage) -> gtk::ScrolledWindow {
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .build();
    content.append(grid);
    content.append(empty);
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&content)
        .build()
}

pub(super) fn connect_people_view(ui: Rc<LibraryWindowUi>) {
    ui.people.search.connect_search_changed(clone!(
        #[weak]
        ui,
        move |_| {
            ui.people.found.borrow_mut().clear();
            render(&ui);
            search_server(&ui);
        }
    ));
    ui.people.show_hidden.connect_toggled(clone!(
        #[weak]
        ui,
        move |button| {
            button.set_icon_name(if button.is_active() {
                "view-conceal-symbolic"
            } else {
                "view-reveal-symbolic"
            });
            button.set_tooltip_text(Some(&if button.is_active() {
                gettext("Hide hidden people")
            } else {
                gettext("Show hidden people")
            }));
            render(&ui);
        }
    ));
    bulk::connect(&ui, &ui.people.select_toggle, &ui.people.sort);
    bulk::connect_unnamed(&ui, &ui.people.show_unnamed);
    ui.split.connect_collapsed_notify(clone!(
        #[weak]
        ui,
        move |_| {
            if ui.content_stack.visible_child_name().as_deref() == Some("people")
                && !ui.people.people.borrow().is_empty()
            {
                render(&ui);
            }
        }
    ));
}

pub(super) fn show(ui: &Rc<LibraryWindowUi>) {
    let show_unnamed = ui.ctx.config.read().data.show_unnamed_faces;
    ui.people.show_unnamed.set_active(show_unnamed);
    ui.people
        .show_unnamed
        .set_tooltip_text(Some(&if show_unnamed {
            gettext("Hide unnamed people")
        } else {
            gettext("Show unnamed people")
        }));
    ui.content_stack.set_visible_child_name("people");
    ui.people.bulk.sync_v4(super::album_edit::is_immich_v4(ui));
    reload(ui.clone());
}

pub(super) fn reload(ui: Rc<LibraryWindowUi>) {
    if ui.ctx.offline.is_offline() {
        if ui.people.people.borrow().is_empty() {
            ui.people.grid.set_visible(false);
            super::offline_ui::show_offline_status(&ui.people.empty);
        } else {
            render(&ui);
        }
        return;
    }
    glib::MainContext::default().spawn_local(async move {
        match ui.ctx.api_client.fetch_people(true).await {
            Ok(people) => {
                *ui.people.people.borrow_mut() = people;
                render(&ui);
            }
            Err(err) => {
                if ui.people.people.borrow().is_empty() && ui.ctx.offline.is_offline() {
                    ui.people.grid.set_visible(false);
                    super::offline_ui::show_offline_status(&ui.people.empty);
                } else {
                    super::offline_ui::show_page_load_error(
                        &ui,
                        &gettext("Could Not Load People"),
                        &err,
                        Some("person.read"),
                    );
                }
            }
        }
    });
}

fn render(ui: &Rc<LibraryWindowUi>) {
    let view = &ui.people;
    while let Some(child) = view.grid.first_child() {
        view.grid.remove(&child);
    }
    let query = view.search.text().to_lowercase();
    let mut people = view.people.borrow().clone();
    people.extend(view.found.borrow().iter().cloned());
    let mut shown = visible_people(
        &people,
        &query,
        view.show_hidden.is_active(),
        view.show_unnamed.is_active(),
    );
    bulk::sort_people(&mut shown, view.bulk.sort.get());
    for person in &shown {
        view.grid.append(&person_tile(ui, person));
    }
    let (title, description) = if people.is_empty() {
        (
            &gettext("No People"),
            &gettext("People appear here once Immich has recognized faces in your photos."),
        )
    } else {
        (
            &gettext("No Matches"),
            &gettext("No one matches your search."),
        )
    };
    view.empty.set_title(title);
    view.empty.set_description(Some(description));
    view.empty.set_visible(shown.is_empty());
    view.grid.set_visible(!shown.is_empty());
}

/// Ask the server too: the People page loads only the first 500 people.
fn search_server(ui: &Rc<LibraryWindowUi>) {
    let query = ui.people.search.text().trim().to_string();
    if query.chars().count() < 2 {
        return;
    }
    let ui = ui.clone();
    glib::MainContext::default().spawn_local(async move {
        let found = ui.ctx.api_client.search_people(&query).await;
        if ui.people.search.text().trim() != query {
            return;
        }
        match found {
            Ok(found) => {
                let loaded = ui.people.people.borrow();
                let new: Vec<Person> = found
                    .into_iter()
                    .filter(|person| loaded.iter().all(|known| known.id != person.id))
                    .collect();
                drop(loaded);
                if !new.is_empty() {
                    ui.people.found.replace(new);
                    render(&ui);
                }
            }
            Err(err) => log::debug!("People search failed: {err}"),
        }
    });
}

fn visible_people<'a>(
    people: &'a [Person],
    query: &str,
    show_hidden: bool,
    show_unnamed: bool,
) -> Vec<&'a Person> {
    let mut shown: Vec<&Person> = people
        .iter()
        .filter(|person| show_hidden || !person.is_hidden)
        .filter(|person| show_unnamed || !person.name.trim().is_empty())
        .filter(|person| query.is_empty() || person.name.to_lowercase().contains(query))
        .collect();
    shown.sort_by_key(|person| !person.is_favorite);
    shown
}

fn tile_avatar(ui: &LibraryWindowUi, person: &Person) -> gtk::Overlay {
    let size = if ui.split.is_collapsed() {
        AVATAR_SIZE_NARROW
    } else {
        AVATAR_SIZE_WIDE
    };
    let overlay = gtk::Overlay::builder()
        .child(&avatar(ui, person, size))
        .halign(gtk::Align::Center)
        .build();
    if person.is_favorite {
        let badge = gtk::Image::builder()
            .icon_name("mimick-heart-filled-symbolic")
            .halign(gtk::Align::End)
            .valign(gtk::Align::End)
            .tooltip_text(gettext("Favorite"))
            .css_classes(["mimick-person-favorite"])
            .build();
        overlay.add_overlay(&badge);
    }
    overlay
}

pub(super) fn display_name(person: &Person) -> std::borrow::Cow<'_, str> {
    if person.name.is_empty() {
        gettext("Unnamed").into()
    } else {
        person.name.as_str().into()
    }
}

pub(super) fn avatar(ui: &LibraryWindowUi, person: &Person, size: i32) -> libadwaita::Avatar {
    let avatar = libadwaita::Avatar::new(size, Some(&person.name), true);
    let avatar_for_image = avatar.clone();
    spawn_person_thumbnail(ui.ctx.clone(), person.id.clone(), move |texture| {
        avatar_for_image.set_custom_image(Some(texture))
    });
    avatar
}

fn person_tile(ui: &Rc<LibraryWindowUi>, person: &Person) -> gtk::Overlay {
    let inner = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .halign(gtk::Align::Center)
        .build();
    inner.append(&tile_avatar(ui, person));
    inner.append(&name_label(person));
    let open = gtk::Button::builder()
        .child(&inner)
        .tooltip_text(fill(
            gettext("Show photos of {name}"),
            &[("name", &display_name(person))],
        ))
        .css_classes(["flat", "mimick-tile-btn"])
        .build();
    if person.is_hidden {
        open.set_opacity(0.5);
    }
    let (id, name) = (person.id.clone(), display_name(person).to_string());
    open.connect_clicked(clone!(
        #[weak]
        ui,
        move |_| {
            if ui.people.bulk.active.get() {
                ui.people.bulk.toggle_id(&id);
                render(&ui);
                return;
            }
            super::navigation::navigate_source(
                &ui,
                LibrarySource::Person {
                    id: id.clone(),
                    name: name.clone(),
                },
            );
        }
    ));
    let tile = gtk::Overlay::builder().child(&open).build();
    if ui.people.bulk.active.get() {
        let selected = ui.people.bulk.selected.borrow().contains(&person.id);
        tile.add_overlay(&bulk::selection_badge(selected));
    } else {
        tile.add_overlay(&menu_button(ui, person));
    }
    tile
}

/// The tile's name, dimmed for someone not yet named.
fn name_label(person: &Person) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(display_name(person))
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .max_width_chars(14)
        .build();
    if person.name.is_empty() {
        label.add_css_class("dim-label");
    }
    label
}

/// The ⋯ button in the tile's corner with the person's actions.
fn menu_button(ui: &Rc<LibraryWindowUi>, person: &Person) -> gtk::MenuButton {
    let menu = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .tooltip_text(gettext("More"))
        .halign(gtk::Align::End)
        .valign(gtk::Align::Start)
        .css_classes(["circular", "osd"])
        .build();
    popover_menu(&menu, person_menu_items(ui, person));
    menu
}

pub(super) fn person_menu_items(
    ui: &Rc<LibraryWindowUi>,
    person: &Person,
) -> Vec<(String, Box<dyn Fn()>)> {
    let rename_label = if person.name.is_empty() {
        gettext("Add Name…")
    } else {
        gettext("Rename…")
    };
    let hide_label = if person.is_hidden {
        gettext("Unhide")
    } else {
        gettext("Hide")
    };
    let favorite_label = if person.is_favorite {
        gettext("Remove from Favorites")
    } else {
        gettext("Add to Favorites")
    };
    let mut items = vec![
        menu_item(ui, person, rename_label, rename),
        menu_item(ui, person, favorite_label, |ui, person| {
            set_favorite(ui, person, !person.is_favorite);
        }),
        menu_item(ui, person, gettext("Set Birthday…"), bulk::edit_birthday),
        menu_item(ui, person, hide_label, |ui, person| {
            set_hidden(ui, person, !person.is_hidden);
        }),
        menu_item(
            ui,
            person,
            gettext("Merge People…"),
            super::person_merge_dialog::present,
        ),
    ];
    if super::album_edit::is_immich_v4(ui) {
        items.push(menu_item(ui, person, gettext("Share…"), |ui, person| {
            super::people_share_dialog::present(ui, vec![person.clone()])
        }));
    }
    items
}

/// A menu entry that runs `action` on its own copy of `ui` and `person`.
fn menu_item(
    ui: &Rc<LibraryWindowUi>,
    person: &Person,
    label: String,
    action: fn(&Rc<LibraryWindowUi>, &Person),
) -> (String, Box<dyn Fn()>) {
    let (weak, person) = (Rc::downgrade(ui), person.clone());
    (
        label,
        Box::new(move || {
            if let Some(ui) = weak.upgrade() {
                action(&ui, &person);
            }
        }),
    )
}

fn set_hidden(ui: &Rc<LibraryWindowUi>, person: &Person, hidden: bool) {
    let update = PersonUpdate {
        is_hidden: Some(hidden),
        ..PersonUpdate::default()
    };
    save(ui, &person.id, update);
}

fn save(ui: &Rc<LibraryWindowUi>, person_id: &str, update: PersonUpdate) {
    let (ui, person_id) = (ui.clone(), person_id.to_string());
    glib::MainContext::default().spawn_local(async move {
        if let Err(err) = ui.ctx.api_client.update_person(&person_id, &update).await {
            show_alert_dialog(&ui, &gettext("Could Not Update Person"), &err);
            return;
        }
        for list in [&ui.people.people, &ui.people.found] {
            if let Some(person) = list
                .borrow_mut()
                .iter_mut()
                .find(|person| person.id == person_id)
            {
                apply_update(person, &update);
            }
        }
        render(&ui);
        super::source_header::refresh(&ui);
    });
}

pub(super) fn set_favorite(ui: &Rc<LibraryWindowUi>, person: &Person, favorite: bool) {
    let update = PersonUpdate {
        is_favorite: Some(favorite),
        ..PersonUpdate::default()
    };
    save(ui, &person.id, update);
}

fn apply_update(person: &mut Person, update: &PersonUpdate) {
    if let Some(name) = &update.name {
        person.name = name.clone();
    }
    if let Some(hidden) = update.is_hidden {
        person.is_hidden = hidden;
    }
    if let Some(favorite) = update.is_favorite {
        person.is_favorite = favorite;
    }
    if let Some(birth_date) = &update.birth_date {
        person.birth_date = birth_date.clone();
    }
}

fn rename(ui: &Rc<LibraryWindowUi>, person: &Person) {
    let ui_save = ui.clone();
    let person_id = person.id.clone();
    prompt_text(
        ui,
        TextPrompt {
            heading: &if person.name.is_empty() {
                gettext("Add Name")
            } else {
                gettext("Rename Person")
            },
            body: &gettext("This name is used in search and on the People page."),
            initial: &person.name,
            placeholder: &gettext("Name"),
            accept: &gettext("Save"),
        },
        move |name| {
            let update = PersonUpdate {
                name: Some(name),
                ..PersonUpdate::default()
            };
            save(&ui_save, &person_id, update);
        },
    );
}

#[cfg(test)]
use bulk::parse_date;
#[cfg(test)]
mod tests;
