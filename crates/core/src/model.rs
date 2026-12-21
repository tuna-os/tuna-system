//! The facts the app shows, derived from the bootc status.
//!
//! This is the one place that decides what "update ready" or "can go back"
//! means. The window only draws the answer.

use chrono::{DateTime, FixedOffset};

use crate::bootc::{BootEntry, BootcHost, ImageStatus};

/// One version of the system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    /// The version text, for example `44.20261129.0`. Unset when the image has none.
    pub version: Option<String>,
    /// When the image was built.
    pub built: Option<DateTime<FixedOffset>>,
    /// The image fingerprint, `sha256:...`.
    pub digest: String,
    /// The image name, for example `ghcr.io/tuna-os/bonito:gnome`.
    pub reference: Option<String>,
    pub architecture: Option<String>,
}

impl Version {
    fn from_image(image: &ImageStatus) -> Self {
        Version {
            version: image.version.clone().filter(|v| !v.trim().is_empty()),
            built: image
                .timestamp
                .as_deref()
                .and_then(|t| DateTime::parse_from_rfc3339(t).ok()),
            digest: image.image_digest.clone(),
            reference: image.image.as_ref().map(|i| i.image.clone()),
            architecture: image.architecture.clone(),
        }
    }

    /// The first twelve characters of the fingerprint, without `sha256:`.
    pub fn short_digest(&self) -> &str {
        let d = self.digest.strip_prefix("sha256:").unwrap_or(&self.digest);
        d.char_indices().nth(12).map_or(d, |(index, _)| &d[..index])
    }
}

/// Where an update stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateState {
    /// A newer version is installed and starts at the next restart.
    Ready(Version),
    /// The last check found a newer version. It is not installed yet.
    Available(Version),
    /// No newer version is known. This is "up to date" after a successful check.
    NoneKnown,
}

/// Whether the computer can start its previous version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoBack {
    /// There is no earlier version on this computer.
    Unavailable,
    /// The earlier version is kept. A restart does not use it yet.
    Available(Version),
    /// The earlier version starts at the next restart.
    Queued(Version),
}

/// A computer that bootc manages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Managed {
    pub running: Version,
    pub update: UpdateState,
    pub previous: GoBack,
    /// The running version carries changes that bootc does not manage
    /// (for example packages added with rpm-ostree).
    pub has_local_changes: bool,
}

/// The kind of computer this is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SystemState {
    /// An ordinary installation. There are no image updates to manage.
    NotImage,
    /// A live session, for example the installer medium. Nothing can change.
    LiveSession,
    Managed(Box<Managed>),
}

impl SystemState {
    /// Reads a parsed status.
    pub fn from_host(host: &BootcHost) -> Self {
        let Some(booted) = host.status.booted.as_ref() else {
            return SystemState::NotImage;
        };
        if host.status.read_only {
            return SystemState::LiveSession;
        }
        let running = booted
            .image
            .as_ref()
            .map(Version::from_image)
            .unwrap_or_else(|| Version {
                version: None,
                built: None,
                digest: String::new(),
                reference: host.spec.image.as_ref().map(|i| i.image.clone()),
                architecture: None,
            });
        SystemState::Managed(Box::new(Managed {
            update: update_state(host, booted, &running),
            previous: go_back(host),
            has_local_changes: booted.incompatible,
            running,
        }))
    }
}

fn update_state(host: &BootcHost, booted: &BootEntry, running: &Version) -> UpdateState {
    let differs = |v: &Version| !v.digest.is_empty() && v.digest != running.digest;
    if let Some(staged) = host.status.staged.as_ref().and_then(|s| {
        s.image
            .as_ref()
            .map(|i| (Version::from_image(i), s.download_only))
    }) && differs(&staged.0)
    {
        // A download-only update does not install itself at shutdown.
        return if staged.1 {
            UpdateState::Available(staged.0)
        } else {
            UpdateState::Ready(staged.0)
        };
    }
    if let Some(found) = booted.cached_update.as_ref().map(Version::from_image)
        && differs(&found)
    {
        return UpdateState::Available(found);
    }
    UpdateState::NoneKnown
}

fn go_back(host: &BootcHost) -> GoBack {
    let Some(image) = host.status.rollback.as_ref().and_then(|r| r.image.as_ref()) else {
        return GoBack::Unavailable;
    };
    let version = Version::from_image(image);
    if host.status.rollback_queued {
        GoBack::Queued(version)
    } else {
        GoBack::Available(version)
    }
}
