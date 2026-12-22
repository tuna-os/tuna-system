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
    /// The check finds nothing newer: what most people see most of the time.
    UpToDate,
    /// The check fails because the computer is offline.
    Offline,
    /// The initial status call fails.
    StatusFailure,
    /// A computer without the system service.
    NotInstalled,
    /// A computer with no image tools.
    NotImage,
    /// A new install: nothing to go back to.
    NoPrevious,
}

impl Scenario {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "happy" => Scenario::Happy,
            "up-to-date" => Scenario::UpToDate,
            "offline" => Scenario::Offline,
            "status-failure" => Scenario::StatusFailure,
            "not-installed" => Scenario::NotInstalled,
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
    assert_icons_exist(win.upcast_ref());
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
        until(|| (ctl.has_state() || ctl.has_failure()) && !ctl.is_busy()).await;
        pause(500).await;
        match scenario {
            Scenario::Happy => happy(&ctl, &dir).await,
            Scenario::UpToDate => {
                shoot(&ctl, &dir, "up-to-date-overview");
                ctl.show_page(Page::Updates);
                pause(500).await;
                shoot(&ctl, &dir, "up-to-date-updates");
            }
            Scenario::Offline => {
                ctl.show_page(Page::Updates);
                pause(500).await;
                assert!(has_revealed_banner(ctl.window.upcast_ref()));
                shoot(&ctl, &dir, "offline-updates");
            }
            Scenario::StatusFailure => {
                assert_inactive_stack_banner_is_ignored();
                assert!(has_icon(ctl.window.upcast_ref(), "dialog-error-symbolic"));
                shoot(&ctl, &dir, "status-failure-overview");
                // The other pages say what went wrong and offer another try.
                for (page, button, name) in [
                    (Page::Updates, ctl.update_button(), "status-failure-updates"),
                    (Page::GoBack, ctl.go_back_button(), "status-failure-go-back"),
                ] {
                    ctl.show_page(page);
                    pause(500).await;
                    assert!(has_icon(ctl.window.upcast_ref(), "dialog-error-symbolic"));
                    assert!(button.is_mapped() && button.is_sensitive());
                    shoot(&ctl, &dir, name);
                }
                // Trying again asks again, and says so while it waits.
                ctl.go_back_button().emit_clicked();
                pause(100).await;
                assert!(ctl.is_busy());
                assert!(!has_icon(ctl.window.upcast_ref(), "dialog-error-symbolic"));
                until(|| !ctl.is_busy()).await;
                assert!(ctl.has_failure());
            }
            Scenario::NotInstalled => {
                assert!(ctl.has_failure());
                shoot(&ctl, &dir, "not-installed-overview");
                // Another try cannot help, so no page offers one.
                for (page, button, name) in [
                    (Page::Updates, ctl.update_button(), "not-installed-updates"),
                    (Page::GoBack, ctl.go_back_button(), "not-installed-go-back"),
                ] {
                    ctl.show_page(page);
                    pause(500).await;
                    assert!(has_icon(ctl.window.upcast_ref(), "dialog-error-symbolic"));
                    assert!(!button.is_visible());
                    shoot(&ctl, &dir, name);
                }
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

fn has_revealed_banner(widget: &gtk::Widget) -> bool {
    if let Some(banner) = widget.downcast_ref::<adw::Banner>()
        && banner.is_revealed()
    {
        return true;
    }
    if let Some(stack) = widget.downcast_ref::<gtk::Stack>() {
        return stack
            .visible_child()
            .is_some_and(|child| has_revealed_banner(&child));
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        if has_revealed_banner(&current) {
            return true;
        }
        child = current.next_sibling();
    }
    false
}

fn assert_inactive_stack_banner_is_ignored() {
    let stack = gtk::Stack::new();
    let overview = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let updates = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let banner = adw::Banner::builder().build();
    banner.set_revealed(true);
    updates.append(&banner);
    stack.add_named(&overview, Some("overview"));
    stack.add_named(&updates, Some("updates"));
    stack.set_visible_child_name("overview");
    assert!(!has_revealed_banner(stack.upcast_ref()));
}

/// Every icon on the screen is in the icon theme. A missing one draws as a
/// torn page, and nothing else tells.
fn assert_icons_exist(widget: &gtk::Widget) {
    if !widget.is_mapped() {
        return;
    }
    if let Some(image) = widget.downcast_ref::<gtk::Image>()
        && let Some(name) = image.icon_name()
    {
        let theme = gtk::IconTheme::for_display(&image.display());
        assert!(theme.has_icon(&name), "no such icon: {name}");
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        assert_icons_exist(&current);
        child = current.next_sibling();
    }
}

fn has_icon(widget: &gtk::Widget, icon_name: &str) -> bool {
    if let Some(image) = widget.downcast_ref::<gtk::Image>()
        && image.icon_name().as_deref() == Some(icon_name)
    {
        return true;
    }
    if let Some(stack) = widget.downcast_ref::<gtk::Stack>() {
        return stack
            .visible_child()
            .is_some_and(|child| has_icon(&child, icon_name));
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        if has_icon(&current, icon_name) {
            return true;
        }
        child = current.next_sibling();
    }
    false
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
