//! Integrates StatusNotifier tray functionality with live sync state and dynamic badges.
//!
//! Uses `ksni` to expose a system tray icon with a live status header,
//! dynamic Pause/Resume label, tooltip, and colored corner-dot overlay badge
//! reflecting Idle, Syncing, Paused, Offline, and Error states.

use crate::i18n::{fill, plural_n};
use crate::state_manager::AppState;
use gettextrs::{gettext, ngettext};
use ksni::TrayMethods;
use ksni::menu::{MenuItem, StandardItem};
use tokio::sync::watch;

/// High-level synchronization status reflected in the tray icon, tooltip, and menu.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum TrayStatus {
    #[default]
    Idle,
    Syncing {
        remaining: usize,
    },
    Paused {
        reason: Option<String>,
    },
    Offline,
    Error {
        failed: usize,
        message: Option<String>,
    },
}

impl TrayStatus {
    /// Derive the tray status from the shared runtime `AppState`.
    pub fn from_app_state(state: &AppState) -> Self {
        if state.paused {
            return Self::Paused {
                reason: state.pause_reason.clone(),
            };
        }
        if state.active_workers > 0 || state.queue_size > 0 || state.transfer.active {
            return Self::Syncing {
                remaining: state.queue_size.max(state.active_workers),
            };
        }
        if state.status.eq_ignore_ascii_case("offline") {
            return Self::Offline;
        }
        if state.failed_count > 0 || state.last_error.is_some() {
            return Self::Error {
                failed: state.failed_count,
                message: state.last_error.clone(),
            };
        }
        Self::Idle
    }

    /// Short human-readable summary shown in the tray tooltip and top menu row.
    pub fn summary(&self) -> String {
        match self {
            Self::Idle => gettext("Up to date"),
            Self::Syncing { remaining } if *remaining > 0 => fill(
                ngettext(
                    "Syncing ({n} item left)",
                    "Syncing ({n} items left)",
                    plural_n(*remaining),
                ),
                &[("n", &remaining.to_string())],
            ),
            Self::Syncing { .. } => gettext("Syncing…"),
            Self::Paused {
                reason: Some(reason),
            } if !reason.trim().is_empty() => {
                fill(gettext("Paused — {reason}"), &[("reason", reason.trim())])
            }
            Self::Paused { .. } => gettext("Paused"),
            Self::Offline => gettext("Offline"),
            Self::Error { failed, .. } if *failed > 0 => fill(
                ngettext(
                    "Sync issue ({n} failed)",
                    "Sync issue ({n} failed)",
                    plural_n(*failed),
                ),
                &[("n", &failed.to_string())],
            ),
            Self::Error {
                message: Some(msg), ..
            } if !msg.trim().is_empty() => {
                fill(gettext("Error — {reason}"), &[("reason", msg.trim())])
            }
            Self::Error { .. } => gettext("Sync error"),
        }
    }

    fn is_paused(&self) -> bool {
        matches!(self, Self::Paused { .. })
    }

    /// RGB badge dot color for non-idle states.
    fn badge_rgb(&self) -> Option<(u8, u8, u8)> {
        match self {
            Self::Idle => None,
            Self::Syncing { .. } => Some((53, 132, 228)),
            Self::Paused { .. } => Some((229, 165, 10)),
            Self::Offline => Some((134, 134, 140)),
            Self::Error { .. } => Some((224, 27, 36)),
        }
    }
}

/// Represents the tray state shared with ksni menu callbacks and GTK main loop.
#[derive(Debug)]
pub struct MimickTray {
    /// Sender used to signal the GTK main loop to open the settings window.
    pub settings_tx: watch::Sender<bool>,
    /// Sender used to signal the GTK main loop to open the library window.
    pub library_tx: watch::Sender<bool>,
    /// Sender used to request a graceful application quit from the GTK main loop.
    pub quit_tx: watch::Sender<bool>,
    /// Sender used to toggle the paused state from the tray.
    pub pause_tx: watch::Sender<bool>,
    /// Sender used to request an immediate catch-up scan.
    pub sync_now_tx: watch::Sender<bool>,
    /// Cached from `Config` at tray construction to avoid disk I/O per menu open.
    pub library_view_enabled: bool,
    /// Current live sync state surfaced via badge, tooltip, and menu header.
    pub status: TrayStatus,
}

impl ksni::Tray for MimickTray {
    fn id(&self) -> String {
        "mimick_tray".to_string()
    }

    fn icon_name(&self) -> String {
        "dev.nicx.mimick".to_string()
    }

    fn overlay_icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.status
            .badge_rgb()
            .map(|rgb| vec![corner_dot_icon(24, rgb)])
            .unwrap_or_default()
    }

    fn status(&self) -> ksni::Status {
        match self.status {
            TrayStatus::Error { .. } => ksni::Status::NeedsAttention,
            _ => ksni::Status::Active,
        }
    }

    fn title(&self) -> String {
        gettext("Mimick Sync")
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: gettext("Mimick Sync"),
            description: self.status.summary(),
            ..Default::default()
        }
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        let mut items = vec![status_item(&self.status.summary()), MenuItem::Separator];
        if self.library_view_enabled {
            items.push(library_item());
        }
        items.extend([
            settings_item(),
            pause_item(self.status.is_paused()),
            sync_now_item(),
            MenuItem::Separator,
            quit_item(),
        ]);
        items
    }
}

fn status_item(summary: &str) -> MenuItem<MimickTray> {
    StandardItem {
        label: summary.to_string(),
        enabled: false,
        ..Default::default()
    }
    .into()
}

fn library_item() -> MenuItem<MimickTray> {
    StandardItem {
        label: gettext("Library"),
        activate: Box::new(|tray: &mut MimickTray, _| {
            let _ = tray.library_tx.send(true);
        }),
        ..Default::default()
    }
    .into()
}

fn settings_item() -> MenuItem<MimickTray> {
    StandardItem {
        label: gettext("Settings"),
        activate: Box::new(|tray: &mut MimickTray, _| {
            let _ = tray.settings_tx.send(true);
        }),
        ..Default::default()
    }
    .into()
}

fn pause_item(paused: bool) -> MenuItem<MimickTray> {
    StandardItem {
        label: if paused {
            gettext("Resume Sync")
        } else {
            gettext("Pause Sync")
        },
        activate: Box::new(|tray: &mut MimickTray, _| {
            let _ = tray.pause_tx.send(true);
        }),
        ..Default::default()
    }
    .into()
}

fn sync_now_item() -> MenuItem<MimickTray> {
    StandardItem {
        label: gettext("Sync Now"),
        activate: Box::new(|tray: &mut MimickTray, _| {
            let _ = tray.sync_now_tx.send(true);
        }),
        ..Default::default()
    }
    .into()
}

fn quit_item() -> MenuItem<MimickTray> {
    StandardItem {
        label: gettext("Quit"),
        activate: Box::new(|tray: &mut MimickTray, _| {
            let _ = tray.quit_tx.send(true);
        }),
        ..Default::default()
    }
    .into()
}

/// Render an antialiased bottom-right status dot (ARGB32 big-endian) on a transparent canvas.
fn corner_dot_icon(size: i32, (r, g, b): (u8, u8, u8)) -> ksni::Icon {
    let mut data = vec![0_u8; (size * size * 4) as usize];
    let cx = f32::from(size as u16) - 6.0;
    let cy = f32::from(size as u16) - 6.0;
    let inner_r = 4.2_f32;
    let outer_r = 5.4_f32;
    for y in 0..size {
        for x in 0..size {
            let dx = (x as f32 + 0.5) - cx;
            let dy = (y as f32 + 0.5) - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            let idx = ((y * size + x) * 4) as usize;
            if dist <= inner_r {
                data[idx..idx + 4].copy_from_slice(&[255, r, g, b]);
            } else if dist <= outer_r {
                let alpha = ((outer_r - dist) / (outer_r - inner_r)).clamp(0.0, 1.0);
                data[idx..idx + 4].copy_from_slice(&[(alpha * 220.0) as u8, 255, 255, 255]);
            }
        }
    }
    ksni::Icon {
        width: size,
        height: size,
        data,
    }
}

/// Channels and handles returned by tray initialization to manage signals.
pub struct TrayHandles {
    /// Active ksni tray handle.
    pub handle: ksni::Handle<MimickTray>,
    /// Receiver for the settings-open signal.
    pub settings_rx: watch::Receiver<bool>,
    /// Receiver for the library-open signal.
    pub library_rx: watch::Receiver<bool>,
    /// Receiver for the application quit signal.
    pub quit_rx: watch::Receiver<bool>,
    /// Receiver for the pause/resume signal.
    pub pause_rx: watch::Receiver<bool>,
    /// Receiver for the catch-up sync request signal.
    pub sync_now_rx: watch::Receiver<bool>,
}

/// Asynchronously construct and spawn the system tray icon, returning control channels.
pub async fn build_tray(
    library_view_enabled: bool,
    initial_status: TrayStatus,
) -> Result<TrayHandles, ksni::Error> {
    let (settings_tx, settings_rx) = watch::channel(false);
    let (library_tx, library_rx) = watch::channel(false);
    let (quit_tx, quit_rx) = watch::channel(false);
    let (pause_tx, pause_rx) = watch::channel(false);
    let (sync_now_tx, sync_now_rx) = watch::channel(false);
    let tray = MimickTray {
        settings_tx,
        library_tx,
        quit_tx,
        pause_tx,
        sync_now_tx,
        library_view_enabled,
        status: initial_status,
    };
    let handle = if ashpd::is_sandboxed() {
        tray.disable_dbus_name(true).spawn().await?
    } else {
        tray.spawn().await?
    };
    Ok(TrayHandles {
        handle,
        settings_rx,
        library_rx,
        quit_rx,
        pause_rx,
        sync_now_rx,
    })
}

#[cfg(test)]
mod tests {
    use super::{TrayStatus, corner_dot_icon};
    use crate::state_manager::AppState;

    #[test]
    fn tray_status_tracks_priority_order() {
        let mut state = AppState::default();
        assert_eq!(TrayStatus::from_app_state(&state), TrayStatus::Idle);

        state.failed_count = 2;
        assert!(matches!(
            TrayStatus::from_app_state(&state),
            TrayStatus::Error { failed: 2, .. }
        ));

        state.status = "offline".into();
        assert_eq!(TrayStatus::from_app_state(&state), TrayStatus::Offline);

        state.queue_size = 5;
        assert_eq!(
            TrayStatus::from_app_state(&state),
            TrayStatus::Syncing { remaining: 5 }
        );

        state.paused = true;
        state.pause_reason = Some("Battery".into());
        assert_eq!(
            TrayStatus::from_app_state(&state),
            TrayStatus::Paused {
                reason: Some("Battery".into())
            }
        );
    }

    #[test]
    fn corner_dot_icon_produces_non_empty_argb_buffer() {
        let icon = corner_dot_icon(24, (53, 132, 228));
        assert_eq!(icon.data.len(), 24 * 24 * 4);
        assert!(icon.data.as_chunks::<4>().0.iter().any(|px| px[0] == 255));
    }
}
