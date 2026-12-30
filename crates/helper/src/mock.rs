//! A scripted system, for the app's tests and screenshots.
//!
//! It runs on the session bus, says yes to every polkit question (unless a
//! test asks for a dismissed install) and plays one
//! story: the system is up to date; a check finds an update; installing it
//! stages it; going back queues the previous version. Nothing here touches
//! the machine. Build it with `--features mock`.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;

use zbus::object_server::SignalEmitter;
use zbus::zvariant::OwnedValue;

use tuna_system_core::dbus::action::UPDATE;

use crate::authority::{Authority, Denied};
use crate::bootc::{Bootc, Output};

pub struct Yes;

#[async_trait]
impl Authority for Yes {
    async fn check(&self, _sender: &str, _action: &str) -> Result<(), Denied> {
        Ok(())
    }
}

/// Like [`Yes`], but the person closes the password dialog for an install,
/// after a moment: time to close the window first.
pub struct DismissInstall;

#[async_trait]
impl Authority for DismissInstall {
    async fn check(&self, _sender: &str, action: &str) -> Result<(), Denied> {
        if action != UPDATE {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
        Err(Denied::Dismissed)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stage {
    Fresh,
    Found,
    Staged,
}

pub struct Story {
    stage: Mutex<(Stage, bool)>,
    /// `true`: the check fails once, the way an offline computer does.
    pub offline: bool,
    /// `true`: reading the initial status fails.
    pub status_failure: bool,
    /// `true`: there is no earlier version.
    pub no_previous: bool,
    /// `true`: bootc is missing.
    pub no_bootc: bool,
    /// `true`: a check finds nothing newer.
    pub up_to_date: bool,
    /// `true`: installing the update fails.
    pub install_failure: bool,
    /// `true`: installing takes a few seconds more, time to close the window.
    pub slow_install: bool,
}

impl Story {
    pub fn new() -> Self {
        Story {
            stage: Mutex::new((Stage::Fresh, false)),
            offline: false,
            status_failure: false,
            no_previous: false,
            no_bootc: false,
            up_to_date: false,
            install_failure: false,
            slow_install: false,
        }
    }

    fn status(&self) -> String {
        let (stage, queued) = *self.stage.lock().unwrap();
        let digest = |c: char| format!("sha256:{}", c.to_string().repeat(64));
        let image = |d: char, v: &str, t: &str| {
            format!(
                r#"{{"image":{{"image":"ghcr.io/tuna-os/bonito:gnome","transport":"registry"}},"version":"{v}","timestamp":"{t}","imageDigest":"{}","architecture":"amd64"}}"#,
                digest(d)
            )
        };
        let entry = |img: String, cached: Option<String>| {
            format!(
                r#"{{"image":{img},"cachedUpdate":{},"incompatible":false,"pinned":false,"store":"ostreeContainer","ostree":{{"checksum":"{}","deploySerial":0,"stateroot":"default"}}}}"#,
                cached.unwrap_or_else(|| "null".into()),
                "1".repeat(64)
            )
        };
        let running = image('a', "44.20261128.0", "2026-11-28T03:12:45Z");
        let newer = image('b', "44.20261129.0", "2026-11-29T03:10:02Z");
        let older = image('9', "44.20261120.0", "2026-11-20T03:11:31Z");
        let booted = entry(running, (stage == Stage::Found).then(|| newer.clone()));
        let staged = if stage == Stage::Staged {
            entry(newer, None)
        } else {
            "null".into()
        };
        let rollback = if self.no_previous {
            "null".into()
        } else {
            entry(older, None)
        };
        format!(
            r#"{{"apiVersion":"org.containers.bootc/v1","kind":"BootcHost","metadata":{{"name":"host"}},"spec":{{"image":{{"image":"ghcr.io/tuna-os/bonito:gnome","transport":"registry"}},"bootOrder":"default"}},"status":{{"staged":{staged},"booted":{booted},"rollback":{rollback},"rollbackQueued":{queued},"readOnly":false,"type":"bootcHost","usrOverlay":null}}}}"#
        )
    }
}

impl Default for Story {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Bootc for Story {
    async fn run(&self, args: &[&str]) -> std::io::Result<Output> {
        if self.no_bootc {
            return Err(std::io::ErrorKind::NotFound.into());
        }
        tokio::time::sleep(Duration::from_millis(700)).await;
        if self.slow_install && args == ["upgrade", "--quiet"] {
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        let ok = |stdout: String| {
            Ok(Output {
                success: true,
                stdout,
                stderr: String::new(),
            })
        };
        match args {
            ["status", ..] if self.status_failure => Ok(Output {
                success: false,
                stdout: String::new(),
                stderr: "unable to read system status".into(),
            }),
            ["status", ..] => ok(self.status()),
            ["upgrade", "--check"] if self.offline => Ok(Output {
                success: false,
                stdout: String::new(),
                stderr: "Error: Fetching manifest: connecting to ghcr.io: dial tcp: lookup ghcr.io: no such host\n".into(),
            }),
            ["upgrade", "--check"] => {
                let mut s = self.stage.lock().unwrap();
                if s.0 == Stage::Fresh && !self.up_to_date {
                    s.0 = Stage::Found;
                }
                ok(String::new())
            }
            ["upgrade", "--quiet"] if self.install_failure => Ok(Output {
                success: false,
                stdout: String::new(),
                stderr: "Error: Pulling: connection reset by peer\n".into(),
            }),
            ["upgrade", "--quiet"] => {
                self.stage.lock().unwrap().0 = Stage::Staged;
                ok(String::new())
            }
            ["rollback"] => {
                let mut s = self.stage.lock().unwrap();
                // Going back drops a staged update; going back twice undoes it.
                s.1 = !s.1;
                if s.0 == Stage::Staged {
                    s.0 = Stage::Found;
                }
                ok(String::new())
            }
            _ => Ok(Output {
                success: false,
                stdout: String::new(),
                stderr: format!("unexpected arguments: {args:?}"),
            }),
        }
    }
}

/// A notification that is on the screen: its title and its action names.
type Notice = (String, Vec<String>);

/// A stand-in for the desktop's notification service. It keeps what the app
/// sends, so that a test can look at it and press its buttons.
#[derive(Default)]
pub struct Notifications {
    shown: BTreeMap<u32, Notice>,
    last_id: u32,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Notifications {
    #[allow(clippy::too_many_arguments)] // The signature is the standard's.
    fn notify(
        &mut self,
        _app_name: String,
        replaces_id: u32,
        _app_icon: String,
        summary: String,
        _body: String,
        actions: Vec<String>,
        _hints: HashMap<String, OwnedValue>,
        _expire_timeout: i32,
    ) -> u32 {
        let id = if replaces_id == 0 {
            self.last_id += 1;
            self.last_id
        } else {
            replaces_id
        };
        // The list holds pairs: a name, then the label of its button.
        let names = actions.into_iter().step_by(2).collect();
        self.shown.insert(id, (summary, names));
        id
    }

    fn close_notification(&mut self, id: u32) {
        self.shown.remove(&id);
    }

    fn get_capabilities(&self) -> Vec<String> {
        vec!["actions".into(), "body".into()]
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        let s = String::from;
        (s("mock"), s("tunaos"), s("0"), s("1.2"))
    }

    #[zbus(signal)]
    async fn action_invoked(
        emitter: &SignalEmitter<'_>,
        id: u32,
        action_key: &str,
    ) -> zbus::Result<()>;

    /// Not in the standard, for tests: what is on the screen now.
    fn test_shown(&self) -> Vec<Notice> {
        self.shown.values().cloned().collect()
    }

    /// Not in the standard, for tests: presses the button with this action.
    async fn test_press(
        &mut self,
        action: String,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<()> {
        let id = self
            .shown
            .iter()
            .find(|(_, (_, names))| names.contains(&action))
            .map(|(id, _)| *id)
            .ok_or_else(|| zbus::fdo::Error::Failed(format!("no button {action}")))?;
        self.shown.remove(&id);
        Self::action_invoked(&emitter, id, &action).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tuna_system_core::dbus::action;
    use tuna_system_core::{GoBack, SystemState, UpdateState};

    async fn state(s: &Story) -> tuna_system_core::Managed {
        let out = s.run(&["status"]).await.unwrap();
        match SystemState::from_host(&tuna_system_core::BootcHost::parse(&out.stdout).unwrap()) {
            SystemState::Managed(m) => *m,
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn the_story_plays_in_order() {
        let s = Story::new();
        assert_eq!(state(&s).await.update, UpdateState::NoneKnown);
        s.run(&["upgrade", "--check"]).await.unwrap();
        assert!(matches!(state(&s).await.update, UpdateState::Available(_)));
        s.run(&["upgrade", "--quiet"]).await.unwrap();
        assert!(matches!(state(&s).await.update, UpdateState::Ready(_)));
        s.run(&["rollback"]).await.unwrap();
        let m = state(&s).await;
        assert!(matches!(m.previous, GoBack::Queued(_)));
        assert!(matches!(m.update, UpdateState::Available(_)));
        s.run(&["rollback"]).await.unwrap();
        assert!(matches!(state(&s).await.previous, GoBack::Available(_)));
    }

    #[tokio::test]
    async fn install_failure_is_scripted_and_leaves_the_update_waiting() {
        let mut s = Story::new();
        s.install_failure = true;
        s.run(&["upgrade", "--check"]).await.unwrap();
        assert!(!s.run(&["upgrade", "--quiet"]).await.unwrap().success);
        assert!(matches!(state(&s).await.update, UpdateState::Available(_)));
    }

    #[tokio::test]
    async fn a_dismissed_prompt_is_scripted_for_the_install_only() {
        let a = DismissInstall;
        assert_eq!(
            a.check(":1.1", action::UPDATE).await,
            Err(Denied::Dismissed)
        );
        for other in [action::READ, action::CHECK, action::GO_BACK] {
            assert_eq!(a.check(":1.1", other).await, Ok(()));
        }
    }

    #[tokio::test]
    async fn status_failure_is_scripted() {
        let mut s = Story::new();
        s.status_failure = true;
        assert!(!s.run(&["status"]).await.unwrap().success);
    }
}
