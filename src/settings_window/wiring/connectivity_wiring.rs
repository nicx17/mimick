use std::sync::Arc;

use adw::prelude::*;
use gettextrs::gettext;
use glib::clone;
use gtk::prelude::*;
use libadwaita as adw;

use crate::api_client::{ImmichApiClient, build_tls_client};
use crate::config::{CustomHeader, MtlsCredentials};
use crate::i18n::fill;
use crate::settings_window::connectivity::ConnectivityWidgets;
use crate::settings_window::show_alert;

/// One line for a connection test: which address worked, and how the other fared.
fn connection_summary(
    internal_ok: bool,
    external_ok: bool,
    internal_on: bool,
    external_on: bool,
) -> String {
    let other = |name: &str, on: bool, ok: bool| match (on, ok) {
        (false, _) => String::new(),
        (true, true) => format!(
            " · {}",
            fill(gettext("{name} also works"), &[("name", name)])
        ),
        (true, false) => format!(
            " · {}",
            fill(gettext("{name} unreachable"), &[("name", name)])
        ),
    };
    if internal_ok {
        gettext("Connected through LAN") + &other("WAN", external_on, external_ok)
    } else if external_ok {
        gettext("Connected through WAN") + &other("LAN", internal_on, internal_ok)
    } else {
        gettext("Couldn't reach Immich at either address")
    }
}

/// Ping the enabled addresses off the GTK thread and show the result in the Connection row.
pub(crate) fn connect_test_button(
    window: &adw::ApplicationWindow,
    conn: &ConnectivityWidgets,
    api_client: Arc<ImmichApiClient>,
) {
    let status_row = conn.status_row.downgrade();
    conn.test_btn.connect_clicked(clone!(
        #[weak]
        window,
        #[weak(rename_to = internal_switch)]
        conn.internal_switch,
        #[weak(rename_to = external_switch)]
        conn.external_switch,
        #[weak(rename_to = internal_entry)]
        conn.internal_entry,
        #[weak(rename_to = external_entry)]
        conn.external_entry,
        #[strong(rename_to = custom_headers)]
        conn.custom_headers,
        #[strong(rename_to = mtls)]
        conn.mtls,
        move |btn| {
            let input = ping_input(
                &internal_switch,
                &internal_entry,
                &external_switch,
                &external_entry,
                &custom_headers,
                &mtls,
            );
            handle_test_click(&window, btn, &status_row, api_client.clone(), input);
        }
    ));
}

fn handle_test_click(
    window: &adw::ApplicationWindow,
    btn: &gtk::Button,
    status_row: &glib::WeakRef<adw::ActionRow>,
    api_client: Arc<ImmichApiClient>,
    input: PingInput,
) {
    let custom_tls = if input.mtls.is_active() {
        match build_tls_client(&input.mtls) {
            Ok(client) => Some((input.mtls.config.scope, client)),
            Err(err) => {
                show_alert(window, &gettext("Invalid Client Certificate / TLS"), &err);
                return;
            }
        }
    } else {
        None
    };
    btn.set_sensitive(false);
    let (internal_on, external_on) = (!input.internal.is_empty(), !input.external.is_empty());
    if let Some(row) = status_row.upgrade() {
        row.set_subtitle(&gettext("Testing…"));
    }
    let rx = spawn_ping(api_client, input, custom_tls);
    let (status_row, btn) = (status_row.clone(), btn.clone());
    glib::MainContext::default().spawn_local(async move {
        let Ok((int_ok, ext_ok)) = rx.await else {
            return;
        };
        btn.set_sensitive(true);
        if let Some(row) = status_row.upgrade() {
            row.set_subtitle(&connection_summary(
                int_ok,
                ext_ok,
                internal_on,
                external_on,
            ));
        }
    });
}

struct PingInput {
    internal: String,
    external: String,
    headers: Vec<CustomHeader>,
    mtls: MtlsCredentials,
}

fn ping_input(
    internal_switch: &gtk::Switch,
    internal_entry: &gtk::Entry,
    external_switch: &gtk::Switch,
    external_entry: &gtk::Entry,
    custom_headers: &std::rc::Rc<std::cell::RefCell<Vec<CustomHeader>>>,
    mtls: &std::rc::Rc<std::cell::RefCell<MtlsCredentials>>,
) -> PingInput {
    let enabled_url = |switch: &gtk::Switch, entry: &gtk::Entry| {
        if switch.is_active() {
            entry.text().to_string()
        } else {
            String::new()
        }
    };
    PingInput {
        internal: enabled_url(internal_switch, internal_entry),
        external: enabled_url(external_switch, external_entry),
        headers: custom_headers.borrow().clone(),
        mtls: mtls.borrow().clone(),
    }
}

/// Ping both addresses on Tokio; resolves to `(internal_ok, external_ok)`.
/// Reuses the app-wide API client unless unsaved mTLS settings apply to that route.
fn spawn_ping(
    api_client: Arc<ImmichApiClient>,
    input: PingInput,
    custom_tls: Option<(crate::config::HeaderScope, reqwest::Client)>,
) -> tokio::sync::oneshot::Receiver<(bool, bool)> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let int_ok = ping_route(
            &api_client,
            &input.internal,
            false,
            &input.headers,
            &custom_tls,
        )
        .await;
        let ext_ok = ping_route(
            &api_client,
            &input.external,
            true,
            &input.headers,
            &custom_tls,
        )
        .await;
        let _ = tx.send((int_ok, ext_ok));
    });
    rx
}

async fn ping_route(
    api_client: &ImmichApiClient,
    url: &str,
    is_external: bool,
    headers: &[CustomHeader],
    custom_tls: &Option<(crate::config::HeaderScope, reqwest::Client)>,
) -> bool {
    if url.is_empty() {
        return false;
    }
    let client = match custom_tls {
        Some((scope, tls_client)) if scope.matches_route(is_external) => tls_client,
        _ => &api_client.client,
    };
    ImmichApiClient::ping_url_with_client(client, url, is_external, headers).await
}

/// At least one server URL must stay enabled; each entry is editable only while enabled.
pub(crate) fn connect_url_switches(window: &adw::ApplicationWindow, conn: &ConnectivityWidgets) {
    let pairs = [
        (
            &conn.internal_switch,
            &conn.external_switch,
            &conn.internal_entry,
        ),
        (
            &conn.external_switch,
            &conn.internal_switch,
            &conn.external_entry,
        ),
    ];
    for (switch, other, entry) in pairs {
        switch.connect_active_notify(clone!(
            #[weak]
            other,
            #[weak]
            entry,
            #[weak]
            window,
            move |switch| {
                if !switch.is_active() && !other.is_active() {
                    switch.set_active(true);
                    show_alert(
                        &window,
                        &gettext("Invalid Selection"),
                        &gettext("At least one URL (Internal or External) must be enabled."),
                    );
                }
                entry.set_sensitive(switch.is_active());
            }
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_summary_names_what_worked() {
        assert_eq!(
            connection_summary(true, false, true, true),
            "Connected through LAN · WAN unreachable"
        );
        assert_eq!(
            connection_summary(true, true, true, true),
            "Connected through LAN · WAN also works"
        );
        assert_eq!(
            connection_summary(false, true, true, true),
            "Connected through WAN · LAN unreachable"
        );
        assert_eq!(
            connection_summary(true, false, true, false),
            "Connected through LAN"
        );
        assert_eq!(
            connection_summary(false, false, true, true),
            "Couldn't reach Immich at either address"
        );
    }
}
