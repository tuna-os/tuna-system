//! `tuna-system-mock-helper [--offline] [--status-failure] [--no-previous] [--no-bootc]
//! [--up-to-date] [--install-failure] [--slow-install]
//! [--dismiss-install] [--notifications]`: the helper's interface on the session bus, with a
//! scripted system behind it. `--notifications` also stands in for the
//! notification service of the desktop: use it on a private bus only.

use std::sync::Arc;

use tuna_system_core::dbus::{BUS_NAME, OBJECT_PATH};
use tuna_system_helper::authority::Authority;
use tuna_system_helper::engine::Engine;
use tuna_system_helper::mock::{DismissInstall, Notifications, Story, Yes};
use tuna_system_helper::service::System1;

#[tokio::main]
async fn main() -> zbus::Result<()> {
    let mut story = Story::new();
    let mut notifications = false;
    let mut authority: Box<dyn Authority> = Box::new(Yes);
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--offline" => story.offline = true,
            "--status-failure" => story.status_failure = true,
            "--no-previous" => story.no_previous = true,
            "--no-bootc" => story.no_bootc = true,
            "--up-to-date" => story.up_to_date = true,
            "--install-failure" => story.install_failure = true,
            "--slow-install" => story.slow_install = true,
            "--dismiss-install" => authority = Box::new(DismissInstall),
            "--notifications" => notifications = true,
            other => {
                eprintln!("unknown option {other}");
                std::process::exit(2);
            }
        }
    }
    let engine = Arc::new(Engine::new(authority, Box::new(story)));
    let bus = zbus::connection::Builder::session()?.build().await?;
    bus.object_server()
        .at(
            OBJECT_PATH,
            System1::new(engine, Arc::new(tokio::sync::Notify::new())),
        )
        .await?;
    if notifications {
        bus.object_server()
            .at("/org/freedesktop/Notifications", Notifications::default())
            .await?;
        bus.request_name("org.freedesktop.Notifications").await?;
    }
    bus.request_name(BUS_NAME).await?;
    std::future::pending::<()>().await;
    Ok(())
}
