//! `tuna-system-mock-helper [--offline] [--status-failure] [--no-previous] [--no-bootc]
//! [--up-to-date]`: the helper's interface on the session bus, with a scripted system behind it.

use std::sync::Arc;

use tuna_system_core::dbus::{BUS_NAME, OBJECT_PATH};
use tuna_system_helper::engine::Engine;
use tuna_system_helper::mock::{Story, Yes};
use tuna_system_helper::service::System1;

#[tokio::main]
async fn main() -> zbus::Result<()> {
    let mut story = Story::new();
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--offline" => story.offline = true,
            "--status-failure" => story.status_failure = true,
            "--no-previous" => story.no_previous = true,
            "--no-bootc" => story.no_bootc = true,
            "--up-to-date" => story.up_to_date = true,
            other => {
                eprintln!("unknown option {other}");
                std::process::exit(2);
            }
        }
    }
    let engine = Arc::new(Engine::new(Box::new(Yes), Box::new(story)));
    let bus = zbus::connection::Builder::session()?.build().await?;
    bus.object_server()
        .at(
            OBJECT_PATH,
            System1::new(engine, Arc::new(tokio::sync::Notify::new())),
        )
        .await?;
    bus.request_name(BUS_NAME).await?;
    std::future::pending::<()>().await;
    Ok(())
}
