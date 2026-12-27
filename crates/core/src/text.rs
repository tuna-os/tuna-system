//! Every sentence the app shows about the system, in one place.
//!
//! The tone follows the TunaOS guide: short, calm, no program names. A test
//! at the bottom fails when a sentence uses a word that only an administrator
//! knows. The window adds only layout.

use chrono::{DateTime, FixedOffset};

use crate::model::{GoBack, SystemState, UpdateState, Version};

/// A headline and one sentence below it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub title: String,
    pub body: String,
}

fn msg(title: impl Into<String>, body: impl Into<String>) -> Message {
    Message {
        title: title.into(),
        body: body.into(),
    }
}

/// `29 November 2026`. The app shows a localized date instead; this one is
/// for the text that people copy into a support request.
pub fn plain_date(date: &DateTime<FixedOffset>) -> String {
    date.format("%-d %B %Y").to_string()
}

/// The name of a version for a sentence: `version 44.1` or
/// `the version from 29 November 2026`.
pub fn version_label(v: &Version) -> String {
    match (v.readable_version(), &v.built, &v.version) {
        (Some(version), _, _) => format!("version {version}"),
        (None, Some(built), _) => format!("the version from {}", plain_date(built)),
        (None, None, Some(commit)) => format!("version {commit}"),
        (None, None, None) => "this version".to_string(),
    }
}

/// The same name for a title: `Version 44.1` or
/// `the Version from 29 November 2026`.
fn version_title(v: &Version) -> String {
    let label = version_label(v);
    match label.strip_prefix("the version") {
        Some(rest) => format!("the Version{rest}"),
        None => capitalize(&label),
    }
}

/// The headline on the Overview and Updates pages.
///
/// `checked` is true after a check in this session found nothing new.
pub fn update_headline(state: &SystemState, checked: bool) -> Message {
    match state {
        SystemState::NotImage => msg(
            "This Computer Cannot Be Updated Here",
            "This computer was not installed from a TunaOS system image, so this app cannot update it.",
        ),
        SystemState::LiveSession => msg(
            "This Is a Live Session",
            "Nothing is installed on this computer yet, so there is nothing to update.",
        ),
        SystemState::Managed(m) => match &m.update {
            UpdateState::Ready(v) => msg(
                "Update Ready",
                format!(
                    "{} is installed. Restart your computer to finish.",
                    capitalize(&version_label(v))
                ),
            ),
            UpdateState::Available(v) => msg(
                "Update Available",
                format!("{} is ready to download.", capitalize(&version_label(v))),
            ),
            UpdateState::NoneKnown if checked => msg("Up to Date", "You have the newest version."),
            UpdateState::NoneKnown => msg(
                "Not Checked Yet",
                "Check for updates to make sure that you have the newest version.",
            ),
        },
    }
}

/// The Previous Version page.
pub fn go_back_message(state: &SystemState) -> Message {
    let SystemState::Managed(m) = state else {
        return msg(
            "No Previous Version Here",
            "This computer does not keep an earlier version.",
        );
    };
    let waiting_update = matches!(m.update, UpdateState::Ready(_));
    match &m.previous {
        GoBack::Unavailable => msg(
            "No Previous Version Yet",
            "After your next update, this version stays on your computer as a safe copy. Then you can come back to it.",
        ),
        GoBack::Available(v) if m.keeps_newer() => msg(
            "You Run an Earlier Version",
            format!(
                "Your computer keeps {} too, which is newer, and can start it again. \
                 Your files and apps stay as they are.",
                version_label(v)
            ),
        ),
        GoBack::Available(v) => {
            let mut body = format!(
                "Your computer can start {} again. \
                 Your files and apps stay as they are. \
                 An automatic update can bring the newer version back later.",
                version_label(v)
            );
            if waiting_update {
                body.push_str(" The update that waits to install is dropped.");
            }
            msg("Something Wrong After an Update?", body)
        }
        GoBack::Queued(v) if m.keeps_newer() => msg(
            "Ready for the Newer Version",
            format!(
                "Your computer starts {} the next time that you restart.",
                version_label(v)
            ),
        ),
        GoBack::Queued(v) => msg(
            "Ready to Go Back",
            format!(
                "Your computer starts {} the next time that you restart. \
                 An automatic update can bring the newer version back later.",
                version_label(v)
            ),
        ),
    }
}

/// The label of the button that starts the kept version, and of the same button
/// in the question that follows.
pub fn go_back_button(state: &SystemState) -> &'static str {
    match state {
        SystemState::Managed(m) if m.keeps_newer() => "Use Newer Version",
        _ => "Go Back",
    }
}

/// The question in the dialog before the kept version is set to start.
pub fn go_back_confirm(kept: &Version, newer: bool) -> Message {
    let title = if newer {
        format!("Use {}?", version_title(kept))
    } else {
        format!("Go Back to {}?", version_title(kept))
    };
    msg(
        title,
        "Your computer starts this version the next time that you restart. Your files and apps stay. \
         System settings, user accounts and passwords return to how they were in that version.",
    )
}

/// Shown while an update installs.
pub fn installing() -> Message {
    msg(
        "Installing the update…",
        "This can take a few minutes. You can keep working, or close this window: the update continues and a notification tells you when it ends.",
    )
}

/// The notification after the window is closed during an install.
pub fn install_continues() -> Message {
    msg(
        "The update continues",
        "Keep your computer on. A notification tells you when the update ends.",
    )
}

/// Said when a check or an update fails. `detail` is for the Details row only.
pub fn failure(what: Failure) -> Message {
    match what {
        Failure::Status => msg(
            "Could Not Read Your System",
            "Try again. If this stays, ask for help and copy the system information.",
        ),
        Failure::Check => msg(
            "Could Not Check for Updates",
            "Make sure that you are online, then try again.",
        ),
        Failure::Update => msg(
            "Could Not Install the Update",
            "Your computer is unchanged and still works. Make sure that you are online, then try again.",
        ),
        Failure::GoBack => msg(
            "Could Not Go Back",
            "Your computer is unchanged and still works. Try again, or ask for help.",
        ),
        Failure::Restart => msg(
            "Could Not Restart",
            "Restart from the power menu of your desktop to finish the change.",
        ),
        Failure::Busy => msg(
            "Your Computer Is Busy with an Update",
            "Wait a few minutes, then try again.",
        ),
        Failure::NotAllowed => msg(
            "Permission Needed",
            "An administrator must allow this change.",
        ),
        Failure::NoHelper => msg(
            "The System Service Does Not Answer",
            "Restart your computer and try again. If this stays, ask for help and copy the system information.",
        ),
        Failure::NotInstalled => msg(
            "This Computer Has No TunaOS Update Service",
            "This app needs that service to look at your system and update it. The service comes with the system, not with this app.",
        ),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Status,
    Check,
    Update,
    GoBack,
    Restart,
    Busy,
    NotAllowed,
    /// The system service is there, but does not answer.
    NoHelper,
    /// This computer does not have the system service.
    NotInstalled,
}

impl Failure {
    /// Asking again can help. It cannot add a service that is not installed.
    pub fn can_try_again(self) -> bool {
        self != Failure::NotInstalled
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bootc::BootcHost;

    #[test]
    fn dates_versions_and_capitalization_are_formatted() {
        let date = DateTime::parse_from_rfc3339("2026-11-29T03:10:02Z").unwrap();
        assert_eq!(plain_date(&date), "29 November 2026");

        let version = Version {
            version: Some("44.1".into()),
            built: None,
            digest: "sha256:abc".into(),
            reference: None,
            architecture: None,
        };
        let named = version_label(&version);
        assert!(named.contains("44.1"));
        let dated = Version {
            version: None,
            built: Some(date),
            digest: String::new(),
            reference: None,
            architecture: None,
        };
        let dated_label = version_label(&dated);
        assert!(dated_label.contains(&plain_date(&date)));
        let unnamed = Version {
            version: None,
            built: None,
            digest: String::new(),
            reference: None,
            architecture: None,
        };
        let unnamed_label = version_label(&unnamed);
        // Each case names the version in its own way.
        assert_ne!(named, dated_label);
        assert_ne!(named, unnamed_label);
        assert_ne!(dated_label, unnamed_label);
        assert_eq!(capitalize("tuna"), "Tuna");
        assert_eq!(capitalize(""), "");
    }

    /// Words that only an administrator knows. None may reach the screen.
    const JARGON: &[&str] = &[
        "bootc",
        "ostree",
        "deployment",
        "rollback",
        "staged",
        "polkit",
        "pkexec",
        "sysroot",
        "registry",
        "container",
        "reboot",
        "digest",
        "sha256",
        "systemd",
        "d-bus",
        "dbus",
    ];

    fn fixture(name: &str) -> SystemState {
        let path = format!(
            "{}/../../tests/fixtures/bootc/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(&path).unwrap();
        SystemState::from_host(&BootcHost::parse(&text).unwrap())
    }

    #[test]
    fn no_sentence_uses_admin_words() {
        let mut all = Vec::new();
        for f in [
            "up-to-date.json",
            "update-available.json",
            "update-staged.json",
            "rollback-queued.json",
            "real-went-back.json",
            "not-booted.json",
            "live-session.json",
        ] {
            let state = fixture(f);
            for checked in [false, true] {
                let m = update_headline(&state, checked);
                all.push(m.title);
                all.push(m.body);
            }
            let g = go_back_message(&state);
            all.push(g.title);
            all.push(g.body);
        }
        let v = Version {
            version: Some("44.1".into()),
            built: None,
            digest: "sha256:aa".into(),
            reference: None,
            architecture: None,
        };
        for m in [
            go_back_confirm(&v, false),
            go_back_confirm(&v, true),
            installing(),
            install_continues(),
        ] {
            all.push(m.title);
            all.push(m.body);
        }
        for f in [
            Failure::Status,
            Failure::Check,
            Failure::Update,
            Failure::GoBack,
            Failure::Restart,
            Failure::Busy,
            Failure::NotAllowed,
            Failure::NoHelper,
            Failure::NotInstalled,
        ] {
            let m = failure(f);
            all.push(m.title);
            all.push(m.body);
        }
        for text in &all {
            let lower = text.to_lowercase();
            for word in JARGON {
                assert!(!lower.contains(word), "`{word}` in: {text}");
            }
        }
    }

    /// Words that advise a restart. A restart cannot add a service that the
    /// system does not have, so the message about a missing service uses none.
    const RESTART_ADVICE: &[&str] = &["restart"];

    #[test]
    fn a_missing_service_offers_no_restart_and_no_other_try() {
        let m = failure(Failure::NotInstalled);
        assert_ne!(m, failure(Failure::NoHelper));
        let text = format!("{} {}", m.title, m.body).to_lowercase();
        for word in RESTART_ADVICE {
            assert!(!text.contains(word), "`{word}` in: {text}");
        }
        // The guard is not empty: other messages do advise a restart.
        let advised = [Failure::NoHelper, Failure::Restart]
            .map(failure)
            .map(|m| format!("{} {}", m.title, m.body).to_lowercase());
        for text in &advised {
            assert!(RESTART_ADVICE.iter().any(|w| text.contains(w)));
        }
        assert!(!Failure::NotInstalled.can_try_again());
        assert!(Failure::NoHelper.can_try_again());
        assert!(Failure::Status.can_try_again());
    }

    #[test]
    fn every_failure_says_something_different() {
        let all = [
            Failure::Status,
            Failure::Check,
            Failure::Update,
            Failure::GoBack,
            Failure::Restart,
            Failure::Busy,
            Failure::NotAllowed,
            Failure::NoHelper,
            Failure::NotInstalled,
        ];
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert_ne!(failure(*a), failure(*b), "{a:?} and {b:?}");
            }
        }
    }

    #[test]
    fn the_headline_follows_the_update_state() {
        let up_to_date = fixture("up-to-date.json");
        let available = fixture("update-available.json");
        let ready = fixture("update-staged.json");
        let headlines = [
            update_headline(&up_to_date, true),
            update_headline(&up_to_date, false),
            update_headline(&available, false),
            update_headline(&ready, false),
            update_headline(&fixture("not-booted.json"), false),
            update_headline(&fixture("live-session.json"), false),
        ];
        for (i, a) in headlines.iter().enumerate() {
            for b in &headlines[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }

    #[test]
    fn up_to_date_needs_a_check() {
        let state = fixture("up-to-date.json");
        assert_ne!(
            update_headline(&state, true),
            update_headline(&state, false)
        );
    }

    /// Words that the headline of a waiting update must use, because the
    /// update only starts after the user restarts.
    const READY_TELLS_TO: &[&str] = &["restart"];

    /// A waiting update is not "none known", and a check does not change it.
    #[test]
    fn a_staged_update_shows_the_same_whether_or_not_checked() {
        let ready = fixture("update-staged.json");
        assert_eq!(
            update_headline(&ready, true),
            update_headline(&ready, false)
        );
        assert_ne!(
            update_headline(&ready, true),
            update_headline(&fixture("up-to-date.json"), true)
        );
        let SystemState::Managed(m) = &ready else {
            panic!("a managed system");
        };
        let UpdateState::Ready(v) = &m.update else {
            panic!("an update that waits for a restart");
        };
        assert!(
            update_headline(&ready, true)
                .body
                .contains(v.version.as_deref().unwrap())
        );
        let text = update_headline(&ready, true).body.to_lowercase();
        for word in READY_TELLS_TO {
            assert!(text.contains(word), "`{word}` missing from: {text}");
        }
    }

    #[test]
    fn going_back_differs_in_each_state() {
        let plain = fixture("up-to-date.json");
        let waiting = fixture("update-staged.json");
        let newer = fixture("real-went-back.json");
        let queued = fixture("rollback-queued.json");
        let messages = [
            go_back_message(&plain),
            go_back_message(&waiting),
            go_back_message(&newer),
            go_back_message(&queued),
        ];
        for (i, a) in messages.iter().enumerate() {
            for b in &messages[i + 1..] {
                assert_ne!(a, b);
            }
        }
        // The waiting update only changes what is said, not which choice is offered.
        assert_eq!(go_back_button(&plain), go_back_button(&waiting));
    }

    /// Words that the question must use, because the choice has a cost that
    /// the page does not show: accounts made after the kept version are gone
    /// after the restart.
    const THE_QUESTION_NAMES: &[&str] = &["accounts"];

    /// Words that no page may use, because a page that names them could
    /// promise that they stay.
    const NO_PAGE_PROMISES: &[&str] = &["accounts", "passwords"];

    #[test]
    fn the_question_names_the_cost_and_no_page_promises_otherwise() {
        let fixtures = [
            "up-to-date.json",
            "update-available.json",
            "update-staged.json",
            "real-went-back.json",
            "rollback-queued.json",
            "not-booted.json",
            "live-session.json",
        ];
        let state = fixture("up-to-date.json");
        let SystemState::Managed(m) = &state else {
            panic!("a managed system");
        };
        let older = go_back_confirm(&m.running, false);
        let newer = go_back_confirm(&m.running, true);
        // Both choices carry the same warning under their own title.
        assert_ne!(older.title, newer.title);
        assert_eq!(older.body, newer.body);
        for word in THE_QUESTION_NAMES {
            for question in [&older, &newer] {
                assert!(
                    question.body.to_lowercase().contains(word),
                    "`{word}` missing from the question"
                );
            }
        }
        for f in fixtures {
            let state = fixture(f);
            for page in [
                go_back_message(&state),
                update_headline(&state, false),
                update_headline(&state, true),
            ] {
                assert_ne!(page.body, older.body);
                let text = format!("{} {}", page.title, page.body).to_lowercase();
                for word in NO_PAGE_PROMISES {
                    assert!(!text.contains(word), "`{word}` on a page ({f}): {text}");
                }
            }
        }
    }

    #[test]
    fn a_commit_gives_way_to_the_build_date() {
        let built = DateTime::parse_from_rfc3339("2026-12-21T19:55:10Z").unwrap();
        let date = plain_date(&built);
        let mut v = Version {
            version: Some("e47f353".into()),
            built: Some(built),
            digest: String::new(),
            reference: None,
            architecture: None,
        };
        assert!(version_label(&v).contains(&date));
        assert!(!version_label(&v).contains("e47f353"));
        assert!(version_title(&v).contains(&date));
        v.version = Some("44.1".into());
        assert!(version_label(&v).contains("44.1"));
        assert!(!version_label(&v).contains(&date));
        assert!(version_title(&v).contains("44.1"));
        // With no date, a commit is better than nothing.
        v.version = Some("e47f353".into());
        v.built = None;
        assert!(version_label(&v).contains("e47f353"));
    }

    #[test]
    fn after_going_back_the_kept_version_is_the_newer_one() {
        let back = fixture("real-went-back.json");
        let before = fixture("up-to-date.json");
        assert_ne!(go_back_message(&back).title, go_back_message(&before).title);
        assert_ne!(go_back_button(&back), go_back_button(&before));
        let SystemState::Managed(m) = &back else {
            panic!("a managed system");
        };
        assert!(m.keeps_newer());
    }
}
