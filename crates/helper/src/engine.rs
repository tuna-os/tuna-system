//! What the helper does for one call, with no D-Bus in sight.
//!
//! Order of every call: ask polkit, take the one work slot, run bootc with
//! fixed arguments, check that the answer is a bootc status document.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

use tuna_system_core::bootc::BootcHost;
use tuna_system_core::dbus::action;

use crate::authority::{Authority, Denied};
use crate::bootc::{Bootc, Output};

/// The four things a caller can ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    /// Show the state.
    Read,
    /// Ask the image source whether a newer version exists.
    Check,
    /// Download the newer version. It starts at the next restart.
    Install,
    /// Start the previous version at the next restart.
    GoBack,
}

impl Operation {
    /// The polkit action that guards it.
    pub fn action(self) -> &'static str {
        match self {
            Operation::Read => action::READ,
            Operation::Check => action::CHECK,
            Operation::Install => action::UPDATE,
            Operation::GoBack => action::GO_BACK,
        }
    }

    /// The value of the `Operation` property while it runs.
    pub fn name(self) -> &'static str {
        match self {
            Operation::Read => "read",
            Operation::Check => "check",
            Operation::Install => "install",
            Operation::GoBack => "go-back",
        }
    }

    /// The bootc call that does the work, before the final status read.
    /// Fixed text: nothing from the caller reaches it.
    fn work(self) -> Option<&'static [&'static str]> {
        match self {
            Operation::Read => None,
            Operation::Check => Some(&["upgrade", "--check"]),
            Operation::Install => Some(&["upgrade", "--quiet"]),
            Operation::GoBack => Some(&["rollback"]),
        }
    }
}

/// Why a call failed. Each maps to one D-Bus error name.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("not allowed: {0}")]
    NotAllowed(String),
    #[error("cancelled")]
    Cancelled,
    #[error("another operation is running")]
    Busy,
    #[error("bootc is not installed")]
    NotImage,
    #[error("{0}")]
    Failed(String),
    /// The work succeeded, but the state could not be read afterwards.
    #[error("{0}")]
    StateUnknown(String),
}

/// Told when the running operation changes.
#[async_trait::async_trait]
pub trait Notifier: Send + Sync {
    async fn changed(&self, current: Option<Operation>);
}

#[async_trait::async_trait]
impl Notifier for () {
    async fn changed(&self, _current: Option<Operation>) {}
}

const STATUS: &[&str] = &["status", "--format=json", "--format-version=1"];

pub struct Engine {
    authority: Box<dyn Authority>,
    bootc: Arc<dyn Bootc>,
    current: Arc<Mutex<Option<Operation>>>,
    active_calls: AtomicUsize,
}

impl Engine {
    pub fn new(authority: Box<dyn Authority>, bootc: Box<dyn Bootc>) -> Self {
        Engine {
            authority,
            bootc: Arc::from(bootc),
            current: Arc::new(Mutex::new(None)),
            active_calls: AtomicUsize::new(0),
        }
    }

    /// The operation that runs now, if any.
    pub fn current(&self) -> Option<Operation> {
        *self.current.lock().unwrap()
    }

    /// Whether a call is running, including one still waiting for polkit.
    pub fn has_active_calls(&self) -> bool {
        self.active_calls.load(Ordering::Relaxed) != 0
    }

    /// No operation runs and no call is in flight: the helper may quit.
    pub fn is_idle(&self) -> bool {
        self.current().is_none() && !self.has_active_calls()
    }

    /// Counts a call as running until the returned guard is dropped. The
    /// service takes it before it wakes the idle waiter, so the helper cannot
    /// see itself idle while a call arrives.
    pub fn begin_call(&self) -> InFlight<'_> {
        InFlight::new(&self.active_calls)
    }

    /// Does one call. `notify` hears of it after the work slot is taken and
    /// after it is freed, so the service can announce the running operation.
    pub async fn run(
        &self,
        sender: &str,
        op: Operation,
        notify: &dyn Notifier,
    ) -> Result<String, Error> {
        self.run_registered(self.begin_call(), sender, op, notify)
            .await
    }

    /// Like `run`, for a call already counted by `begin_call`.
    pub async fn run_registered(
        &self,
        call: InFlight<'_>,
        sender: &str,
        op: Operation,
        notify: &dyn Notifier,
    ) -> Result<String, Error> {
        let _call = call;
        // Ask first, without holding the slot: a password dialog can wait long.
        self.authority
            .check(sender, op.action())
            .await
            .map_err(|d| match d {
                Denied::Dismissed => Error::Cancelled,
                Denied::NotAuthorized => Error::NotAllowed("not authorized".into()),
                Denied::Unreachable(why) => Error::NotAllowed(why),
            })?;
        let slot = WorkSlot::take(&self.current, op).ok_or(Error::Busy)?;
        notify.changed(Some(op)).await;
        // The work runs in its own task, which owns the slot. If the caller
        // goes away halfway, bootc is not stopped (it may be writing to the
        // system), so the slot stays taken until the work has ended.
        let bootc = self.bootc.clone();
        let task = tokio::spawn(async move {
            let result = work(&*bootc, op).await;
            drop(slot);
            result
        });
        let result = task
            .await
            .unwrap_or_else(|e| Err(Error::Failed(format!("the work stopped early: {e}"))));
        notify.changed(None).await;
        result
    }
}

async fn work(bootc: &dyn Bootc, op: Operation) -> Result<String, Error> {
    let Some(args) = op.work() else {
        return read_state(bootc).await;
    };
    let out = exec(bootc, args).await?;
    if !out.success {
        return Err(Error::Failed(tail(&out)));
    }
    // The change is made. A failure from here on must not say that it failed.
    read_state(bootc).await.map_err(|e| match e {
        Error::Failed(why) => Error::StateUnknown(why),
        // bootc did the work just now, so this is not a system without it.
        Error::NotImage => Error::StateUnknown(e.to_string()),
        other => other,
    })
}

async fn read_state(bootc: &dyn Bootc) -> Result<String, Error> {
    let out = exec(bootc, STATUS).await?;
    if !out.success {
        return Err(Error::Failed(tail(&out)));
    }
    BootcHost::parse(&out.stdout)
        .map_err(|e| Error::Failed(format!("unexpected answer from the system: {e}")))?;
    Ok(out.stdout)
}

async fn exec(bootc: &dyn Bootc, args: &[&str]) -> Result<Output, Error> {
    bootc.run(args).await.map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            Error::NotImage
        } else {
            Error::Failed(e.to_string())
        }
    })
}

pub struct InFlight<'a>(&'a AtomicUsize);

impl<'a> InFlight<'a> {
    fn new(active_calls: &'a AtomicUsize) -> Self {
        active_calls.fetch_add(1, Ordering::Relaxed);
        InFlight(active_calls)
    }
}

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Holds the one work slot. Dropping it frees the slot, also when the work
/// panics.
struct WorkSlot(Arc<Mutex<Option<Operation>>>);

impl WorkSlot {
    /// `None` when another operation holds the slot.
    fn take(current: &Arc<Mutex<Option<Operation>>>, op: Operation) -> Option<Self> {
        let mut slot = current.lock().unwrap();
        if slot.is_some() {
            return None;
        }
        *slot = Some(op);
        Some(WorkSlot(current.clone()))
    }
}

impl Drop for WorkSlot {
    fn drop(&mut self) {
        *self.0.lock().unwrap() = None;
    }
}

/// The end of the error text, short enough for a dialog.
fn tail(out: &Output) -> String {
    let text = if out.stderr.trim().is_empty() {
        &out.stdout
    } else {
        &out.stderr
    };
    let text = text.trim();
    let start = text.len().saturating_sub(1500);
    let start = (start..=text.len())
        .find(|i| text.is_char_boundary(*i))
        .unwrap_or(text.len());
    text[start..].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use std::sync::{Arc, Mutex as StdMutex};

    struct Fixed(Result<(), Denied>);
    #[async_trait]
    impl Authority for Fixed {
        async fn check(&self, _sender: &str, _action: &str) -> Result<(), Denied> {
            self.0.clone()
        }
    }

    /// Records the arguments and answers from a script.
    struct Script {
        calls: Arc<StdMutex<Vec<Vec<String>>>>,
        fail_on: Option<&'static str>,
        missing: bool,
        io_error: Option<std::io::ErrorKind>,
        status: String,
        status_io_error: Option<std::io::ErrorKind>,
        gate: Option<Arc<tokio::sync::Notify>>,
    }
    #[async_trait]
    impl Bootc for Script {
        async fn run(&self, args: &[&str]) -> std::io::Result<Output> {
            self.calls
                .lock()
                .unwrap()
                .push(args.iter().map(|s| s.to_string()).collect());
            if let Some(kind) = self.io_error {
                return Err(std::io::Error::new(kind, "injected I/O error"));
            }
            if args[0] == "status"
                && let Some(kind) = self.status_io_error
            {
                return Err(kind.into());
            }
            if self.missing {
                return Err(std::io::ErrorKind::NotFound.into());
            }
            if let Some(g) = &self.gate {
                g.notified().await;
            }
            if self.fail_on == Some(args[0]) {
                return Ok(Output {
                    success: false,
                    stdout: String::new(),
                    stderr: "Error: registry unreachable\n".into(),
                });
            }
            Ok(Output {
                success: true,
                stdout: if args[0] == "status" {
                    self.status.clone()
                } else {
                    String::new()
                },
                stderr: String::new(),
            })
        }
    }

    fn status_text() -> String {
        std::fs::read_to_string(format!(
            "{}/../../tests/fixtures/bootc/up-to-date.json",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    }

    fn script() -> (Script, Arc<StdMutex<Vec<Vec<String>>>>) {
        let calls = Arc::new(StdMutex::new(Vec::new()));
        (
            Script {
                calls: calls.clone(),
                fail_on: None,
                missing: false,
                io_error: None,
                status: status_text(),
                status_io_error: None,
                gate: None,
            },
            calls,
        )
    }

    fn engine(auth: Result<(), Denied>, s: Script) -> Engine {
        Engine::new(Box::new(Fixed(auth)), Box::new(s))
    }

    fn args(calls: &Arc<StdMutex<Vec<Vec<String>>>>) -> Vec<String> {
        calls.lock().unwrap().iter().map(|c| c.join(" ")).collect()
    }

    #[tokio::test]
    async fn each_operation_runs_fixed_arguments_then_reads_status() {
        for (op, name, first) in [
            (Operation::Read, "read", None),
            (Operation::Check, "check", Some("upgrade --check")),
            (Operation::Install, "install", Some("upgrade --quiet")),
            (Operation::GoBack, "go-back", Some("rollback")),
        ] {
            let (s, calls) = script();
            let e = engine(Ok(()), s);
            let text = e.run(":1.5", op, &()).await.unwrap();
            assert!(text.contains("org.containers.bootc/v1"));
            assert_eq!(op.name(), name);
            let mut want: Vec<String> = first.iter().map(|s| s.to_string()).collect();
            want.push("status --format=json --format-version=1".into());
            assert_eq!(args(&calls), want, "{op:?}");
        }
    }

    #[tokio::test]
    async fn a_denied_call_never_reaches_bootc() {
        let (s, calls) = script();
        let e = engine(Err(Denied::NotAuthorized), s);
        let err = e.run(":1.5", Operation::GoBack, &()).await.unwrap_err();
        assert!(matches!(err, Error::NotAllowed(_)));
        assert!(args(&calls).is_empty());
    }

    #[tokio::test]
    async fn a_closed_password_dialog_cancels_the_call() {
        let (s, calls) = script();
        let e = engine(Err(Denied::Dismissed), s);
        let err = e.run(":1.5", Operation::Install, &()).await.unwrap_err();
        assert_eq!(err, Error::Cancelled);
        assert!(args(&calls).is_empty());
    }

    #[tokio::test]
    async fn an_unreachable_polkit_refuses() {
        let (s, calls) = script();
        let e = engine(Err(Denied::Unreachable("no bus".into())), s);
        assert!(matches!(
            e.run(":1.5", Operation::Read, &()).await,
            Err(Error::NotAllowed(_))
        ));
        assert!(args(&calls).is_empty());
    }

    #[tokio::test]
    async fn the_action_matches_the_operation() {
        struct Spy(Arc<StdMutex<Vec<String>>>);
        #[async_trait]
        impl Authority for Spy {
            async fn check(&self, _s: &str, action: &str) -> Result<(), Denied> {
                self.0.lock().unwrap().push(action.to_string());
                Ok(())
            }
        }
        let seen = Arc::new(StdMutex::new(Vec::new()));
        let (s, _) = script();
        let e = Engine::new(Box::new(Spy(seen.clone())), Box::new(s));
        for op in [
            Operation::Read,
            Operation::Check,
            Operation::Install,
            Operation::GoBack,
        ] {
            e.run(":1.5", op, &()).await.unwrap();
        }
        assert_eq!(
            *seen.lock().unwrap(),
            [
                "org.tunaos.System1.read",
                "org.tunaos.System1.check-for-update",
                "org.tunaos.System1.install-update",
                "org.tunaos.System1.go-back"
            ]
        );
    }

    #[tokio::test]
    async fn a_failed_command_returns_its_message() {
        let (mut s, _) = script();
        s.fail_on = Some("upgrade");
        let e = engine(Ok(()), s);
        match e.run(":1.5", Operation::Check, &()).await {
            Err(Error::Failed(msg)) => assert!(msg.contains("registry unreachable")),
            other => panic!("{other:?}"),
        }
        assert_eq!(e.current(), None, "the slot is free again");
    }

    #[tokio::test]
    async fn an_unread_state_after_work_is_not_a_failed_change() {
        for op in [Operation::Check, Operation::Install, Operation::GoBack] {
            let (mut failing, _) = script();
            failing.fail_on = Some("status");
            let (mut garbage, _) = script();
            garbage.status = "not json".into();
            let (mut broken, _) = script();
            broken.status_io_error = Some(std::io::ErrorKind::PermissionDenied);
            let (mut gone, _) = script();
            gone.status_io_error = Some(std::io::ErrorKind::NotFound);
            for s in [failing, garbage, broken, gone] {
                let e = engine(Ok(()), s);
                let got = e.run(":1.5", op, &()).await;
                assert!(
                    matches!(got, Err(Error::StateUnknown(_))),
                    "{op:?}: {got:?}"
                );
                assert_eq!(e.current(), None, "the slot is free again");
            }
        }
    }

    #[tokio::test]
    async fn a_failed_change_is_failed() {
        for (op, command) in [
            (Operation::GoBack, "rollback"),
            (Operation::Install, "upgrade"),
        ] {
            let (mut s, calls) = script();
            s.fail_on = Some(command);
            let e = engine(Ok(()), s);
            let got = e.run(":1.5", op, &()).await;
            assert!(matches!(got, Err(Error::Failed(_))), "{op:?}: {got:?}");
            assert_eq!(args(&calls).len(), 1);
        }
    }

    #[tokio::test]
    async fn a_failed_plain_read_is_failed() {
        let (mut s, _) = script();
        s.fail_on = Some("status");
        let e = engine(Ok(()), s);
        assert!(matches!(
            e.run(":1.5", Operation::Read, &()).await,
            Err(Error::Failed(_))
        ));
    }

    #[tokio::test]
    async fn a_status_failure_after_work_returns_its_message() {
        let (mut s, calls) = script();
        s.fail_on = Some("status");
        let e = engine(Ok(()), s);
        assert!(matches!(
            e.run(":1.5", Operation::Check, &()).await,
            Err(Error::StateUnknown(msg)) if msg.contains("registry unreachable")
        ));
        assert_eq!(
            args(&calls),
            ["upgrade --check", "status --format=json --format-version=1"]
        );
    }

    #[tokio::test]
    async fn a_non_not_found_io_error_is_failed() {
        let (mut s, _) = script();
        s.io_error = Some(std::io::ErrorKind::PermissionDenied);
        let e = engine(Ok(()), s);
        assert!(matches!(
            e.run(":1.5", Operation::Read, &()).await,
            Err(Error::Failed(msg)) if msg.contains("injected I/O error")
        ));
    }

    #[tokio::test]
    async fn notifier_hears_when_an_operation_starts_and_finishes() {
        struct RecordingNotifier(Arc<StdMutex<Vec<Option<Operation>>>>);
        #[async_trait]
        impl Notifier for RecordingNotifier {
            async fn changed(&self, current: Option<Operation>) {
                self.0.lock().unwrap().push(current);
            }
        }

        let changes = Arc::new(StdMutex::new(Vec::new()));
        let notifier = RecordingNotifier(changes.clone());
        let (s, _) = script();
        let e = engine(Ok(()), s);
        e.run(":1.5", Operation::Check, &notifier).await.unwrap();

        assert_eq!(*changes.lock().unwrap(), [Some(Operation::Check), None]);
        assert_eq!(e.current(), None);
    }

    #[tokio::test]
    async fn no_bootc_means_not_an_image_system() {
        let (mut s, _) = script();
        s.missing = true;
        let e = engine(Ok(()), s);
        assert_eq!(
            e.run(":1.5", Operation::Read, &()).await,
            Err(Error::NotImage)
        );
    }

    #[tokio::test]
    async fn garbage_from_bootc_is_an_error() {
        let (mut s, _) = script();
        s.status = "not json".into();
        let e = engine(Ok(()), s);
        assert!(matches!(
            e.run(":1.5", Operation::Read, &()).await,
            Err(Error::Failed(_))
        ));
    }

    #[tokio::test]
    async fn one_operation_at_a_time() {
        let (mut s, _) = script();
        let gate = Arc::new(tokio::sync::Notify::new());
        s.gate = Some(gate.clone());
        let e = Arc::new(engine(Ok(()), s));
        let first = {
            let e = e.clone();
            tokio::spawn(async move { e.run(":1.5", Operation::Install, &()).await })
        };
        // Wait until the first call holds the slot.
        tokio::time::timeout(std::time::Duration::from_secs(1), async {
            while e.current().is_none() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the first call should hold the work slot");
        assert_eq!(e.current(), Some(Operation::Install));
        assert_eq!(
            e.run(":1.6", Operation::GoBack, &()).await,
            Err(Error::Busy)
        );
        gate.notify_waiters();
        // Two bootc calls wait on the gate (upgrade, then status).
        while !first.is_finished() {
            gate.notify_waiters();
            tokio::task::yield_now().await;
        }
        first.await.unwrap().unwrap();
        assert_eq!(e.current(), None);
    }

    /// Never answers polkit, like a password dialog nobody closes.
    struct Waiting;
    #[async_trait]
    impl Authority for Waiting {
        async fn check(&self, _sender: &str, _action: &str) -> Result<(), Denied> {
            std::future::pending().await
        }
    }

    #[tokio::test]
    async fn a_dropped_call_frees_the_slot() {
        // Dropped while polkit is asked: nothing runs, no slot is held.
        let (s, calls) = script();
        let e = Engine::new(Box::new(Waiting), Box::new(s));
        {
            let mut call = std::pin::pin!(e.run(":1.5", Operation::Install, &()));
            let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
            assert!(call.as_mut().poll(&mut cx).is_pending());
            assert!(e.has_active_calls());
        }
        assert_eq!(e.current(), None);
        assert!(!e.has_active_calls());
        assert!(args(&calls).is_empty());
    }

    #[tokio::test]
    async fn a_dropped_call_keeps_the_slot_until_the_work_ends() {
        let (mut s, _) = script();
        let gate = Arc::new(tokio::sync::Notify::new());
        s.gate = Some(gate.clone());
        let e = engine(Ok(()), s);
        {
            let mut call = std::pin::pin!(e.run(":1.5", Operation::Install, &()));
            let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
            assert!(call.as_mut().poll(&mut cx).is_pending());
            assert_eq!(e.current(), Some(Operation::Install));
        }
        assert_eq!(e.current(), Some(Operation::Install));
        assert_eq!(
            e.run(":1.6", Operation::GoBack, &()).await,
            Err(Error::Busy)
        );
        // Two bootc calls wait on the gate (upgrade, then status).
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while e.current().is_some() {
                gate.notify_waiters();
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the slot should be freed when the work ends");
        gate.notify_one();
        e.run(":1.6", Operation::Read, &()).await.unwrap();
    }

    /// A directory for one test, removed at the end.
    struct TempDir(std::path::PathBuf);
    impl TempDir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("tuna-helper-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[tokio::test]
    async fn a_second_call_is_busy_while_bootc_still_runs_after_a_dropped_call() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("dropped");
        let log = dir.0.join("log");
        let program = dir.0.join("bootc");
        // `upgrade` and `rollback` run for a while. `status` answers at once.
        std::fs::write(
            &program,
            format!(
                "#!/bin/sh\necho \"$1 $$\" >> '{}'\nif [ \"$1\" = status ]; then cat '{}/../../tests/fixtures/bootc/up-to-date.json'; else sleep 2; fi\n",
                log.display(),
                env!("CARGO_MANIFEST_DIR"),
            ),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();

        let e = Arc::new(Engine::new(
            Box::new(Fixed(Ok(()))),
            Box::new(crate::bootc::System { program }),
        ));
        let first = {
            let e = e.clone();
            tokio::spawn(async move { e.run(":1.5", Operation::Install, &()).await })
        };
        // Wait until the script runs, then drop the call.
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while !std::fs::read_to_string(&log).is_ok_and(|t| t.contains("upgrade")) {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the script should start");
        first.abort();
        let _ = first.await;

        assert_eq!(
            e.run(":1.6", Operation::Install, &()).await,
            Err(Error::Busy)
        );
        assert_eq!(
            e.run(":1.6", Operation::GoBack, &()).await,
            Err(Error::Busy)
        );
        let started = std::fs::read_to_string(&log).unwrap();
        assert_eq!(started.matches("upgrade").count(), 1, "{started}");

        // When the script ends, the slot is free again.
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while e.current().is_some() {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the slot should be freed when the script ends");
        e.run(":1.6", Operation::Read, &()).await.unwrap();
    }

    #[test]
    fn long_errors_are_cut_on_a_character_boundary() {
        let out = Output {
            success: false,
            stdout: String::new(),
            stderr: "é".repeat(2000),
        };
        let t = tail(&out);
        assert!(t.len() <= 1500 + 1);
        assert!(t.chars().all(|c| c == 'é'));
    }

    #[test]
    fn whitespace_only_stderr_uses_stdout_for_the_error() {
        let out = Output {
            success: false,
            stdout: "useful output\n".into(),
            stderr: " \t\n".into(),
        };
        assert_eq!(tail(&out), "useful output");
    }
}
