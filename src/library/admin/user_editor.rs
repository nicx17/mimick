//! Create/edit dialog for Immich admin user management.

use gettextrs::gettext;
use gtk::prelude::*;
use libadwaita::prelude::*;
use serde_json::{Map, Value, json};

use crate::api_client::{AdminUser, AdminUserCreate};

use super::super::{editor_dialog, show_error};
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
    let Some(ui) = state.ui.upgrade() else {
        return;
    };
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
    let (title, save_label) = if existing.is_some() {
        (gettext("Edit User"), gettext("Save"))
    } else {
        (gettext("New User"), gettext("Create"))
    };
    let (dialog, save) = editor_dialog(&title, &save_label, &body, 540);
    let (state_save, edit_id, dlg_close) = (
        state.clone(),
        existing.map(|u| u.id.clone()),
        dialog.clone(),
    );
    let form_save = form.clone();
    save.connect_clicked(move |_| submit(&state_save, &dlg_close, edit_id.as_deref(), &form_save));
    dialog.present(Some(&ui.window));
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

fn read_form(
    window: &libadwaita::ApplicationWindow,
    form: &FormWidgets,
) -> Option<AdminUserCreate> {
    let name = form.name.text().trim().to_string();
    let email = form.email.text().trim().to_string();
    if email.is_empty() || name.is_empty() {
        show_error(
            window,
            &gettext("Invalid User"),
            &gettext("Enter both a name and an email address."),
        );
        return None;
    }
    let quota_size_in_bytes = match parse_quota_bytes(&form.quota_gib.text()) {
        Ok(q) => q,
        Err(msg) => {
            show_error(window, &gettext("Invalid Quota"), &msg);
            return None;
        }
    };
    Some(AdminUserCreate {
        email,
        name,
        password: non_empty(&form.password.text()),
        is_admin: form.is_admin.is_active(),
        quota_size_in_bytes,
        should_change_password: form.must_change.is_active(),
        storage_label: non_empty(&form.storage_label.text()),
    })
}

fn user_update_body(draft: &AdminUserCreate) -> Value {
    let mut body = Map::new();
    body.insert("name".into(), json!(draft.name));
    body.insert("email".into(), json!(draft.email));
    body.insert("isAdmin".into(), json!(draft.is_admin));
    body.insert(
        "shouldChangePassword".into(),
        json!(draft.should_change_password),
    );
    body.insert(
        "quotaSizeInBytes".into(),
        draft.quota_size_in_bytes.map_or(Value::Null, |q| json!(q)),
    );
    body.insert(
        "storageLabel".into(),
        draft
            .storage_label
            .as_ref()
            .map_or(Value::Null, |l| json!(l)),
    );
    if let Some(pw) = &draft.password {
        body.insert("password".into(), json!(pw));
    }
    Value::Object(body)
}

fn submit(
    state: &UsersState,
    editor: &libadwaita::Dialog,
    edit_id: Option<&str>,
    form: &FormWidgets,
) {
    let Some(ui) = state.ui.upgrade() else {
        return;
    };
    let Some(draft) = read_form(&ui.window, form) else {
        return;
    };
    let (state, editor, edit_id) = (state.clone(), editor.clone(), edit_id.map(str::to_string));
    glib::MainContext::default().spawn_local(async move {
        let api = &ui.ctx.api_client;
        let res = match edit_id {
            Some(id) => api.update_admin_user(&id, user_update_body(&draft)).await,
            None => api.create_admin_user(&draft).await,
        };
        match res {
            Ok(_) => {
                editor.close();
                super::reload(&state);
            }
            Err(err) => show_error(&ui.window, &gettext("Could Not Save User"), &err),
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
