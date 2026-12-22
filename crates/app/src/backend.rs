//! Talking to the helper and to systemd-logind.
//!
//! The app never runs a program. It sends D-Bus calls to the helper
//! (`org.tunaos.System1`), which asks polkit for each one, and to logind for
//! a restart, which has its own polkit check.

use gtk::gio;
use gtk::glib;
use gtk::prelude::*;

use tuna_system_core::dbus::{BUS_NAME, INTERFACE, OBJECT_PATH, error};
use tuna_system_core::text::Failure;

/// A failed call: what to tell the user, and the raw text for Details.
#[derive(Debug, Clone)]
pub struct CallError {
    pub failure: Failure,
    pub detail: String,
    /// The helper answered that this computer has no image tools at all.
    pub not_image: bool,
}

/// The four calls of the helper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Call {
    GetStatus,
    CheckForUpdate,
    InstallUpdate,
    GoBack,
}

impl Call {
    fn method(self) -> &'static str {
        match self {
            Call::GetStatus => "GetStatus",
            Call::CheckForUpdate => "CheckForUpdate",
            Call::InstallUpdate => "InstallUpdate",
            Call::GoBack => "GoBack",
        }
    }

    /// What a failure of this call means to a person.
    fn failure(self) -> Failure {
        match self {
            Call::GetStatus => Failure::Status,
            Call::CheckForUpdate => Failure::Check,
            Call::InstallUpdate => Failure::Update,
            Call::GoBack => Failure::GoBack,
        }
    }
}

/// `TUNA_SYSTEM_BUS=session` points the app at a test helper on the session bus.
fn bus_type() -> gio::BusType {
    match std::env::var("TUNA_SYSTEM_BUS").as_deref() {
        Ok("session") => gio::BusType::Session,
        _ => gio::BusType::System,
    }
}

async fn proxy(name: &str, path: &str, interface: &str) -> Result<gio::DBusProxy, glib::Error> {
    gio::DBusProxy::for_bus_future(
        bus_type(),
        gio::DBusProxyFlags::DO_NOT_LOAD_PROPERTIES,
        None,
        name,
        path,
        interface,
    )
    .await
}

/// Asks the helper. Returns the text of the bootc status.
pub async fn call(call: Call) -> Result<String, CallError> {
    let fail = |failure: Failure, detail: String| CallError {
        failure,
        detail,
        not_image: false,
    };
    let helper = proxy(BUS_NAME, OBJECT_PATH, INTERFACE)
        .await
        .map_err(|e| fail(Failure::NoHelper, e.to_string()))?;
    // A check or an update can take minutes, and polkit can wait for a
    // password: no timeout.
    let reply = helper
        .call_future(
            call.method(),
            None,
            gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION,
            i32::MAX,
        )
        .await
        .map_err(|e| map_error(call, e))?;
    reply
        .child_value(0)
        .str()
        .map(str::to_owned)
        .ok_or_else(|| fail(call.failure(), "the helper answered with no text".into()))
}

fn map_error(call: Call, mut err: glib::Error) -> CallError {
    let name = gio::DBusError::remote_error(&err).map(|n| n.to_string());
    gio::DBusError::strip_remote_error(&mut err);
    let detail = err.message().to_string();
    let failure = match name.as_deref() {
        Some(error::NOT_ALLOWED) => Failure::NotAllowed,
        Some(error::BUSY) => Failure::Busy,
        Some(error::NOT_IMAGE) => Failure::Check,
        Some(error::FAILED) => call.failure(),
        // The service is not there, or died: the bus says so in its own words.
        Some(n) if n.starts_with("org.freedesktop.DBus.Error.") => Failure::NoHelper,
        _ => call.failure(),
    };
    CallError {
        failure,
        detail,
        not_image: name.as_deref() == Some(error::NOT_IMAGE),
    }
}

/// Restarts the computer. logind asks polkit and may show a password dialog.
pub async fn restart() -> Result<(), String> {
    let logind = proxy(
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
    )
    .await
    .map_err(|e| e.to_string())?;
    logind
        .call_future(
            "Reboot",
            Some(&(true,).to_variant()),
            gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION,
            i32::MAX,
        )
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}
