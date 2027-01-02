//! `tuna-system-helper`: runs on the system bus as root, started by D-Bus when
//! the app first calls it, and quits when it has been idle for a while.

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
    loop {
        if tokio::time::timeout(idle, activity.notified())
            .await
            .is_err()
            && engine.is_idle()
        {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use std::sync::Arc;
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

    #[test]
    fn a_call_is_registered_before_the_idle_waiter_is_woken() {
        let engine = Arc::new(Engine::new(
            Box::new(WaitingAuthority {
                entered: Arc::new(tokio::sync::Notify::new()),
                release: Arc::new(tokio::sync::Notify::new()),
            }),
            Box::new(FixedBootc(String::new())),
        ));
        // The idle check that follows a timeout runs at the moment of the wake.
        let idle_at_wake = Arc::new(std::sync::Mutex::new(Vec::new()));
        let service = {
            let engine = engine.clone();
            let idle_at_wake = idle_at_wake.clone();
            System1::with_wake(engine.clone(), move || {
                idle_at_wake.lock().unwrap().push(engine.is_idle())
            })
        };
        assert!(engine.is_idle());

        let call = service.register_call();
        assert_eq!(*idle_at_wake.lock().unwrap(), [false]);
        assert!(!engine.is_idle());

        drop(call);
        assert!(engine.is_idle());
    }
}
