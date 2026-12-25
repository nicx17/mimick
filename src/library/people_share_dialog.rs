//! Dialog to share one or more people with other Immich users (`PUT /api/people/users`, v4+).

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use gettextrs::{gettext, ngettext};
use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::api_client::{
    OptionalApi, PeopleShareDirection, Person, PersonUserAccess, PersonUserRevoke, PersonUserRole,
    UserSummary,
};
use crate::i18n::{fill, plural_n};

use super::LibraryWindowUi;
use super::album_share_dialog::{addable_users, display_name};
use super::context_menu::show_alert_dialog;

#[derive(Clone)]
struct SharePeopleState {
    ui: Rc<LibraryWindowUi>,
    dialog: libadwaita::Dialog,
    people: Vec<Person>,
    role: libadwaita::ComboRow,
    search: gtk::SearchEntry,
    users_list: gtk::ListBox,
    users_status: gtk::Label,
    existing_group: libadwaita::PreferencesGroup,
    existing_rows: Rc<RefCell<Vec<gtk::Widget>>>,
    users: Rc<RefCell<Vec<UserSummary>>>,
    selected_users: Rc<RefCell<HashSet<String>>>,
    me: Rc<RefCell<Option<String>>>,
    save_btn: gtk::Button,
}

pub(super) fn present(ui: &Rc<LibraryWindowUi>, people: Vec<Person>) {
    if people.is_empty() {
        return;
    }
    let state = build_state(ui, people);
    let s_search = state.clone();
    state
        .search
        .connect_search_changed(move |_| render_users(&s_search));
    let s_save = state.clone();
    state.save_btn.connect_clicked(move |_| submit(&s_save));
    load_data(&state);
    state.dialog.present(Some(&ui.window));
}

fn dialog_heading(people: &[Person]) -> String {
    if people.len() == 1 {
        let name = if people[0].name.is_empty() {
            gettext("Unnamed")
        } else {
            people[0].name.clone()
        };
        fill(gettext("Share {name}"), &[("name", &name)])
    } else {
        fill(
            ngettext(
                "Share {n} Person",
                "Share {n} People",
                plural_n(people.len()),
            ),
            &[("n", &people.len().to_string())],
        )
    }
}

fn build_role_group() -> (libadwaita::PreferencesGroup, libadwaita::ComboRow) {
    let role = libadwaita::ComboRow::builder()
        .title(gettext("Access"))
        .model(&gtk::StringList::new(&[
            &gettext("Read"),
            &gettext("Write"),
            &gettext("Admin"),
        ]))
        .selected(0)
        .build();
    let group = libadwaita::PreferencesGroup::new();
    group.add(&role);
    (group, role)
}

fn build_state(ui: &Rc<LibraryWindowUi>, people: Vec<Person>) -> SharePeopleState {
    let (role_group, role) = build_role_group();
    let existing_group = libadwaita::PreferencesGroup::builder()
        .title(gettext("Currently Shared With"))
        .visible(false)
        .build();
    let search = gtk::SearchEntry::builder()
        .placeholder_text(gettext("Find people by name or email"))
        .build();
    let users_status = gtk::Label::builder()
        .label(gettext("Loading users…"))
        .wrap(true)
        .css_classes(["dim-label"])
        .build();
    let users_list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    let body = build_body(
        &role_group,
        &existing_group,
        &search,
        &users_status,
        &users_list,
    );
    let (dialog, save_btn) = build_dialog(&dialog_heading(&people), &body);
    SharePeopleState {
        ui: ui.clone(),
        dialog,
        people,
        role,
        search,
        users_list,
        users_status,
        existing_group,
        existing_rows: Rc::default(),
        users: Rc::default(),
        selected_users: Rc::default(),
        me: Rc::default(),
        save_btn,
    }
}

fn build_body(
    role_group: &libadwaita::PreferencesGroup,
    existing_group: &libadwaita::PreferencesGroup,
    search: &gtk::SearchEntry,
    users_status: &gtk::Label,
    users_list: &gtk::ListBox,
) -> gtk::Box {
    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(12)
        .margin_bottom(16)
        .margin_start(12)
        .margin_end(12)
        .build();
    body.append(role_group);
    body.append(existing_group);
    body.append(search);
    body.append(users_status);
    body.append(users_list);
    body
}

fn build_dialog(title: &str, body: &gtk::Box) -> (libadwaita::Dialog, gtk::Button) {
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(body)
        .build();
    let save_btn = gtk::Button::builder()
        .label(gettext("Share"))
        .sensitive(false)
        .css_classes(["suggested-action"])
        .build();
    let header = libadwaita::HeaderBar::new();
    header.pack_end(&save_btn);
    let toolbar = libadwaita::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&scroller));
    let dialog = libadwaita::Dialog::builder()
        .title(title)
        .content_width(420)
        .content_height(540)
        .child(&toolbar)
        .build();
    (dialog, save_btn)
}

fn load_data(state: &SharePeopleState) {
    let state = state.clone();
    glib::MainContext::default().spawn_local(async move {
        let me = super::ensure_current_user_id(&state.ui.ctx).await;
        *state.me.borrow_mut() = me;
        match state.ui.ctx.api_client.list_users().await {
            Ok(users) => *state.users.borrow_mut() = users,
            Err(err) => log::warn!("Could not list users for shared people: {err}"),
        }
        render_users(&state);
        if state.people.len() == 1 {
            load_existing(&state, &state.people[0].id).await;
        }
    });
}

async fn load_existing(state: &SharePeopleState, person_id: &str) {
    match state
        .ui
        .ctx
        .api_client
        .fetch_people_users(Some(PeopleShareDirection::SharedBy), Some(person_id))
        .await
    {
        Ok(OptionalApi::Ok(entries)) => render_existing(state, &entries),
        Ok(OptionalApi::Unsupported) => {
            state.users_status.set_visible(true);
            state
                .users_status
                .set_label(&gettext("Sharing people requires Immich v4 or newer."));
        }
        Err(err) => log::debug!("Could not load existing people shares: {err}"),
    }
}

fn render_existing(state: &SharePeopleState, entries: &[PersonUserAccess]) {
    for row in state.existing_rows.borrow_mut().drain(..) {
        state.existing_group.remove(&row);
    }
    state.existing_group.set_visible(!entries.is_empty());
    let mut rows = state.existing_rows.borrow_mut();
    for entry in entries {
        let name = display_name(&entry.shared_with.name, &entry.shared_with.email);
        let row = libadwaita::ActionRow::builder()
            .title(&name)
            .subtitle(role_label(entry.role))
            .use_markup(false)
            .build();
        row.add_suffix(&revoke_button(state, entry));
        state.existing_group.add(&row);
        rows.push(row.upcast());
    }
}

fn revoke_button(state: &SharePeopleState, entry: &PersonUserAccess) -> gtk::Button {
    let btn = gtk::Button::builder()
        .icon_name("user-trash-symbolic")
        .tooltip_text(gettext("Revoke access"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let state = state.clone();
    let revoke = PersonUserRevoke {
        person_id: entry.person_id.clone(),
        shared_with_id: entry.shared_with_id.clone(),
        shared_by_id: Some(entry.shared_by_id.clone()),
    };
    let person_id = entry.person_id.clone();
    btn.connect_clicked(move |_| {
        let (state, revoke, person_id) = (state.clone(), revoke.clone(), person_id.clone());
        glib::MainContext::default().spawn_local(async move {
            match state.ui.ctx.api_client.delete_people_users(&[revoke]).await {
                Ok(()) => load_existing(&state, &person_id).await,
                Err(err) => show_alert_dialog(&state.ui, &gettext("Could Not Revoke Access"), &err),
            }
        });
    });
    btn
}

fn render_users(state: &SharePeopleState) {
    state.users_list.remove_all();
    let excluded: Vec<String> = state.me.borrow().iter().cloned().collect();
    let users = state.users.borrow();
    let candidates = addable_users(&users, &excluded, &state.search.text());
    let selected = state.selected_users.borrow();
    for user in &candidates {
        let is_checked = selected.contains(&user.id);
        state.users_list.append(&user_row(state, user, is_checked));
    }
    state.users_status.set_visible(candidates.is_empty());
    state.users_status.set_label(&if users.is_empty() {
        gettext("No other users found. Listing users needs the 'user.read' permission.")
    } else {
        gettext("No one matches your search.")
    });
    state.users_list.set_visible(!candidates.is_empty());
}

fn user_row(state: &SharePeopleState, user: &UserSummary, checked: bool) -> libadwaita::ActionRow {
    let name = display_name(&user.name, &user.email);
    let check = gtk::CheckButton::builder()
        .active(checked)
        .valign(gtk::Align::Center)
        .build();
    let row = libadwaita::ActionRow::builder()
        .title(&name)
        .subtitle(&user.email)
        .use_markup(false)
        .activatable_widget(&check)
        .build();
    row.add_prefix(&check);
    let (state, id) = (state.clone(), user.id.clone());
    check.connect_toggled(move |btn| {
        let mut selected = state.selected_users.borrow_mut();
        if btn.is_active() {
            selected.insert(id.clone());
        } else {
            selected.remove(&id);
        }
        state.save_btn.set_sensitive(!selected.is_empty());
    });
    row
}

fn submit(state: &SharePeopleState) {
    let person_ids: Vec<String> = state.people.iter().map(|p| p.id.clone()).collect();
    let user_ids: Vec<String> = state.selected_users.borrow().iter().cloned().collect();
    let role = PersonUserRole::from_index(state.role.selected());
    if person_ids.is_empty() || user_ids.is_empty() {
        return;
    }
    let (ui, dialog) = (state.ui.clone(), state.dialog.clone());
    glib::MainContext::default().spawn_local(async move {
        match ui
            .ctx
            .api_client
            .upsert_people_users(&person_ids, &user_ids, role)
            .await
        {
            Ok(()) => {
                dialog.close();
                ui.toasts
                    .add_toast(libadwaita::Toast::new(&gettext("People shared")));
            }
            Err(err) => show_alert_dialog(&ui, &gettext("Could Not Share People"), &err),
        }
    });
}

pub(super) fn role_label(role: PersonUserRole) -> String {
    match role {
        PersonUserRole::Read => gettext("Read"),
        PersonUserRole::Write => gettext("Write"),
        PersonUserRole::Admin => gettext("Admin"),
    }
}
