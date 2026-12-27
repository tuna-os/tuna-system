//! The text that a person copies into a support request.
//!
//! It names the system and its version. It holds no user name, no host name,
//! no address and no file path from the user's home.

use crate::facts::{SecureBoot, Tpm};
use crate::model::{GoBack, SystemState, UpdateState, Version};
use crate::osrelease::OsRelease;
use crate::text::plain_date;

/// Everything that the text needs, already read.
#[derive(Debug, Clone)]
pub struct SystemInfo<'a> {
    pub app_version: &'a str,
    pub os: &'a OsRelease,
    /// `None`: the state could not be read.
    pub state: Option<&'a SystemState>,
    pub kernel: Option<&'a str>,
    pub desktop: Option<&'a str>,
    pub secure_boot: SecureBoot,
    pub tpm: Tpm,
}

impl SystemInfo<'_> {
    /// Plain text, one fact per line.
    pub fn to_text(&self) -> String {
        let mut out = String::from("TunaOS system information\n\n");
        line(&mut out, "System", self.os.display_name());
        if let Some(variant) = self.os.get("VARIANT") {
            line(&mut out, "Edition", Some(variant));
        }
        match self.state {
            Some(SystemState::Managed(m)) => {
                version_lines(&mut out, "Running", &m.running);
                line(&mut out, "Update", Some(&update_line(&m.update)));
                line(
                    &mut out,
                    "Previous version",
                    Some(&previous_line(&m.previous)),
                );
                if m.has_local_changes {
                    line(
                        &mut out,
                        "Local changes",
                        Some("yes (added on this computer)"),
                    );
                }
            }
            Some(SystemState::LiveSession) => {
                line(&mut out, "Mode", Some("live session (nothing installed)"));
                line(&mut out, "Version", self.os.display_version());
            }
            Some(SystemState::NotImage) => {
                line(&mut out, "Mode", Some("not a system image installation"));
                line(&mut out, "Version", self.os.display_version());
            }
            None => {
                line(&mut out, "Mode", None);
                line(&mut out, "Version", self.os.display_version());
            }
        }
        line(&mut out, "Desktop", self.desktop);
        line(&mut out, "Kernel", self.kernel);
        line(
            &mut out,
            "Secure Boot",
            Some(secure_boot_word(self.secure_boot)),
        );
        line(&mut out, "TPM chip", Some(tpm_word(self.tpm)));
        out.push_str(&format!(
            "\nCopied from TunaOS System {}\n",
            self.app_version
        ));
        out
    }
}

fn line(out: &mut String, label: &str, value: Option<&str>) {
    out.push_str(&format!("{label}: {}\n", value.unwrap_or("not known")));
}

fn version_lines(out: &mut String, label: &str, v: &Version) {
    line(out, &format!("{label} version"), v.version.as_deref());
    let built = v.built.as_ref().map(plain_date);
    line(out, "Built", built.as_deref());
    line(out, "Image", v.reference.as_deref());
    if !v.digest.is_empty() {
        line(out, "Image fingerprint", Some(&v.digest));
    }
    line(out, "Architecture", v.architecture.as_deref());
}

fn update_line(u: &UpdateState) -> String {
    match u {
        UpdateState::Ready(v) => format!("ready, restart to finish ({})", short(v)),
        UpdateState::Available(v) => format!("available ({})", short(v)),
        UpdateState::NoneKnown => "none found".to_string(),
    }
}

fn previous_line(g: &GoBack) -> String {
    match g {
        GoBack::Unavailable => "none".to_string(),
        GoBack::Available(v) => format!("kept ({})", short(v)),
        GoBack::Queued(v) => format!("starts at the next restart ({})", short(v)),
    }
}

fn short(v: &Version) -> String {
    match (&v.version, v.digest.is_empty()) {
        (Some(version), _) => version.clone(),
        (None, false) => format!("fingerprint {}", v.short_digest()),
        (None, true) => "unnamed".to_string(),
    }
}

pub fn secure_boot_word(s: SecureBoot) -> &'static str {
    match s {
        SecureBoot::On => "on",
        SecureBoot::Off => "off",
        SecureBoot::NotUefi => "not available (not started in UEFI mode)",
        SecureBoot::Unknown => "not known",
    }
}

pub fn tpm_word(t: Tpm) -> &'static str {
    match t {
        Tpm::Missing => "none found",
        Tpm::Version12 => "found, version 1.2 (too old to unlock the disk)",
        Tpm::Version2 => "found, version 2.0",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bootc::BootcHost;

    #[test]
    fn text_names_the_system_and_leaks_nothing_personal() {
        let json = std::fs::read_to_string(format!(
            "{}/../../tests/fixtures/bootc/update-staged.json",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        let state = SystemState::from_host(&BootcHost::parse(&json).unwrap());
        let os = OsRelease::parse("PRETTY_NAME=\"Bonito\"\nVARIANT=\"Bonito gnome\"\n");
        let info = |secure_boot| SystemInfo {
            app_version: "0.1.0",
            os: &os,
            state: Some(&state),
            kernel: Some("6.17.9"),
            desktop: Some("GNOME"),
            secure_boot,
            tpm: Tpm::Version2,
        };
        let text = info(SecureBoot::On).to_text();
        assert!(text.contains("Bonito gnome"));
        assert!(text.contains("6.17.9"));
        assert!(text.contains("GNOME"));
        let SystemState::Managed(m) = &state else {
            panic!("a managed system");
        };
        let UpdateState::Ready(update) = &m.update else {
            panic!("an update that waits for a restart");
        };
        let GoBack::Available(previous) = &m.previous else {
            panic!("a kept previous version");
        };
        assert!(text.contains("44.20261129.0"));
        assert!(text.contains("44.20261120.0"));
        assert!(text.contains(update.version.as_deref().unwrap()));
        assert!(text.contains(previous.version.as_deref().unwrap()));
        // Each state has its own line, so a change of state shows in the text.
        assert_ne!(
            update_line(&m.update),
            update_line(&UpdateState::Available(update.clone()))
        );
        assert_ne!(
            previous_line(&m.previous),
            previous_line(&GoBack::Queued(previous.clone()))
        );
        assert!(!m.running.digest.is_empty());
        assert!(text.contains(&m.running.digest));
        assert!(text.contains(secure_boot_word(SecureBoot::On)));
        assert!(text.contains(tpm_word(Tpm::Version2)));
        // A change of the Secure Boot state shows in the text.
        assert_ne!(text, info(SecureBoot::Off).to_text());
        assert!(!text.contains("/home/"));
        assert!(!text.to_lowercase().contains("hostname"));
    }

    /// The text that a person sends when the app cannot read the system must
    /// not claim that this is not an image system.
    #[test]
    fn an_unread_state_is_not_known() {
        let os = OsRelease::parse("PRETTY_NAME=\"Bonito\"\nVERSION_ID=44\n");
        let text = SystemInfo {
            app_version: "0.1.0",
            os: &os,
            state: None,
            kernel: None,
            desktop: None,
            secure_boot: SecureBoot::Unknown,
            tpm: Tpm::Missing,
        }
        .to_text();
        assert!(text.contains("44"));
        // The text of an unread state is not the text of a system without an image.
        for other in [SystemState::NotImage, SystemState::LiveSession] {
            let known = SystemInfo {
                app_version: "0.1.0",
                os: &os,
                state: Some(&other),
                kernel: None,
                desktop: None,
                secure_boot: SecureBoot::Unknown,
                tpm: Tpm::Missing,
            }
            .to_text();
            assert_ne!(text, known);
        }
    }
}
