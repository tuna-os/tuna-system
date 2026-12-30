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
    /// The person closed the password dialog. They know, so say nothing.
    pub cancelled: bool,
    /// The change was made, but the new state is not known.
    pub state_unknown: bool,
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
        cancelled: false,
        state_unknown: false,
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
        Some(error::NOT_ALLOWED | error::CANCELLED) => Failure::NotAllowed,
        Some(error::BUSY) => Failure::Busy,
        Some(error::NOT_IMAGE) => Failure::Check,
        Some(error::FAILED) => call.failure(),
        Some(error::STATE_UNKNOWN) => Failure::Status,
        // Nothing on this computer can provide the service.
        Some("org.freedesktop.DBus.Error.ServiceUnknown") => Failure::NotInstalled,
        // The service did not start, or died: the bus says so in its own words.
        Some(n) if n.starts_with("org.freedesktop.DBus.Error.") => Failure::NoHelper,
        _ => call.failure(),
    };
    CallError {
        failure,
        detail,
        not_image: name.as_deref() == Some(error::NOT_IMAGE),
        cancelled: name.as_deref() == Some(error::CANCELLED),
        state_unknown: name.as_deref() == Some(error::STATE_UNKNOWN),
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

#[cfg(test)]
mod tests {
    use super::*;

    /// What the app says when the bus answers a call with this error name.
    fn failure_of(name: &str) -> Failure {
        let err = gio::DBusError::new_for_dbus_error(name, "a detail");
        map_error(Call::GetStatus, err).failure
    }

    #[test]
    fn a_missing_service_is_not_a_silent_one() {
        assert_eq!(
            failure_of("org.freedesktop.DBus.Error.ServiceUnknown"),
            Failure::NotInstalled
        );
        for name in ["NoReply", "TimedOut", "Spawn.ChildExited", "AccessDenied"] {
            assert_eq!(
                failure_of(&format!("org.freedesktop.DBus.Error.{name}")),
                Failure::NoHelper,
                "{name}"
            );
        }
        assert_eq!(failure_of(error::FAILED), Failure::Status);
        assert_eq!(failure_of(error::BUSY), Failure::Busy);
    }

    #[test]
    fn a_change_with_an_unread_state_never_says_unchanged() {
        for call in [
            Call::GetStatus,
            Call::CheckForUpdate,
            Call::InstallUpdate,
            Call::GoBack,
        ] {
            let err = gio::DBusError::new_for_dbus_error(error::STATE_UNKNOWN, "a detail");
            let mapped = map_error(call, err);
            assert_eq!(mapped.failure, Failure::Status, "{call:?}");
            assert!(mapped.state_unknown, "{call:?}");
        }
        let err = gio::DBusError::new_for_dbus_error(error::FAILED, "a detail");
        assert!(!map_error(Call::GoBack, err).state_unknown);
    }

    #[test]
    fn only_a_closed_password_dialog_is_cancelled() {
        for (name, cancelled) in [
            (error::CANCELLED, true),
            (error::NOT_ALLOWED, false),
            (error::FAILED, false),
        ] {
            let err = gio::DBusError::new_for_dbus_error(name, "a detail");
            assert_eq!(
                map_error(Call::InstallUpdate, err).cancelled,
                cancelled,
                "{name}"
            );
        }
    }
}
