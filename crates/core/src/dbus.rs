//! The names of the system service. The helper and the app both use these.

/// Well-known bus name of the helper.
pub const BUS_NAME: &str = "org.tunaos.System1";
/// Object path of the helper.
pub const OBJECT_PATH: &str = "/org/tunaos/System1";
/// Interface of the helper.
pub const INTERFACE: &str = "org.tunaos.System1";

/// polkit actions. Each one guards exactly one method. The policy file in
/// `data/` sets who may do it without a password.
pub mod action {
    pub const READ: &str = "org.tunaos.System1.read";
    pub const CHECK: &str = "org.tunaos.System1.check-for-update";
    pub const UPDATE: &str = "org.tunaos.System1.install-update";
    pub const GO_BACK: &str = "org.tunaos.System1.go-back";
}

/// Error names on the bus. The app maps each to a calm sentence.
pub mod error {
    pub const NOT_ALLOWED: &str = "org.tunaos.System1.Error.NotAllowed";
    /// The person closed the password dialog.
    pub const CANCELLED: &str = "org.tunaos.System1.Error.Cancelled";
    pub const BUSY: &str = "org.tunaos.System1.Error.Busy";
    pub const NOT_IMAGE: &str = "org.tunaos.System1.Error.NotImage";
    pub const FAILED: &str = "org.tunaos.System1.Error.Failed";
    /// The work succeeded, but the state could not be read afterwards.
    pub const STATE_UNKNOWN: &str = "org.tunaos.System1.Error.StateUnknown";
}
