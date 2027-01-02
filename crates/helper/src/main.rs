//! `tuna-system-helper`: runs on the system bus as root, started by D-Bus when
//! the app first calls it, and quits when it has been idle for a while.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use tuna_system_core::dbus::{BUS_NAME, OBJECT_PATH};
use tuna_system_helper::authority::Polkit;
use tuna_system_helper::bootc::System;
use tuna_system_helper::engine::Engine;
use tuna_system_helper::service::System1;

const IDLE: Duration = Duration::from_secs(60);

#[tokio::main]
async fn main() -> zbus::Result<()> {
    let activity = Arc::new(tokio::sync::Notify::new());
    let bus = zbus::connection::Builder::system()?.build().await?;
    let engine = Arc::new(Engine::new(
        Box::new(Polkit::new(bus.clone())),
        Box::new(System::default()),
    ));
    bus.object_server()
        .at(OBJECT_PATH, System1::new(engine.clone(), activity.clone()))
        .await?;
    bus.request_name(BUS_NAME).await?;
    // Quit after a minute with no call and no running operation.
    wait_until_idle(&engine, &activity, IDLE).await;
    Ok(())
}

async fn wait_until_idle(engine: &Engine, activity: &tokio::sync::Notify, idle: Duration) {
    wait_until_quiet(engine, || async {
        tokio::time::timeout(idle, activity.notified())
            .await
            .is_err()
    })
    .await;
}

/// Returns once `quiet` has reported a full idle period with no activity and
/// the engine is idle at the check that follows. `quiet` is the idle timer;
/// a test drives it by hand to place a call between the timeout and the check.
async fn wait_until_quiet<F: Future<Output = bool>>(engine: &Engine, mut quiet: impl FnMut() -> F) {
    loop {
        if quiet().await && engine.is_idle() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use std::pin::Pin;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll, Waker};
    use tuna_system_helper::authority::{Authority, Denied};
    use tuna_system_helper::bootc::{Bootc, Output};
    use tuna_system_helper::engine::Operation;

    struct WaitingAuthority {
        entered: Arc<tokio::sync::Notify>,
        release: Arc<tokio::sync::Notify>,
    }

    #[async_trait]
    impl Authority for WaitingAuthority {
        async fn check(&self, _sender: &str, _action: &str) -> Result<(), Denied> {
            self.entered.notify_one();
            self.release.notified().await;
            Ok(())
        }
    }

    struct FixedBootc(String);

    #[async_trait]
    impl Bootc for FixedBootc {
        async fn run(&self, args: &[&str]) -> std::io::Result<Output> {
            Ok(Output {
                success: true,
                stdout: if args[0] == "status" {
                    self.0.clone()
                } else {
                    String::new()
                },
                stderr: String::new(),
            })
        }
    }

    #[tokio::test]
    async fn idle_shutdown_waits_for_pending_authorization_then_exits() {
        let authority = WaitingAuthority {
            entered: Arc::new(tokio::sync::Notify::new()),
            release: Arc::new(tokio::sync::Notify::new()),
        };
        let entered = authority.entered.clone();
        let release = authority.release.clone();
        let engine = Arc::new(Engine::new(
            Box::new(authority),
            Box::new(FixedBootc(
                include_str!("../../../tests/fixtures/bootc/up-to-date.json").into(),
            )),
        ));
        let call = {
            let engine = engine.clone();
            tokio::spawn(async move { engine.run(":1.5", Operation::Read, &()).await })
        };
        tokio::time::timeout(Duration::from_secs(1), entered.notified())
            .await
            .expect("authorization check should start");

        let activity = tokio::sync::Notify::new();
        activity.notify_one();
        let idle_wait = wait_until_idle(&engine, &activity, Duration::from_millis(5));
        assert!(
            tokio::time::timeout(Duration::from_millis(30), idle_wait)
                .await
                .is_err(),
            "idle shutdown must wait while authorization is pending"
        );

        release.notify_one();
        call.await.unwrap().unwrap();
        activity.notify_one();
        wait_until_idle(&engine, &activity, Duration::from_millis(5)).await;
    }

    struct Allow;

    #[async_trait]
    impl Authority for Allow {
        async fn check(&self, _sender: &str, _action: &str) -> Result<(), Denied> {
            Ok(())
        }
    }

    type Waiter = Pin<Box<dyn Future<Output = ()> + Send>>;

    /// Runs the waiter once. True when it returned, which means it quit.
    fn poll_waiter(slot: &Mutex<Option<Waiter>>) -> bool {
        let mut slot = slot.lock().unwrap();
        let quit = slot.as_mut().is_some_and(|waiter| {
            waiter
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_ready()
        });
        if quit {
            *slot = None;
        }
        quit
    }

    // The idle timeout runs out at the moment a D-Bus call arrives. The
    // service's wake stands in for that moment: it lets the timeout run out
    // and runs the waiter's idle check before `System1::call` goes on. With
    // the wake before the call is counted, the waiter quits here.
    #[tokio::test]
    async fn idle_shutdown_waits_for_a_call_that_arrives_as_the_timeout_expires() {
        let engine = Arc::new(Engine::new(
            Box::new(Allow),
            Box::new(FixedBootc(String::new())),
        ));
        let expired = Arc::new(AtomicBool::new(false));
        let waiter: Arc<Mutex<Option<Waiter>>> = {
            let engine = engine.clone();
            let expired = expired.clone();
            let quiet = move || {
                let expired = expired.clone();
                std::future::poll_fn(move |_| {
                    if expired.swap(false, Ordering::SeqCst) {
                        Poll::Ready(true)
                    } else {
                        Poll::Pending
                    }
                })
            };
            Arc::new(Mutex::new(Some(Box::pin(async move {
                wait_until_quiet(&engine, quiet).await
            }))))
        };
        assert!(!poll_waiter(&waiter), "no period has run out yet");

        let quit_at_wake = Arc::new(AtomicBool::new(false));
        let service = {
            let expired = expired.clone();
            let waiter = waiter.clone();
            let quit_at_wake = quit_at_wake.clone();
            System1::with_wake(engine.clone(), move || {
                expired.store(true, Ordering::SeqCst);
                if poll_waiter(&waiter) {
                    quit_at_wake.store(true, Ordering::SeqCst);
                }
            })
        };

        // A real D-Bus call over a direct connection, into `System1::call`.
        let (server_end, client_end) = tokio::net::UnixStream::pair().unwrap();
        let guid = zbus::Guid::generate();
        let (_server, client) = tokio::try_join!(
            async {
                zbus::connection::Builder::unix_stream(server_end)
                    .server(guid)?
                    .p2p()
                    .serve_at(OBJECT_PATH, service)?
                    .build()
                    .await
            },
            zbus::connection::Builder::unix_stream(client_end)
                .p2p()
                .build(),
        )
        .unwrap();
        // The answer may be an error: a direct connection has no sender name.
        // What matters is that the call went through `System1::call`.
        let _ = client
            .call_method(
                None::<&str>,
                OBJECT_PATH,
                Some("org.tunaos.System1"),
                "GetStatus",
                &(),
            )
            .await;

        assert!(
            !quit_at_wake.load(Ordering::SeqCst),
            "the helper quit while a call was arriving"
        );
        assert!(
            engine.is_idle(),
            "the finished call must not count as active"
        );
        expired.store(true, Ordering::SeqCst);
        assert!(
            poll_waiter(&waiter),
            "the helper quits once the call is over"
        );
    }
}
