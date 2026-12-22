//! TunaOS System: your version, updates and the way back, in one window.

mod backend;
mod shots;
mod window;

use adw::prelude::*;
use gtk::glib;

fn main() -> glib::ExitCode {
    // `--screenshots DIR [--scenario NAME]` draws each page into DIR and quits.
    // GApplication knows neither flag, so they are taken out first.
    let mut args = std::env::args();
    let program = args.next().unwrap_or_else(|| "tuna-system".into());
    let mut shots_dir = None;
    let mut scenario = shots::Scenario::Happy;
    let mut rest = Vec::new();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--screenshots" => shots_dir = args.next(),
            "--scenario" => {
                let name = args.next().unwrap_or_default();
                match shots::Scenario::parse(&name) {
                    Some(s) => scenario = s,
                    None => {
                        eprintln!("unknown scenario: {name}");
                        return glib::ExitCode::from(2);
                    }
                }
            }
            _ => rest.push(arg),
        }
    }

    let app = adw::Application::builder()
        .application_id(window::APP_ID)
        .build();
    app.connect_startup(|app| {
        let quit = gtk::gio::SimpleAction::new("quit", None);
        let weak = app.downgrade();
        quit.connect_activate(move |_, _| {
            if let Some(app) = weak.upgrade() {
                app.quit();
            }
        });
        app.add_action(&quit);
        for (action, keys) in [
            ("app.quit", &["<Control>q"][..]),
            ("window.close", &["<Control>w"]),
            ("win.check", &["<Control>r", "F5"]),
            ("win.copy-info", &["<Control><Shift>c"]),
            ("win.shortcuts", &["<Control>question"]),
        ] {
            app.set_accels_for_action(action, keys);
        }
        // The same icons on every desktop: the ones in the runtime.
        if let Some(settings) = gtk::Settings::default() {
            settings.set_gtk_icon_theme_name(Some("Adwaita"));
        }
        gtk::Window::set_default_icon_name(window::APP_ID);
    });
    app.connect_activate(move |app| {
        if let Some(win) = app.active_window() {
            win.present();
            return;
        }
        let controller = window::Controller::new(app);
        controller.window.present();
        controller.start();
        if let Some(dir) = &shots_dir {
            shots::run(controller.clone(), dir.into(), scenario);
        }
    });
    let mut argv = vec![program];
    argv.extend(rest);
    app.run_with_args(&argv)
}
