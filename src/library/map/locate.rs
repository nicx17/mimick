//! The computer's position from the XDG Location portal, which asks the user for consent.

use crate::i18n::fill;
use gettextrs::gettext;
use std::time::Duration;

use ashpd::WindowIdentifier;
use ashpd::desktop::location::{Accuracy, CreateSessionOptions, LocationProxy};
use futures_util::StreamExt;
use gtk::prelude::*;

use super::coords::GeoPoint;

const LOCATE_TIMEOUT: Duration = Duration::from_secs(20);

pub async fn current_position(window: &impl IsA<gtk::Window>) -> Result<GeoPoint, String> {
    let identifier = match window.as_ref().native() {
        Some(native) => WindowIdentifier::from_native(&native).await,
        None => None,
    };
    tokio::time::timeout(LOCATE_TIMEOUT, request_with_identifier(identifier))
        .await
        .map_err(|_| gettext("The location service did not answer in time."))?
}

/// Query the XDG Location portal without a parent window (for background upload tagging).
pub async fn background_position(timeout: Duration) -> Result<GeoPoint, String> {
    tokio::time::timeout(timeout, request_with_identifier(None))
        .await
        .map_err(|_| gettext("The location service did not answer in time."))?
}

async fn request_with_identifier(identifier: Option<WindowIdentifier>) -> Result<GeoPoint, String> {
    let proxy = LocationProxy::new().await.map_err(unavailable)?;
    let session = proxy
        .create_session(CreateSessionOptions::default().set_accuracy(Accuracy::Street))
        .await
        .map_err(unavailable)?;
    let mut updates = proxy
        .receive_location_updated()
        .await
        .map_err(unavailable)?;
    proxy
        .start(&session, identifier.as_ref(), Default::default())
        .await
        .map_err(unavailable)?
        .response()
        .map_err(|err| {
            fill(
                gettext("Location access was not allowed ({err})."),
                &[("err", &err.to_string())],
            )
        })?;
    let location = updates.next().await;
    let _ = session.close().await;
    let location = location.ok_or(&gettext("The location service stopped before finding you."))?;
    GeoPoint::new(location.latitude(), location.longitude())
        .ok_or_else(|| gettext("The location service returned an invalid position."))
}

fn unavailable(err: ashpd::Error) -> String {
    fill(
        gettext("Location services are unavailable ({err}). Check that they are turned on."),
        &[("err", &err.to_string())],
    )
}
