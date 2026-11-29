//! `bootc status --json` as Rust types.
//!
//! The shape is `org.containers.bootc/v1`, the stable schema in
//! <https://github.com/bootc-dev/bootc/blob/main/docs/src/host-v1.schema.json>
//! (a copy is in `tests/schema/`). Every field is optional here and unknown
//! fields are ignored, so a newer bootc that adds a field does not break the
//! app. Only the fields that the app shows are modelled.

use serde::Deserialize;

/// What went wrong when reading the status text.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ParseError {
    /// The text is not JSON, or it is JSON of the wrong shape.
    #[error("bootc status is not valid: {0}")]
    Malformed(String),
    /// The text is JSON, but it is not a bootc host document.
    #[error("bootc status has an unknown API version: {0}")]
    UnknownApi(String),
}

/// The whole `bootc status --json` document.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BootcHost {
    #[serde(default)]
    pub api_version: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub spec: HostSpec,
    #[serde(default)]
    pub status: HostStatus,
}

/// What the user asked for: the image that this computer follows.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostSpec {
    #[serde(default)]
    pub image: Option<ImageReference>,
}

/// An image name and how to fetch it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ImageReference {
    pub image: String,
    #[serde(default)]
    pub transport: String,
}

/// The state of the machine.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostStatus {
    /// A version that waits for the next restart.
    #[serde(default)]
    pub staged: Option<BootEntry>,
    /// The version that runs now. Unset when this is not a bootc system.
    #[serde(default)]
    pub booted: Option<BootEntry>,
    /// The version that ran before. Unset when there is none.
    #[serde(default)]
    pub rollback: Option<BootEntry>,
    /// True when the previous version is queued to start at the next restart.
    #[serde(default)]
    pub rollback_queued: bool,
    /// True on a live session: nothing can be changed.
    #[serde(default)]
    pub read_only: bool,
    /// `bootcHost` on a bootc system, absent otherwise.
    #[serde(default, rename = "type")]
    pub host_type: Option<String>,
}

/// One version that the boot menu can start.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BootEntry {
    #[serde(default)]
    pub image: Option<ImageStatus>,
    /// The newest version that the last update check found.
    #[serde(default)]
    pub cached_update: Option<ImageStatus>,
    #[serde(default)]
    pub incompatible: bool,
    #[serde(default)]
    pub pinned: bool,
    /// An update that is downloaded but not allowed to install itself.
    #[serde(default)]
    pub download_only: bool,
}

/// The facts about one image.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageStatus {
    #[serde(default)]
    pub image: Option<ImageReference>,
    #[serde(default)]
    pub version: Option<String>,
    /// RFC 3339 build time.
    #[serde(default)]
    pub timestamp: Option<String>,
    #[serde(default)]
    pub image_digest: String,
    #[serde(default)]
    pub architecture: Option<String>,
}

impl BootcHost {
    /// Reads the text that `bootc status --json` prints.
    pub fn parse(text: &str) -> Result<Self, ParseError> {
        let host: BootcHost =
            serde_json::from_str(text).map_err(|e| ParseError::Malformed(e.to_string()))?;
        if !host.api_version.starts_with("org.containers.bootc/") {
            return Err(ParseError::UnknownApi(host.api_version));
        }
        Ok(host)
    }

    /// True when bootc manages this computer.
    pub fn is_bootc_system(&self) -> bool {
        self.status.booted.is_some()
    }
}
