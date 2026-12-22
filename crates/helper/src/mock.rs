//! A scripted system, for the app's tests and screenshots.
//!
//! It runs on the session bus, says yes to every polkit question and plays one
//! story: the system is up to date; a check finds an update; installing it
//! stages it; going back queues the previous version. Nothing here touches
//! the machine. Build it with `--features mock`.

use std::sync::Mutex;

use async_trait::async_trait;

use crate::authority::{Authority, Denied};
use crate::bootc::{Bootc, Output};

pub struct Yes;

#[async_trait]
impl Authority for Yes {
    async fn check(&self, _sender: &str, _action: &str) -> Result<(), Denied> {
        Ok(())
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
        tokio::time::sleep(std::time::Duration::from_millis(700)).await;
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

#[cfg(test)]
mod tests {
    use super::*;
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
    async fn status_failure_is_scripted() {
        let mut s = Story::new();
        s.status_failure = true;
        assert!(!s.run(&["status"]).await.unwrap().success);
    }
}
