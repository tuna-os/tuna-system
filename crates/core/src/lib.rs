//! The data layer of TunaOS System.
//!
//! It reads three things and turns them into plain facts: the text of
//! `bootc status --json` (from the helper), the `os-release` file, and a few
//! files under `/sys`. It needs no GTK, no D-Bus and no root, so a headless
//! host runs its tests.

pub mod bootc;
pub mod dbus;
pub mod facts;
pub mod model;
pub mod osrelease;
pub mod sysinfo;
pub mod text;

pub use bootc::{BootcHost, ParseError};
pub use model::{GoBack, Managed, SystemState, UpdateState, Version};
pub use osrelease::OsRelease;
