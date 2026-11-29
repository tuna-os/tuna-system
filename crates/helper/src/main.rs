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
    loop {
        match tokio::time::timeout(IDLE, activity.notified()).await {
            Ok(()) => {}
            Err(_) if engine.current().is_none() => return Ok(()),
            Err(_) => {}
        }
    }
}
