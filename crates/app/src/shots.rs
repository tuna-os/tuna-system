//! `--screenshots DIR`: plays a story against the test helper and saves a
//! picture of the window at each step. CI runs it under a virtual display and
//! keeps the pictures; the pictures are how we check that the pages look right.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;

use crate::window::{Controller, Page};

#[derive(Clone, Copy)]
pub enum Scenario {
    /// Up to date, then an update is found, installed and a rollback is made.
    Happy,
    /// The check fails because the computer is offline.
    Offline,
    /// A computer with no image tools.
    NotImage,
    /// A new install: nothing to go back to.
    NoPrevious,
}

impl Scenario {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "happy" => Scenario::Happy,
            "offline" => Scenario::Offline,
            "not-image" => Scenario::NotImage,
            "no-previous" => Scenario::NoPrevious,
            _ => return None,
        })
    }
}

async fn pause(ms: u64) {
    glib::timeout_future(Duration::from_millis(ms)).await;
}

/// Waits until `done` is true, up to ten seconds.
async fn until(done: impl Fn() -> bool) -> bool {
    for _ in 0..200 {
        if done() {
            return true;
        }
        pause(50).await;
    }
    false
}

fn shoot(ctl: &Controller, dir: &Path, name: &str) {
    let win = &ctl.window;
    let (w, h) = (win.width() as f64, win.height() as f64);
    let paintable = gtk::WidgetPaintable::new(Some(win));
    let snapshot = gtk::Snapshot::new();
    paintable.snapshot(&snapshot, w, h);
    let Some(node) = snapshot.to_node() else {
        eprintln!("shot {name}: nothing to draw");
        return;
    };
    let Some(renderer) = win.native().and_then(|n| n.renderer()) else {
        eprintln!("shot {name}: no renderer");
        return;
    };
    let texture = renderer.render_texture(node, None);
    let path = dir.join(format!("{name}.png"));
    match texture.save_to_png(&path) {
        Ok(()) => println!("shot {}", path.display()),
        Err(e) => eprintln!("shot {name}: {e}"),
    }
}

pub fn run(ctl: Rc<Controller>, dir: PathBuf, scenario: Scenario) {
    glib::spawn_future_local(async move {
        let _ = std::fs::create_dir_all(&dir);
        // The first look and the automatic check end.
        pause(300).await;
        until(|| ctl.has_state() && !ctl.is_busy()).await;
        pause(500).await;
        match scenario {
            Scenario::Happy => happy(&ctl, &dir).await,
            Scenario::Offline => {
                ctl.show_page(Page::Updates);
                pause(500).await;
                shoot(&ctl, &dir, "offline-updates");
            }
            Scenario::NotImage => {
                shoot(&ctl, &dir, "not-image-overview");
                ctl.show_page(Page::Updates);
                pause(500).await;
                shoot(&ctl, &dir, "not-image-updates");
                ctl.show_page(Page::GoBack);
                pause(500).await;
                shoot(&ctl, &dir, "not-image-go-back");
            }
            Scenario::NoPrevious => {
                ctl.show_page(Page::GoBack);
                pause(500).await;
                shoot(&ctl, &dir, "no-previous-go-back");
            }
        }
        // Quit the application. An open dialog would keep a plain window close
        // from ending the process.
        if let Some(app) = ctl.window.application() {
            app.quit();
        }
    });
    // A story that stalls must not hang the job.
    glib::timeout_add_seconds_local_once(150, || {
        eprintln!("screenshots: the story took too long");
        std::process::exit(3);
    });
}

async fn happy(ctl: &Rc<Controller>, dir: &Path) {
    shoot(ctl, dir, "01-overview-update-found");
    ctl.show_page(Page::Updates);
    pause(500).await;
    shoot(ctl, dir, "02-updates-available");

    // Install: draw while it works, then when it is done.
    ctl.update_button().emit_clicked();
    pause(400).await;
    shoot(ctl, dir, "03-updates-installing");
    until(|| !ctl.is_busy()).await;
    pause(500).await;
    shoot(ctl, dir, "04-updates-restart");

    ctl.show_page(Page::GoBack);
    pause(500).await;
    shoot(ctl, dir, "05-go-back");
    ctl.go_back_button().emit_clicked();
    pause(600).await;
    shoot(ctl, dir, "06-go-back-confirm");
}
