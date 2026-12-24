//! Create/edit dialog for Immich admin user management.

use gettextrs::gettext;
use gtk::prelude::*;
use libadwaita::prelude::*;
use serde_json::{Map, Value, json};

use crate::api_client::{AdminUser, AdminUserCreate};

use super::super::show_error;
use super::UsersState;

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

#[derive(Clone)]
struct FormWidgets {
    name: libadwaita::EntryRow,
    email: libadwaita::EntryRow,
    password: libadwaita::PasswordEntryRow,
    quota_gib: libadwaita::EntryRow,
    storage_label: libadwaita::EntryRow,
    is_admin: libadwaita::SwitchRow,
    must_change: libadwaita::SwitchRow,
}

pub(super) fn present(state: &UsersState, existing: Option<&AdminUser>) {
    let form = build_form(existing);
    let group = libadwaita::PreferencesGroup::new();
    group.add(&form.name);
    group.add(&form.email);
    group.add(&form.password);
    group.add(&form.quota_gib);
    group.add(&form.storage_label);
    group.add(&form.is_admin);
    group.add(&form.must_change);
    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .margin_top(12)
        .margin_bottom(16)
        .margin_start(12)
        .margin_end(12)
        .build();
    body.append(&group);
    let (dialog, save) = build_dialog(existing.is_some(), &body);
    let (state_save, edit_id, dlg_close) = (
        state.clone(),
        existing.map(|u| u.id.clone()),
        dialog.clone(),
    );
    let form_save = form.clone();
    save.connect_clicked(move |_| submit(&state_save, &dlg_close, edit_id.as_deref(), &form_save));
    dialog.present(Some(&state.ui.window));
}

fn build_form(existing: Option<&AdminUser>) -> FormWidgets {
    let quota_text = existing
        .and_then(|u| u.quota_size_in_bytes)
        .map(|b| format!("{:.2}", b as f64 / GIB))
        .unwrap_or_default();
    FormWidgets {
        name: libadwaita::EntryRow::builder()
            .title(gettext("Name"))
            .text(existing.map_or("", |u| u.name.as_str()))
            .build(),
        email: libadwaita::EntryRow::builder()
            .title(gettext("Email"))
            .text(existing.map_or("", |u| u.email.as_str()))
            .build(),
        password: libadwaita::PasswordEntryRow::builder()
            .title(if existing.is_some() {
                gettext("New password (optional)")
            } else {
                gettext("Password (optional)")
            })
            .build(),
        quota_gib: libadwaita::EntryRow::builder()
            .title(gettext("Storage quota in GiB (empty = unlimited)"))
            .text(quota_text)
            .build(),
        storage_label: libadwaita::EntryRow::builder()
            .title(gettext("Storage label (optional)"))
            .text(
                existing
                    .and_then(|u| u.storage_label.as_deref())
                    .unwrap_or(""),
            )
            .build(),
        is_admin: libadwaita::SwitchRow::builder()
            .title(gettext("Administrator"))
            .active(existing.is_some_and(|u| u.is_admin))
            .build(),
        must_change: libadwaita::SwitchRow::builder()
            .title(gettext("Require password change"))
            .active(existing.is_none_or(|u| u.should_change_password))
            .build(),
    }
}

fn build_dialog(editing: bool, body: &gtk::Box) -> (libadwaita::Dialog, gtk::Button) {
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(body)
        .build();
    let save = gtk::Button::builder()
        .label(if editing {
            gettext("Save")
        } else {
            gettext("Create")
        })
        .css_classes(["suggested-action"])
        .build();
    let header = libadwaita::HeaderBar::new();
    header.pack_end(&save);
    let toolbar = libadwaita::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&scroller));
    let dialog = libadwaita::Dialog::builder()
        .title(if editing {
            gettext("Edit User")
        } else {
            gettext("New User")
        })
        .content_width(440)
        .content_height(540)
        .child(&toolbar)
        .build();
    (dialog, save)
}

fn parse_quota_bytes(raw: &str) -> Result<Option<u64>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let gib: f64 = trimmed
        .parse()
        .map_err(|_| gettext("Quota must be a number in GiB."))?;
    if !gib.is_finite() || gib < 0.0 {
        return Err(gettext("Quota must be zero or positive."));
    }
    Ok(Some((gib * GIB).round() as u64))
}

fn non_empty(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn submit(
    state: &UsersState,
    editor: &libadwaita::Dialog,
    edit_id: Option<&str>,
    form: &FormWidgets,
) {
    let name = form.name.text().trim().to_string();
    let email = form.email.text().trim().to_string();
    if email.is_empty() || name.is_empty() {
        show_error(
            &state.ui.window,
            &gettext("Invalid User"),
            &gettext("Enter both a name and an email address."),
        );
        return;
    }
    let quota = match parse_quota_bytes(&form.quota_gib.text()) {
        Ok(q) => q,
        Err(msg) => {
            show_error(&state.ui.window, &gettext("Invalid Quota"), &msg);
            return;
        }
    };
    let password = non_empty(&form.password.text());
    let storage_label = non_empty(&form.storage_label.text());
    let is_admin = form.is_admin.is_active();
    let should_change_password = form.must_change.is_active();
    let (state, editor, edit_id) = (state.clone(), editor.clone(), edit_id.map(str::to_string));
    glib::MainContext::default().spawn_local(async move {
        let res = match edit_id {
            Some(id) => {
                let mut body = Map::new();
                body.insert("name".into(), json!(name));
                body.insert("email".into(), json!(email));
                body.insert("isAdmin".into(), json!(is_admin));
                body.insert("shouldChangePassword".into(), json!(should_change_password));
                body.insert(
                    "quotaSizeInBytes".into(),
                    quota.map_or(Value::Null, |q| json!(q)),
                );
                body.insert(
                    "storageLabel".into(),
                    storage_label.map_or(Value::Null, |l| json!(l)),
                );
                if let Some(pw) = password {
                    body.insert("password".into(), json!(pw));
                }
                state
                    .ui
                    .ctx
                    .api_client
                    .update_admin_user(&id, Value::Object(body))
                    .await
            }
            None => {
                let draft = AdminUserCreate {
                    email,
                    name,
                    password,
                    is_admin,
                    quota_size_in_bytes: quota,
                    should_change_password,
                    storage_label,
                };
                state.ui.ctx.api_client.create_admin_user(&draft).await
            }
        };
        match res {
            Ok(_) => {
                editor.close();
                super::reload(&state);
            }
            Err(err) => show_error(&state.ui.window, &gettext("Could Not Save User"), &err),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_quota_in_gib() {
        assert_eq!(parse_quota_bytes("  ").unwrap(), None);
        assert_eq!(
            parse_quota_bytes("2").unwrap(),
            Some(2 * 1024 * 1024 * 1024)
        );
        assert!(parse_quota_bytes("-1").is_err());
        assert!(parse_quota_bytes("abc").is_err());
    }
}
