//! Shared People (v4+) and Cluster Groups (v3.2+) sections on the Sharing page.

use std::cell::RefCell;
use std::rc::Rc;

use gettextrs::gettext;
use gtk::prelude::*;
use libadwaita::prelude::*;

use crate::api_client::{
    ClusterGroupRequest, OptionalApi, PeopleShareDirection, PersonUserAccess, PersonUserRevoke,
    UserSummary,
};
use crate::i18n::fill;
use crate::library::LibraryWindowUi;
use crate::library::album_share_dialog::{addable_users, display_name};
use crate::library::context_menu::show_alert_dialog;
use crate::library::dialogs::confirm;
use crate::library::people_share_dialog::role_label;

pub(super) struct PeopleSharingSection {
    pub(super) root: gtk::Box,
    shared_people: libadwaita::PreferencesGroup,
    cluster_group: libadwaita::PreferencesGroup,
    invite_btn: gtk::Button,
    rows: RefCell<Vec<(libadwaita::PreferencesGroup, gtk::Widget)>>,
    cluster_id: RefCell<Option<String>>,
    members: RefCell<Vec<UserSummary>>,
}

pub(super) fn build() -> PeopleSharingSection {
    let shared_people = libadwaita::PreferencesGroup::builder()
        .title(gettext("Shared People"))
        .description(gettext("People shared between you and other users."))
        .visible(false)
        .build();
    let invite_btn = gtk::Button::builder()
        .icon_name("list-add-symbolic")
        .tooltip_text(gettext("Invite user to group"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let cluster_group = libadwaita::PreferencesGroup::builder()
        .title(gettext("People Group"))
        .description(gettext(
            "Users who share face recognition clustering with you.",
        ))
        .header_suffix(&invite_btn)
        .visible(false)
        .build();
    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(24)
        .build();
    root.append(&shared_people);
    root.append(&cluster_group);
    PeopleSharingSection {
        root,
        shared_people,
        cluster_group,
        invite_btn,
        rows: RefCell::default(),
        cluster_id: RefCell::default(),
        members: RefCell::default(),
    }
}

pub(super) fn connect(ui: Rc<LibraryWindowUi>) {
    let ui_invite = ui.clone();
    ui.sharing
        .people_sharing
        .invite_btn
        .connect_clicked(move |_| present_invite_dialog(&ui_invite));
}

pub(super) fn reload(ui: &Rc<LibraryWindowUi>) {
    let ui_people = ui.clone();
    glib::MainContext::default().spawn_local(async move {
        load_shared_people(&ui_people).await;
    });
    let ui_cluster = ui.clone();
    glib::MainContext::default().spawn_local(async move {
        load_cluster_group(&ui_cluster).await;
    });
}

fn clear_group(section: &PeopleSharingSection, group: &libadwaita::PreferencesGroup) {
    let mut rows = section.rows.borrow_mut();
    let mut i = 0;
    while i < rows.len() {
        if rows[i].0 == *group {
            let (_, widget) = rows.remove(i);
            group.remove(&widget);
        } else {
            i += 1;
        }
    }
}

fn push_row(
    section: &PeopleSharingSection,
    group: &libadwaita::PreferencesGroup,
    widget: gtk::Widget,
) {
    group.add(&widget);
    section.rows.borrow_mut().push((group.clone(), widget));
}

async fn load_shared_people(ui: &Rc<LibraryWindowUi>) {
    let api = &ui.ctx.api_client;
    let by = api
        .fetch_people_users(Some(PeopleShareDirection::SharedBy), None)
        .await;
    let with = api
        .fetch_people_users(Some(PeopleShareDirection::SharedWith), None)
        .await;
    let section = &ui.sharing.people_sharing;
    clear_group(section, &section.shared_people);
    match (by, with) {
        (Ok(OptionalApi::Ok(by)), Ok(OptionalApi::Ok(with))) => {
            render_shared_people(ui, section, &by, &with);
        }
        _ => section.shared_people.set_visible(false),
    }
}

fn render_shared_people(
    ui: &Rc<LibraryWindowUi>,
    section: &PeopleSharingSection,
    shared_by: &[PersonUserAccess],
    shared_with: &[PersonUserAccess],
) {
    let group = &section.shared_people;
    group.set_visible(!shared_by.is_empty() || !shared_with.is_empty());
    for entry in shared_by {
        let user = display_name(&entry.shared_with.name, &entry.shared_with.email);
        let row = libadwaita::ActionRow::builder()
            .title(fill(gettext("Shared with {name}"), &[("name", &user)]))
            .subtitle(format!("{} · {}", role_label(entry.role), entry.person_id))
            .use_markup(false)
            .build();
        row.add_suffix(&revoke_button(ui, entry));
        push_row(section, group, row.upcast());
    }
    for entry in shared_with {
        let user = display_name(&entry.shared_by.name, &entry.shared_by.email);
        let row = libadwaita::ActionRow::builder()
            .title(fill(gettext("Shared by {name}"), &[("name", &user)]))
            .subtitle(format!("{} · {}", role_label(entry.role), entry.person_id))
            .use_markup(false)
            .build();
        push_row(section, group, row.upcast());
    }
}

fn revoke_button(ui: &Rc<LibraryWindowUi>, entry: &PersonUserAccess) -> gtk::Button {
    let btn = gtk::Button::builder()
        .icon_name("user-trash-symbolic")
        .tooltip_text(gettext("Revoke access"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let ui = ui.clone();
    let revoke = PersonUserRevoke {
        person_id: entry.person_id.clone(),
        shared_with_id: entry.shared_with_id.clone(),
        shared_by_id: Some(entry.shared_by_id.clone()),
    };
    btn.connect_clicked(move |_| {
        let (ui, revoke) = (ui.clone(), revoke.clone());
        glib::MainContext::default().spawn_local(async move {
            match ui.ctx.api_client.delete_people_users(&[revoke]).await {
                Ok(()) => load_shared_people(&ui).await,
                Err(err) => show_alert_dialog(&ui, &gettext("Could Not Revoke Access"), &err),
            }
        });
    });
    btn
}

async fn load_cluster_group(ui: &Rc<LibraryWindowUi>) {
    let api = &ui.ctx.api_client;
    let section = &ui.sharing.people_sharing;
    clear_group(section, &section.cluster_group);
    let Ok(account) = api.fetch_account().await else {
        section.cluster_group.set_visible(false);
        return;
    };
    let Some(group_id) = account.cluster_group_id else {
        section.cluster_group.set_visible(false);
        return;
    };
    *section.cluster_id.borrow_mut() = Some(group_id.clone());
    let Ok(OptionalApi::Ok(members)) = api.fetch_cluster_group_users(&group_id).await else {
        section.cluster_group.set_visible(false);
        return;
    };
    let incoming = api
        .fetch_cluster_group_requests_incoming()
        .await
        .unwrap_or_default();
    let outgoing = api
        .fetch_cluster_group_requests_outgoing(&group_id)
        .await
        .unwrap_or_default();
    *section.members.borrow_mut() = members.clone();
    render_cluster_group(ui, section, &group_id, &members, &incoming, &outgoing);
}

fn render_cluster_group(
    ui: &Rc<LibraryWindowUi>,
    section: &PeopleSharingSection,
    group_id: &str,
    members: &[UserSummary],
    incoming: &[ClusterGroupRequest],
    outgoing: &[ClusterGroupRequest],
) {
    let group = &section.cluster_group;
    group.set_visible(true);
    for user in members {
        let name = display_name(&user.name, &user.email);
        let row = libadwaita::ActionRow::builder()
            .title(&name)
            .subtitle(&user.email)
            .use_markup(false)
            .build();
        row.add_prefix(&libadwaita::Avatar::new(28, Some(&name), true));
        push_row(section, group, row.upcast());
    }
    for req in incoming {
        push_row(section, group, incoming_request_row(ui, req).upcast());
    }
    for req in outgoing {
        push_row(section, group, outgoing_request_row(ui, req).upcast());
    }
    push_row(
        section,
        group,
        cluster_actions_row(ui, group_id, members.len()).upcast(),
    );
}

fn incoming_request_row(
    ui: &Rc<LibraryWindowUi>,
    req: &ClusterGroupRequest,
) -> libadwaita::ActionRow {
    let row = libadwaita::ActionRow::builder()
        .title(gettext("Group Invitation"))
        .subtitle(&req.cluster_group_id)
        .use_markup(false)
        .build();
    let accept = gtk::Button::builder()
        .label(gettext("Accept"))
        .valign(gtk::Align::Center)
        .css_classes(["suggested-action"])
        .build();
    let decline = gtk::Button::builder()
        .label(gettext("Decline"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let (ui_a, id_a) = (ui.clone(), req.id.clone());
    accept.connect_clicked(move |_| {
        let (ui, id) = (ui_a.clone(), id_a.clone());
        glib::MainContext::default().spawn_local(async move {
            match ui.ctx.api_client.accept_cluster_group_request(&id).await {
                Ok(()) => load_cluster_group(&ui).await,
                Err(err) => show_alert_dialog(&ui, &gettext("Could Not Join Group"), &err),
            }
        });
    });
    let (ui_d, id_d) = (ui.clone(), req.id.clone());
    decline.connect_clicked(move |_| {
        let (ui, id) = (ui_d.clone(), id_d.clone());
        glib::MainContext::default().spawn_local(async move {
            match ui.ctx.api_client.decline_cluster_group_request(&id).await {
                Ok(()) => load_cluster_group(&ui).await,
                Err(err) => show_alert_dialog(&ui, &gettext("Could Not Decline Invitation"), &err),
            }
        });
    });
    row.add_suffix(&accept);
    row.add_suffix(&decline);
    row
}

fn outgoing_request_row(
    ui: &Rc<LibraryWindowUi>,
    req: &ClusterGroupRequest,
) -> libadwaita::ActionRow {
    let row = libadwaita::ActionRow::builder()
        .title(gettext("Pending Invitation"))
        .subtitle(&req.user_id)
        .use_markup(false)
        .build();
    let cancel = gtk::Button::builder()
        .icon_name("window-close-symbolic")
        .tooltip_text(gettext("Cancel invitation"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let (ui, id) = (ui.clone(), req.id.clone());
    cancel.connect_clicked(move |_| {
        let (ui, id) = (ui.clone(), id.clone());
        glib::MainContext::default().spawn_local(async move {
            match ui.ctx.api_client.decline_cluster_group_request(&id).await {
                Ok(()) => load_cluster_group(&ui).await,
                Err(err) => show_alert_dialog(&ui, &gettext("Could Not Cancel Invitation"), &err),
            }
        });
    });
    row.add_suffix(&cancel);
    row
}

fn cluster_actions_row(
    ui: &Rc<LibraryWindowUi>,
    group_id: &str,
    member_count: usize,
) -> gtk::ListBoxRow {
    let regen = gtk::Button::builder()
        .label(gettext("Regenerate People"))
        .css_classes(["flat"])
        .build();
    let (ui_r, id_r) = (ui.clone(), group_id.to_string());
    regen.connect_clicked(move |_| {
        let (ui, id) = (ui_r.clone(), id_r.clone());
        glib::MainContext::default().spawn_local(async move {
            match ui.ctx.api_client.regenerate_cluster_group_people(&id).await {
                Ok(()) => ui.toasts.add_toast(libadwaita::Toast::new(&gettext(
                    "People regeneration queued",
                ))),
                Err(err) => show_alert_dialog(&ui, &gettext("Could Not Regenerate People"), &err),
            }
        });
    });
    let wrap = libadwaita::WrapBox::builder()
        .child_spacing(6)
        .line_spacing(6)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(12)
        .margin_end(12)
        .build();
    wrap.append(&regen);
    if member_count > 1 {
        let leave = gtk::Button::builder()
            .label(gettext("Leave Group"))
            .css_classes(["flat", "destructive-action"])
            .build();
        let (ui_l, id_l) = (ui.clone(), group_id.to_string());
        leave.connect_clicked(move |_| {
            let (ui_confirm, id) = (ui_l.clone(), id_l.clone());
            confirm(
                &ui_l,
                &gettext("Leave People Group?"),
                &gettext("You will move into a new face clustering group of your own."),
                &gettext("Leave Group"),
                move || {
                    let (ui, id) = (ui_confirm.clone(), id.clone());
                    glib::MainContext::default().spawn_local(async move {
                        match ui.ctx.api_client.leave_cluster_group(&id).await {
                            Ok(()) => load_cluster_group(&ui).await,
                            Err(err) => {
                                show_alert_dialog(&ui, &gettext("Could Not Leave Group"), &err)
                            }
                        }
                    });
                },
            );
        });
        wrap.append(&leave);
    }
    gtk::ListBoxRow::builder()
        .activatable(false)
        .child(&wrap)
        .build()
}

fn present_invite_dialog(ui: &Rc<LibraryWindowUi>) {
    let Some(group_id) = ui.sharing.people_sharing.cluster_id.borrow().clone() else {
        return;
    };
    let excluded: Vec<String> = ui
        .sharing
        .people_sharing
        .members
        .borrow()
        .iter()
        .map(|u| u.id.clone())
        .collect();
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    let status = gtk::Label::builder()
        .label(gettext("Loading users…"))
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
    body.append(&status);
    body.append(&list);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&body)
        .build();
    let toolbar = libadwaita::ToolbarView::new();
    toolbar.add_top_bar(&libadwaita::HeaderBar::new());
    toolbar.set_content(Some(&scroller));
    let dialog = libadwaita::Dialog::builder()
        .title(gettext("Invite to People Group"))
        .content_width(420)
        .content_height(480)
        .child(&toolbar)
        .build();
    let (ui_load, dialog_load) = (ui.clone(), dialog.clone());
    glib::MainContext::default().spawn_local(async move {
        let Ok(users) = ui_load.ctx.api_client.list_users().await else {
            status.set_label(&gettext("Could not load users."));
            return;
        };
        let candidates = addable_users(&users, &excluded, "");
        status.set_visible(candidates.is_empty());
        status.set_label(&gettext("No users available to invite."));
        for user in candidates {
            list.append(&invite_row(&ui_load, &dialog_load, &group_id, user));
        }
    });
    dialog.present(Some(&ui.window));
}

fn invite_row(
    ui: &Rc<LibraryWindowUi>,
    dialog: &libadwaita::Dialog,
    group_id: &str,
    user: &UserSummary,
) -> libadwaita::ActionRow {
    let name = display_name(&user.name, &user.email);
    let btn = gtk::Button::builder()
        .label(gettext("Invite"))
        .valign(gtk::Align::Center)
        .build();
    let row = libadwaita::ActionRow::builder()
        .title(&name)
        .subtitle(&user.email)
        .use_markup(false)
        .build();
    row.add_suffix(&btn);
    let (ui, dialog, gid, uid) = (
        ui.clone(),
        dialog.clone(),
        group_id.to_string(),
        user.id.clone(),
    );
    btn.connect_clicked(move |_| {
        let (ui, dialog, gid, uid) = (ui.clone(), dialog.clone(), gid.clone(), uid.clone());
        glib::MainContext::default().spawn_local(async move {
            match ui
                .ctx
                .api_client
                .create_cluster_group_request(&gid, &uid)
                .await
            {
                Ok(_) => {
                    dialog.close();
                    load_cluster_group(&ui).await;
                }
                Err(err) => show_alert_dialog(&ui, &gettext("Could Not Send Invitation"), &err),
            }
        });
    });
    row
}
