//! Settings → Server → Client Certificate & TLS (mTLS) configuration expander and file pickers.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use adw::prelude::*;
use gettextrs::gettext;
use gtk::prelude::*;
use libadwaita as adw;

use crate::config::{HeaderScope, MtlsCredentials, MtlsFormat};
use crate::i18n::fill;

#[derive(Clone)]
struct MtlsUi {
    window: adw::ApplicationWindow,
    expander: adw::ExpanderRow,
    enable_row: adw::SwitchRow,
    scope_row: adw::ComboRow,
    format_row: adw::ComboRow,
    cert_row: adw::ActionRow,
    cert_clear_btn: gtk::Button,
    key_row: adw::ActionRow,
    key_clear_btn: gtk::Button,
    pass_row: adw::PasswordEntryRow,
    ca_row: adw::ActionRow,
    ca_clear_btn: gtk::Button,
    invalid_row: adw::SwitchRow,
    creds: Rc<RefCell<MtlsCredentials>>,
}

pub(super) fn add_mtls_row(
    group: &adw::PreferencesGroup,
    window: &adw::ApplicationWindow,
    initial: MtlsCredentials,
) -> Rc<RefCell<MtlsCredentials>> {
    let creds = Rc::new(RefCell::new(initial));
    let ui = build_mtls_ui(group, window, creds.clone());
    sync_mtls_ui(&ui);
    connect_mtls_controls(&ui);
    creds
}

fn build_mtls_ui(
    group: &adw::PreferencesGroup,
    window: &adw::ApplicationWindow,
    creds: Rc<RefCell<MtlsCredentials>>,
) -> MtlsUi {
    let expander = adw::ExpanderRow::builder()
        .title(gettext("Client Certificate & TLS (mTLS)"))
        .use_markup(false)
        .expanded(creds.borrow().is_active())
        .build();
    group.add(&expander);

    let (enable_row, scope_row, format_row, pass_row, invalid_row) =
        build_mtls_option_rows(&creds.borrow());
    let (cert_row, cert_clear_btn) = build_file_picker_row(&gettext("Client Certificate"));
    let (key_row, key_clear_btn) = build_file_picker_row(&gettext("Private Key (PEM)"));
    let (ca_row, ca_clear_btn) = build_file_picker_row(&gettext("Custom CA Certificate"));

    for row in [
        enable_row.upcast_ref::<gtk::Widget>(),
        scope_row.upcast_ref(),
        format_row.upcast_ref(),
        cert_row.upcast_ref(),
        key_row.upcast_ref(),
        pass_row.upcast_ref(),
        ca_row.upcast_ref(),
        invalid_row.upcast_ref(),
    ] {
        expander.add_row(row);
    }

    MtlsUi {
        window: window.clone(),
        expander,
        enable_row,
        scope_row,
        format_row,
        cert_row,
        cert_clear_btn,
        key_row,
        key_clear_btn,
        pass_row,
        ca_row,
        ca_clear_btn,
        invalid_row,
        creds,
    }
}

fn build_mtls_option_rows(
    initial: &MtlsCredentials,
) -> (
    adw::SwitchRow,
    adw::ComboRow,
    adw::ComboRow,
    adw::PasswordEntryRow,
    adw::SwitchRow,
) {
    let enable_row = adw::SwitchRow::builder()
        .title(gettext("Enable Custom TLS / Client Certificate"))
        .active(initial.config.enabled)
        .build();
    let scope_row = build_scope_combo(initial.config.scope);
    let format_row = build_format_combo(initial.config.format);
    let pass_row = adw::PasswordEntryRow::builder()
        .title(gettext("Certificate Password"))
        .text(&initial.passphrase)
        .build();
    let invalid_row = adw::SwitchRow::builder()
        .title(gettext("Allow Self-Signed Server Certificates"))
        .subtitle(gettext(
            "Skip certificate chain verification on the selected route",
        ))
        .active(initial.config.accept_invalid_certs)
        .build();
    (enable_row, scope_row, format_row, pass_row, invalid_row)
}

fn build_scope_combo(initial: HeaderScope) -> adw::ComboRow {
    let labels = [
        HeaderScope::Wan.label(),
        HeaderScope::All.label(),
        HeaderScope::Lan.label(),
    ];
    let selected = match initial {
        HeaderScope::Wan => 0,
        HeaderScope::All => 1,
        HeaderScope::Lan => 2,
    };
    adw::ComboRow::builder()
        .title(gettext("Route Scope"))
        .model(&gtk::StringList::new(&[&labels[0], &labels[1], &labels[2]]))
        .selected(selected)
        .build()
}

fn build_format_combo(initial: MtlsFormat) -> adw::ComboRow {
    let labels = [MtlsFormat::Pkcs12.label(), MtlsFormat::Pem.label()];
    let selected = match initial {
        MtlsFormat::Pkcs12 => 0,
        MtlsFormat::Pem => 1,
    };
    adw::ComboRow::builder()
        .title(gettext("Certificate Format"))
        .model(&gtk::StringList::new(&[&labels[0], &labels[1]]))
        .selected(selected)
        .build()
}

fn build_file_picker_row(title: &str) -> (adw::ActionRow, gtk::Button) {
    let row = adw::ActionRow::builder()
        .title(title)
        .use_markup(false)
        .activatable(true)
        .build();
    let choose_icon = gtk::Image::builder()
        .icon_name("document-open-symbolic")
        .valign(gtk::Align::Center)
        .build();
    let clear_btn = gtk::Button::builder()
        .icon_name("user-trash-symbolic")
        .tooltip_text(gettext("Remove file"))
        .css_classes(["flat"])
        .valign(gtk::Align::Center)
        .build();
    row.add_suffix(&choose_icon);
    row.add_suffix(&clear_btn);
    (row, clear_btn)
}

fn sync_mtls_ui(ui: &MtlsUi) {
    let state = ui.creds.borrow();
    let cfg = &state.config;
    ui.expander.set_subtitle(&expander_summary(cfg));

    let enabled = cfg.enabled;
    ui.scope_row.set_sensitive(enabled);
    ui.format_row.set_sensitive(enabled);
    ui.cert_row.set_sensitive(enabled);
    ui.key_row.set_sensitive(enabled);
    ui.pass_row.set_sensitive(enabled);
    ui.ca_row.set_sensitive(enabled);
    ui.invalid_row.set_sensitive(enabled);

    let is_pem = cfg.format == MtlsFormat::Pem;
    ui.key_row.set_visible(is_pem);

    let cert_sub = cfg
        .cert_filename
        .clone()
        .unwrap_or_else(|| gettext("None (optional)"));
    ui.cert_row.set_subtitle(&cert_sub);
    ui.cert_clear_btn.set_visible(cfg.has_client_identity());

    let key_sub = cfg.key_filename.clone().unwrap_or_else(|| {
        gettext("Optional if private key is included in the certificate PEM file")
    });
    ui.key_row.set_subtitle(&key_sub);
    ui.key_clear_btn.set_visible(cfg.key_filename.is_some());

    let ca_sub = cfg
        .ca_filename
        .clone()
        .unwrap_or_else(|| gettext("None (optional)"));
    ui.ca_row.set_subtitle(&ca_sub);
    ui.ca_clear_btn.set_visible(cfg.has_custom_ca());
}

fn expander_summary(cfg: &crate::config::MtlsConfig) -> String {
    if !cfg.is_active() {
        return gettext("Optional PKCS#12 / PEM client certificate or custom CA for WAN/LAN");
    }
    let scope = cfg.scope.short_label();
    if let Some(cert) = cfg.cert_filename.as_deref() {
        fill(
            gettext("{cert} ({scope})"),
            &[("cert", cert), ("scope", &scope)],
        )
    } else if let Some(ca) = cfg.ca_filename.as_deref() {
        fill(
            gettext("CA: {ca} ({scope})"),
            &[("ca", ca), ("scope", &scope)],
        )
    } else {
        fill(
            gettext("Self-signed allowed ({scope})"),
            &[("scope", &scope)],
        )
    }
}

fn connect_mtls_controls(ui: &MtlsUi) {
    connect_toggle_and_combos(ui);
    connect_client_cert_picker(ui);
    connect_private_key_picker(ui);
    connect_ca_and_passphrase(ui);
}

fn connect_toggle_and_combos(ui: &MtlsUi) {
    let u = ui.clone();
    ui.enable_row.connect_active_notify(move |row| {
        u.creds.borrow_mut().config.enabled = row.is_active();
        sync_mtls_ui(&u);
    });

    let u = ui.clone();
    ui.scope_row.connect_selected_notify(move |row| {
        u.creds.borrow_mut().config.scope = match row.selected() {
            1 => HeaderScope::All,
            2 => HeaderScope::Lan,
            _ => HeaderScope::Wan,
        };
        sync_mtls_ui(&u);
    });

    let u = ui.clone();
    ui.format_row.connect_selected_notify(move |row| {
        let new_fmt = if row.selected() == 1 {
            MtlsFormat::Pem
        } else {
            MtlsFormat::Pkcs12
        };
        let mut creds = u.creds.borrow_mut();
        if creds.config.format != new_fmt {
            creds.config.format = new_fmt;
            creds.config.cert_filename = None;
            creds.config.key_filename = None;
            creds.cert_bytes = None;
            creds.key_bytes = None;
        }
        drop(creds);
        sync_mtls_ui(&u);
    });

    let u = ui.clone();
    ui.invalid_row.connect_active_notify(move |row| {
        u.creds.borrow_mut().config.accept_invalid_certs = row.is_active();
        sync_mtls_ui(&u);
    });
}

fn connect_client_cert_picker(ui: &MtlsUi) {
    let u = ui.clone();
    ui.cert_row.connect_activated(move |_| {
        let is_pem = u.creds.borrow().config.format == MtlsFormat::Pem;
        let patterns: &[&str] = if is_pem {
            &["*.pem", "*.crt", "*.cer"]
        } else {
            &["*.p12", "*.pfx"]
        };
        let u_pick = u.clone();
        pick_file_bytes(
            &u.window,
            &gettext("Select Client Certificate"),
            patterns,
            move |name, bytes| {
                let mut creds = u_pick.creds.borrow_mut();
                creds.config.enabled = true;
                creds.config.cert_filename = Some(name);
                creds.cert_bytes = Some(bytes);
                drop(creds);
                u_pick.enable_row.set_active(true);
                sync_mtls_ui(&u_pick);
            },
        );
    });

    let u = ui.clone();
    ui.cert_clear_btn.connect_clicked(move |_| {
        let mut creds = u.creds.borrow_mut();
        creds.config.cert_filename = None;
        creds.cert_bytes = None;
        drop(creds);
        sync_mtls_ui(&u);
    });
}

fn connect_private_key_picker(ui: &MtlsUi) {
    let u = ui.clone();
    ui.key_row.connect_activated(move |_| {
        let u_pick = u.clone();
        pick_file_bytes(
            &u.window,
            &gettext("Select Private Key (PEM)"),
            &["*.key", "*.pem"],
            move |name, bytes| {
                let mut creds = u_pick.creds.borrow_mut();
                creds.config.key_filename = Some(name);
                creds.key_bytes = Some(bytes);
                drop(creds);
                sync_mtls_ui(&u_pick);
            },
        );
    });

    let u = ui.clone();
    ui.key_clear_btn.connect_clicked(move |_| {
        let mut creds = u.creds.borrow_mut();
        creds.config.key_filename = None;
        creds.key_bytes = None;
        drop(creds);
        sync_mtls_ui(&u);
    });
}

fn connect_ca_and_passphrase(ui: &MtlsUi) {
    let u = ui.clone();
    ui.pass_row.connect_changed(move |row| {
        u.creds.borrow_mut().passphrase = row.text().to_string();
    });

    let u = ui.clone();
    ui.ca_row.connect_activated(move |_| {
        let u_pick = u.clone();
        pick_file_bytes(
            &u.window,
            &gettext("Select Custom CA Certificate"),
            &["*.pem", "*.crt", "*.cer", "*.der"],
            move |name, bytes| match crate::config::parse_ca_certificates(&bytes) {
                Ok(_) => {
                    let mut creds = u_pick.creds.borrow_mut();
                    creds.config.enabled = true;
                    creds.config.ca_filename = Some(name);
                    creds.ca_bytes = Some(bytes);
                    drop(creds);
                    u_pick.enable_row.set_active(true);
                    sync_mtls_ui(&u_pick);
                }
                Err(err) => {
                    super::super::show_alert(
                        &u_pick.window,
                        &gettext("Invalid CA Certificate"),
                        &err,
                    );
                }
            },
        );
    });

    let u = ui.clone();
    ui.ca_clear_btn.connect_clicked(move |_| {
        let mut creds = u.creds.borrow_mut();
        creds.config.ca_filename = None;
        creds.ca_bytes = None;
        drop(creds);
        sync_mtls_ui(&u);
    });
}

fn pick_file_bytes(
    window: &adw::ApplicationWindow,
    title: &str,
    patterns: &[&str],
    on_loaded: impl FnOnce(String, Vec<u8>) + 'static,
) {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some(title));
    for pat in patterns {
        filter.add_pattern(pat);
    }
    let all = gtk::FileFilter::new();
    all.set_name(Some(&gettext("All Files")));
    all.add_pattern("*");
    let filters = gtk::gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    filters.append(&all);

    let dialog = gtk::FileDialog::builder()
        .title(title)
        .filters(&filters)
        .default_filter(&filter)
        .modal(true)
        .build();

    let win = window.clone();
    dialog.open(Some(window), gtk::gio::Cancellable::NONE, move |res| {
        let file = match res {
            Ok(f) => f,
            Err(err) => {
                if !err.matches(gtk::DialogError::Dismissed) {
                    log::warn!("Certificate file dialog failed: {}", err);
                }
                return;
            }
        };
        let Some(path) = file.path() else {
            return;
        };
        let name = path
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .unwrap_or("certificate")
            .to_string();
        match read_bounded_cert(&path) {
            Ok(bytes) => on_loaded(name, bytes),
            Err(err) => super::super::show_alert(&win, &gettext("Could Not Read File"), &err),
        }
    });
}

const MAX_CERT_BYTES: u64 = 2 * 1024 * 1024;

fn read_bounded_cert(path: &Path) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > MAX_CERT_BYTES {
        return Err(gettext("Certificate file exceeds the 2 MB size limit."));
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.is_empty() {
        return Err(gettext("The selected certificate file is empty."));
    }
    Ok(bytes)
}
