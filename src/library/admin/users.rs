//! Server Management → Users tab: search, create, edit, delete/force-delete, and restore.

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::api_client::AdminUser;
use crate::i18n::fill;
use crate::library::LibraryWindowUi;
use crate::library::dialogs::popover_menu;

use super::{boxed_list, confirm, error_row, format_bytes, note_row, show_error};

#[path = "user_editor.rs"]
mod editor;

#[derive(Clone)]
pub(super) struct UsersState {
    pub(super) ui: Rc<LibraryWindowUi>,
    pub(super) list: gtk::ListBox,
    search: gtk::SearchEntry,
    show_deleted: gtk::ToggleButton,
    users: Rc<RefCell<Vec<AdminUser>>>,
}

pub(super) struct UsersTab {
    pub(super) root: gtk::ScrolledWindow,
    state: UsersState,
}

impl UsersTab {
    pub(super) fn reload(&self) {
        reload(&self.state);
    }
}

pub(super) fn build(ui: &Rc<LibraryWindowUi>) -> UsersTab {
    let (header, search, show_deleted, add) = build_controls();
    let list = boxed_list();
    let group = libadwaita::PreferencesGroup::builder()
        .title(gettext("Users"))
        .header_suffix(&header)
        .build();
    group.add(&search);
    group.add(&list);
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .margin_top(16)
        .margin_bottom(24)
        .margin_start(12)
        .margin_end(12)
        .build();
    content.append(&group);
    let clamp = libadwaita::Clamp::builder()
        .maximum_size(1040)
        .child(&content)
        .build();
    let root = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&clamp)
        .build();
    list.append(&note_row(&gettext("Loading…")));
    let state = UsersState {
        ui: ui.clone(),
        list,
        search,
        show_deleted,
        users: Rc::default(),
    };
    wire(&state, &add);
    UsersTab { root, state }
}

fn build_controls() -> (
    libadwaita::WrapBox,
    gtk::SearchEntry,
    gtk::ToggleButton,
    gtk::Button,
) {
    let search = gtk::SearchEntry::builder()
        .placeholder_text(gettext("Search users"))
        .margin_bottom(8)
        .build();
    let show_deleted = gtk::ToggleButton::builder()
        .icon_name("user-trash-symbolic")
        .tooltip_text(gettext("Show deleted users"))
        .valign(gtk::Align::Center)
        .build();
    let add = gtk::Button::builder()
        .icon_name("list-add-symbolic")
        .tooltip_text(gettext("New user"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let header = libadwaita::WrapBox::builder()
        .child_spacing(6)
        .line_spacing(6)
        .build();
    header.append(&show_deleted);
    header.append(&add);
    (header, search, show_deleted, add)
}

fn wire(state: &UsersState, add: &gtk::Button) {
    let s_search = state.clone();
    state
        .search
        .connect_search_changed(move |_| render(&s_search));
    let s_del = state.clone();
    state.show_deleted.connect_toggled(move |_| reload(&s_del));
    let s_add = state.clone();
    add.connect_clicked(move |_| editor::present(&s_add, None));
}

pub(super) fn reload(state: &UsersState) {
    let state = state.clone();
    let with_deleted = state.show_deleted.is_active();
    glib::MainContext::default().spawn_local(async move {
        match state
            .ui
            .ctx
            .api_client
            .fetch_admin_users(with_deleted)
            .await
        {
            Ok(users) => {
                *state.users.borrow_mut() = users;
                render(&state);
            }
            Err(err) => {
                state.list.remove_all();
                state.list.append(&error_row(&err, "adminUser.read"));
            }
        }
    });
}

fn render(state: &UsersState) {
    state.list.remove_all();
    let query = state.search.text().trim().to_lowercase();
    let users = state.users.borrow();
    let matched: Vec<&AdminUser> = users
        .iter()
        .filter(|u| {
            query.is_empty()
                || u.name.to_lowercase().contains(&query)
                || u.email.to_lowercase().contains(&query)
        })
        .collect();
    if matched.is_empty() {
        state.list.append(&note_row(&gettext("No matching users.")));
        return;
    }
    for user in matched {
        state.list.append(&user_row(state, user));
    }
}

fn user_display(user: &AdminUser) -> &str {
    if user.name.trim().is_empty() {
        &user.email
    } else {
        &user.name
    }
}

fn user_subtitle(user: &AdminUser) -> String {
    let mut parts = vec![user.email.clone()];
    if user.is_admin {
        parts.push(gettext("Admin"));
    }
    if user.deleted_at.is_some() {
        parts.push(gettext("Deleted"));
    }
    let used = format_bytes(user.quota_usage_in_bytes.unwrap_or(0));
    match user.quota_size_in_bytes {
        Some(quota) if quota > 0 => parts.push(format!("{used} / {}", format_bytes(quota))),
        _ => parts.push(used),
    }
    parts.join(" · ")
}

fn user_row(state: &UsersState, user: &AdminUser) -> libadwaita::ActionRow {
    let row = libadwaita::ActionRow::builder()
        .title(user_display(user))
        .subtitle(user_subtitle(user))
        .use_markup(false)
        .subtitle_lines(2)
        .build();
    row.add_prefix(&libadwaita::Avatar::new(32, Some(user_display(user)), true));
    row.add_suffix(&user_menu(state, user));
    row
}

fn user_menu(state: &UsersState, user: &AdminUser) -> gtk::MenuButton {
    let btn = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .tooltip_text(gettext("User actions"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let mut items: Vec<(String, Box<dyn Fn()>)> = Vec::new();
    if user.deleted_at.is_some() {
        let (s_res, id) = (state.clone(), user.id.clone());
        items.push((
            gettext("Restore"),
            Box::new(move || restore_user(&s_res, &id)),
        ));
        let (s_force, u_force) = (state.clone(), user.clone());
        items.push((
            gettext("Delete Permanently…"),
            Box::new(move || confirm_delete(&s_force, &u_force, true)),
        ));
    } else {
        let (s_edit, u_edit) = (state.clone(), user.clone());
        items.push((
            gettext("Edit…"),
            Box::new(move || editor::present(&s_edit, Some(&u_edit))),
        ));
        let (s_del, u_del) = (state.clone(), user.clone());
        items.push((
            gettext("Delete…"),
            Box::new(move || confirm_delete(&s_del, &u_del, false)),
        ));
    }
    popover_menu(&btn, items);
    btn
}

fn restore_user(state: &UsersState, id: &str) {
    let (state, id) = (state.clone(), id.to_string());
    glib::MainContext::default().spawn_local(async move {
        match state.ui.ctx.api_client.restore_admin_user(&id).await {
            Ok(_) => reload(&state),
            Err(err) => show_error(&state.ui.window, &gettext("Could Not Restore User"), &err),
        }
    });
}

fn confirm_delete(state: &UsersState, user: &AdminUser, force: bool) {
    let (s_del, id) = (state.clone(), user.id.clone());
    let name = user_display(user).to_string();
    let body = if force {
        gettext("This permanently deletes the user and their assets.")
    } else {
        gettext("This schedules the user for deletion. You can restore them before cleanup runs.")
    };
    confirm(
        &state.ui.window,
        &fill(gettext("Delete {name}?"), &[("name", &name)]),
        &body,
        &gettext("Delete"),
        true,
        move || {
            let (state, id) = (s_del.clone(), id.clone());
            glib::MainContext::default().spawn_local(async move {
                match state.ui.ctx.api_client.delete_admin_user(&id, force).await {
                    Ok(()) => reload(&state),
                    Err(err) => {
                        show_error(&state.ui.window, &gettext("Could Not Delete User"), &err)
                    }
                }
            });
        },
    );
}
