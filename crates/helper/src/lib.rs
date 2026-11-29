//! The root helper.
//!
//! The app never runs a command as root. It asks this service over D-Bus.
//! For each call the service asks polkit whether the caller may do that one
//! thing, then runs `bootc` with fixed arguments. No argument comes from the
//! caller, so a caller cannot choose an image, a flag or a path.

pub mod authority;
pub mod bootc;
pub mod engine;
pub mod service;

#[cfg(feature = "mock")]
pub mod mock;
