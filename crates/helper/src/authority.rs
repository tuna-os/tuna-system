//! Asking polkit.

use async_trait::async_trait;
use zbus::zvariant::Value;

/// Decides whether a caller may do an action.
#[async_trait]
pub trait Authority: Send + Sync {
    /// `Ok(())` when allowed. The sender is the caller's unique bus name.
    async fn check(&self, sender: &str, action: &str) -> Result<(), Denied>;
}

/// Why a call is not allowed.
#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum Denied {
    #[error("not authorized")]
    NotAuthorized,
    /// The person closed the password dialog.
    #[error("the password dialog was closed")]
    Dismissed,
    /// polkit could not be asked. The call is refused, never allowed.
    #[error("polkit is not reachable: {0}")]
    Unreachable(String),
}

#[zbus::proxy(
    interface = "org.freedesktop.PolicyKit1.Authority",
    default_service = "org.freedesktop.PolicyKit1",
    default_path = "/org/freedesktop/PolicyKit1/Authority"
)]
trait PolkitAuthority {
    #[allow(clippy::type_complexity)]
    fn check_authorization(
        &self,
        subject: &(&str, std::collections::HashMap<&str, Value<'_>>),
        action_id: &str,
        details: &std::collections::HashMap<&str, &str>,
        flags: u32,
        cancellation_id: &str,
    ) -> zbus::Result<(bool, bool, std::collections::HashMap<String, String>)>;
}

/// polkit on the system bus.
pub struct Polkit {
    connection: zbus::Connection,
}

impl Polkit {
    pub fn new(connection: zbus::Connection) -> Self {
        Polkit { connection }
    }
}

/// `AllowUserInteraction`: polkit may show a password dialog.
const ALLOW_USER_INTERACTION: u32 = 1;

#[async_trait]
impl Authority for Polkit {
    async fn check(&self, sender: &str, action: &str) -> Result<(), Denied> {
        let proxy = PolkitAuthorityProxy::new(&self.connection)
            .await
            .map_err(|e| Denied::Unreachable(e.to_string()))?;
        let mut subject_details = std::collections::HashMap::new();
        subject_details.insert("name", Value::from(sender));
        let (authorized, _challenge, details) = proxy
            .check_authorization(
                &("system-bus-name", subject_details),
                action,
                &std::collections::HashMap::new(),
                ALLOW_USER_INTERACTION,
                "",
            )
            .await
            .map_err(|e| Denied::Unreachable(e.to_string()))?;
        answer(authorized, &details)
    }
}

/// What polkit's answer means. Only `authorized` can allow a call.
fn answer(
    authorized: bool,
    details: &std::collections::HashMap<String, String>,
) -> Result<(), Denied> {
    if authorized {
        Ok(())
    } else if details.contains_key("polkit.dismissed") {
        Err(Denied::Dismissed)
    } else {
        Err(Denied::NotAuthorized)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_dialog_is_not_a_refusal_and_never_a_yes() {
        let none = std::collections::HashMap::new();
        let dismissed = [("polkit.dismissed".to_string(), "true".to_string())].into();
        assert_eq!(answer(true, &none), Ok(()));
        assert_eq!(answer(false, &none), Err(Denied::NotAuthorized));
        assert_eq!(answer(false, &dismissed), Err(Denied::Dismissed));
    }
}
