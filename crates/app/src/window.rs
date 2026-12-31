//! The window: a sidebar with three pages, and what each page shows.
//!
//! The words come from `tuna_system_core::text`. This file decides layout and
//! which button does what, nothing else.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use tuna_system_core::facts::{self, SecureBoot, Tpm};
use tuna_system_core::sysinfo::SystemInfo;
use tuna_system_core::text::{self, Failure};
use tuna_system_core::{BootcHost, GoBack, OsRelease, SystemState, UpdateState};

use crate::backend::{self, Call, CallError};

pub const APP_ID: &str = "org.tunaos.System";

/// The one notification of the app. A new one replaces it.
const NOTICE_ID: &str = "update";
/// The action of the app behind the Restart button of the notification.
const RESTART_ACTION: &str = "restart";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Overview,
    Updates,
    GoBack,
}

impl Page {
    pub const ALL: [Page; 3] = [Page::Overview, Page::Updates, Page::GoBack];

    pub fn id(self) -> &'static str {
        match self {
            Page::Overview => "overview",
            Page::Updates => "updates",
            Page::GoBack => "go-back",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Page::Overview => "Overview",
            Page::Updates => "Updates",
            Page::GoBack => "Previous Version",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Page::Overview => "computer-symbolic",
            Page::Updates => "software-update-available-symbolic",
            Page::GoBack => "document-open-recent-symbolic",
        }
    }
}

/// What the app is doing for the user right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Busy {
    Loading,
    Checking,
    Installing,
    GoingBack,
}

#[derive(Default)]
struct Model {
    /// `None` until the first answer arrives.
    state: Option<SystemState>,
    /// A check in this session found nothing newer.
    checked: bool,
    busy: Option<Busy>,
    failure: Option<(Failure, String)>,
}

/// How a helper call in [`Controller::run`] ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunOutcome {
    Skipped,
    Finished,
    Cancelled,
}

/// What [`Controller::install`] should do after `run` finishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HiddenInstallAction {
    None,
    NotifyEnded,
    WithdrawAndClose,
}

fn hidden_install_action(
    outcome: RunOutcome,
    window_visible: bool,
    busy: Option<Busy>,
) -> HiddenInstallAction {
    if window_visible {
        return HiddenInstallAction::None;
    }
    match outcome {
        RunOutcome::Skipped => HiddenInstallAction::None,
        RunOutcome::Finished => HiddenInstallAction::NotifyEnded,
        RunOutcome::Cancelled => {
            if busy.is_none() {
                HiddenInstallAction::WithdrawAndClose
            } else {
                HiddenInstallAction::None
            }
        }
    }
}

impl Model {
    fn finish_run(&mut self, call: Call, result: Result<BootcHost, CallError>) -> RunOutcome {
        self.busy = None;
        match result {
            Ok(host) => {
                self.state = Some(SystemState::from_host(&host));
                if matches!(call, Call::CheckForUpdate | Call::InstallUpdate) {
                    self.checked = true;
                }
                RunOutcome::Finished
            }
            // With no state yet there is nothing else to show than why.
            Err(e) if e.cancelled && self.state.is_some() => RunOutcome::Cancelled,
            Err(e) if e.not_image => {
                self.state = Some(SystemState::NotImage);
                RunOutcome::Finished
            }
            Err(e) => {
                // The old state is wrong now, and its buttons could undo the
                // change. Without it the pages offer a fresh read.
                if e.state_unknown {
                    self.state = None;
                }
                self.failure = Some((e.failure, e.detail));
                RunOutcome::Finished
            }
        }
    }
}

struct Facts {
    os: OsRelease,
    kernel: Option<String>,
    desktop: Option<String>,
    secure_boot: SecureBoot,
    tpm: Tpm,
}

impl Facts {
    fn read() -> Self {
        // `TUNA_SYSTEM_ROOT` points the readers at a fake tree, for screenshots.
        let root = std::env::var_os("TUNA_SYSTEM_ROOT").map(std::path::PathBuf::from);
        let root = root.as_deref().unwrap_or(Path::new("/"));
        Facts {
            os: OsRelease::read_host(root),
            kernel: facts::kernel(root),
            desktop: std::env::var("XDG_CURRENT_DESKTOP")
                .ok()
                .filter(|d| !d.is_empty()),
            secure_boot: facts::secure_boot(root),
            tpm: facts::tpm(root),
        }
    }
}

/// The window and everything that it holds.
pub struct Controller {
    pub window: adw::ApplicationWindow,
    toasts: adw::ToastOverlay,
    stack: gtk::Stack,
    sidebar: gtk::ListBox,
    content_title: adw::WindowTitle,
    split: adw::NavigationSplitView,
    content_page: adw::NavigationPage,
    overview: OverviewPage,
    updates: UpdatesPage,
    go_back: GoBackPage,
    banner: adw::Banner,
    model: RefCell<Model>,
    facts: Facts,
}

struct OverviewPage {
    root: gtk::ScrolledWindow,
    headline: adw::ActionRow,
    headline_icon: gtk::Image,
    name: adw::ActionRow,
    version: adw::ActionRow,
    built: adw::ActionRow,
    source: adw::ActionRow,
    fingerprint: adw::ActionRow,
    copy_fingerprint: gtk::Button,
    copy_info: gtk::Button,
}

struct UpdatesPage {
    root: adw::ToolbarView,
    status: adw::StatusPage,
    primary: gtk::Button,
    secondary: gtk::Button,
}

struct GoBackPage {
    root: adw::ToolbarView,
    status: adw::StatusPage,
    primary: gtk::Button,
    secondary: gtk::Button,
}

fn action_row(title: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle_selectable(true)
        .build();
    row.add_css_class("property");
    row
}

/// Escapes text for widgets that read Pango markup (`AdwActionRow` title and
/// subtitle, `AdwStatusPage` description).
fn escape_markup(text: &str) -> glib::GString {
    glib::markup_escape_text(text)
}

fn pill(label: &str, suggested: bool) -> gtk::Button {
    let b = gtk::Button::builder()
        .label(label)
        .halign(gtk::Align::Center)
        .build();
    b.add_css_class("pill");
    if suggested {
        b.add_css_class("suggested-action");
    }
    b
}

fn flat() -> gtk::Button {
    let b = gtk::Button::builder().halign(gtk::Align::Center).build();
    b.add_css_class("flat");
    b
}

/// Puts a spinner where the icon of a status page is.
fn show_spinner(status: &adw::StatusPage) {
    status.set_paintable(Some(&adw::SpinnerPaintable::new(Some(status))));
}

/// Shows an icon there again. The status page keeps the small spinner layout
/// unless the paintable goes first.
fn show_icon(status: &adw::StatusPage, name: &str) {
    status.set_paintable(gtk::gdk::Paintable::NONE);
    status.set_icon_name(Some(name));
}

fn clamp(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let clamp = adw::Clamp::builder()
        .maximum_size(640)
        .margin_top(24)
        .margin_bottom(24)
        .margin_start(12)
        .margin_end(12)
        .child(child)
        .build();
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&clamp)
        .build()
}

impl OverviewPage {
    fn new() -> Self {
        let headline_icon = gtk::Image::from_icon_name("content-loading-symbolic");
        headline_icon.set_pixel_size(32);
        let headline = adw::ActionRow::builder()
            .activatable(true)
            .tooltip_text("Open Updates")
            .build();
        headline.add_prefix(&headline_icon);
        headline.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        let status_group = adw::PreferencesGroup::new();
        status_group.add(&headline);

        let name = action_row("System");
        let version = action_row("Version");
        let built = action_row("Built On");
        let source = action_row("Image");
        let fingerprint = action_row("Image Fingerprint");
        let copy_fingerprint = gtk::Button::builder()
            .icon_name("edit-copy-symbolic")
            .valign(gtk::Align::Center)
            .tooltip_text("Copy Fingerprint")
            .build();
        copy_fingerprint.add_css_class("flat");
        fingerprint.add_suffix(&copy_fingerprint);
        let system_group = adw::PreferencesGroup::builder()
            .title("Your System")
            .build();
        for row in [&name, &version, &built, &source, &fingerprint] {
            system_group.add(row);
        }

        let copy_info = pill("Copy System Information", false);
        copy_info.set_halign(gtk::Align::Start);
        copy_info.set_tooltip_text(Some(
            "Copies facts about your system that you can paste into a request for help. It holds no names or passwords.",
        ));

        let column = gtk::Box::new(gtk::Orientation::Vertical, 24);
        column.append(&status_group);
        column.append(&system_group);
        column.append(&copy_info);
        OverviewPage {
            root: clamp(&column),
            headline,
            headline_icon,
            name,
            version,
            built,
            source,
            fingerprint,
            copy_fingerprint,
            copy_info,
        }
    }
}

impl UpdatesPage {
    fn new() -> Self {
        let primary = pill("Check for Updates", true);
        let secondary = flat();
        let buttons = gtk::Box::new(gtk::Orientation::Vertical, 12);
        buttons.append(&primary);
        buttons.append(&secondary);
        let status = adw::StatusPage::builder()
            .vexpand(true)
            .child(&buttons)
            .build();
        let root = adw::ToolbarView::new();
        root.set_content(Some(&status));
        UpdatesPage {
            root,
            status,
            primary,
            secondary,
        }
    }
}

impl GoBackPage {
    fn new() -> Self {
        let primary = pill("Go Back", false);
        let secondary = flat();
        let buttons = gtk::Box::new(gtk::Orientation::Vertical, 12);
        buttons.append(&primary);
        buttons.append(&secondary);
        let status = adw::StatusPage::builder()
            .vexpand(true)
            .child(&buttons)
            .build();
        let root = adw::ToolbarView::new();
        root.set_content(Some(&status));
        GoBackPage {
            root,
            status,
            primary,
            secondary,
        }
    }
}

impl Controller {
    pub fn new(app: &adw::Application) -> Rc<Self> {
        let overview = OverviewPage::new();
        let updates = UpdatesPage::new();
        let go_back = GoBackPage::new();

        let stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .vexpand(true)
            .build();
        stack.add_named(&overview.root, Some(Page::Overview.id()));
        stack.add_named(&updates.root, Some(Page::Updates.id()));
        stack.add_named(&go_back.root, Some(Page::GoBack.id()));

        // Sidebar
        let sidebar = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::Single)
            .build();
        sidebar.add_css_class("navigation-sidebar");
        for page in Page::ALL {
            let row = adw::ActionRow::builder()
                .title(page.title())
                .activatable(true)
                .build();
            row.add_prefix(&gtk::Image::from_icon_name(page.icon()));
            row.set_widget_name(page.id());
            sidebar.append(&row);
        }
        let menu_button = gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .menu_model(&gio_menu())
            .tooltip_text("Main Menu")
            .primary(true)
            .build();
        let sidebar_header = adw::HeaderBar::new();
        sidebar_header.pack_end(&menu_button);
        let sidebar_view = adw::ToolbarView::new();
        sidebar_view.add_top_bar(&sidebar_header);
        sidebar_view.set_content(Some(&sidebar));
        let sidebar_page = adw::NavigationPage::new(&sidebar_view, "System");

        // Content
        let content_title = adw::WindowTitle::new(Page::Overview.title(), "");
        let content_header = adw::HeaderBar::new();
        content_header.set_title_widget(Some(&content_title));
        let content_view = adw::ToolbarView::new();
        content_view.add_top_bar(&content_header);
        let banner = adw::Banner::builder().button_label("Details").build();
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&banner);
        content.append(&stack);
        content_view.set_content(Some(&content));
        let content_page = adw::NavigationPage::new(&content_view, Page::Overview.title());

        let split = adw::NavigationSplitView::new();
        split.set_sidebar(Some(&sidebar_page));
        split.set_content(Some(&content_page));
        split.set_min_sidebar_width(200.0);
        split.set_max_sidebar_width(260.0);

        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&split));
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("TunaOS System")
            .width_request(360)
            .height_request(400)
            .default_width(900)
            .default_height(640)
            .content(&toasts)
            .build();
        let breakpoint = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            560.0,
            adw::LengthUnit::Sp,
        ));
        breakpoint.add_setter(&split, "collapsed", Some(&true.to_value()));
        window.add_breakpoint(breakpoint);

        let this = Rc::new(Controller {
            window,
            toasts,
            stack,
            sidebar,
            content_title,
            split,
            content_page,
            overview,
            updates,
            go_back,
            banner,
            model: RefCell::new(Model::default()),
            facts: Facts::read(),
        });
        this.connect();
        this.show_page(Page::Overview);
        this.render();
        this
    }

    fn connect(self: &Rc<Self>) {
        let me = self.clone();
        self.sidebar.connect_row_selected(move |_, row| {
            if let Some(row) = row {
                let page = Page::ALL
                    .into_iter()
                    .find(|p| p.id() == row.widget_name())
                    .unwrap_or(Page::Overview);
                me.select(page);
            }
        });

        // The selected row sends no `row-selected`. In a narrow window its page
        // is hidden behind the sidebar, so a tap on it must still open it.
        let me = self.clone();
        self.sidebar.connect_row_activated(move |_, _| {
            me.split.set_show_content(true);
        });

        let me = self.clone();
        self.overview.headline.connect_activated(move |_| {
            me.show_page(if me.going_back() {
                Page::GoBack
            } else {
                Page::Updates
            })
        });

        let me = self.clone();
        self.overview
            .copy_info
            .connect_clicked(move |_| me.copy_system_info());

        let me = self.clone();
        self.overview
            .copy_fingerprint
            .connect_clicked(move |_| me.copy_fingerprint());

        let me = self.clone();
        self.updates
            .primary
            .connect_clicked(move |_| me.on_update_primary());
        let me = self.clone();
        self.updates.secondary.connect_clicked(move |_| {
            if me.cannot_show_state() {
                me.show_details();
            } else {
                me.check();
            }
        });
        let me = self.clone();
        self.banner
            .connect_button_clicked(move |_| me.show_details());

        let me = self.clone();
        self.go_back
            .primary
            .connect_clicked(move |_| me.on_go_back_primary());
        let me = self.clone();
        self.go_back
            .secondary
            .connect_clicked(move |_| me.on_go_back_secondary());

        let action = |name: &str, run: fn(&Rc<Self>)| {
            let action = gtk::gio::SimpleAction::new(name, None);
            let me = self.clone();
            action.connect_activate(move |_, _| run(&me));
            self.window.add_action(&action);
        };
        action("copy-info", |me| me.copy_system_info());
        action("about", |me| me.about());
        action("shortcuts", |me| me.shortcuts());
        action("check", |me| {
            me.show_page(Page::Updates);
            me.check();
        });

        // Closing the window ends the app. During an install, hide the window
        // instead: the app stays to say how the install ended, and opening it
        // again brings this window back.
        let me = self.clone();
        self.window.connect_close_request(move |window| {
            if me.model.borrow().busy != Some(Busy::Installing) {
                return glib::Propagation::Proceed;
            }
            window.set_visible(false);
            me.notify(&text::install_continues(), false);
            glib::Propagation::Stop
        });
        let Some(app) = self.window.application() else {
            return;
        };
        // The window tells it now, so the notification can go.
        self.window.connect_map(glib::clone!(
            #[weak]
            app,
            move |_| app.withdraw_notification(NOTICE_ID)
        ));
        // On the app, not the window: a notification can only name those.
        let action = gio::SimpleAction::new(RESTART_ACTION, None);
        let me = self.clone();
        action.connect_activate(move |_, _| {
            me.show_page(Page::Updates);
            me.window.present();
            if me.update_is_ready() {
                me.confirm_restart();
            }
        });
        app.add_action(&action);
    }

    /// Sends the notification of the app, in place of an earlier one.
    fn notify(&self, message: &text::Message, restart: bool) {
        let Some(app) = self.window.application() else {
            return;
        };
        let notice = gio::Notification::new(&message.title);
        notice.set_body(Some(&message.body));
        if restart {
            notice.add_button("Restart", &format!("app.{RESTART_ACTION}"));
        }
        app.send_notification(Some(NOTICE_ID), &notice);
    }

    /// Says how an install ended while the window was closed.
    fn notify_install_ended(&self) {
        let message = {
            let m = self.model.borrow();
            match (&m.failure, &m.state) {
                (Some((failure, _)), _) => text::failure(*failure),
                (None, Some(state)) => text::update_headline(state, m.checked),
                (None, None) => return,
            }
        };
        self.notify(&message, !self.has_failure() && self.update_is_ready());
    }

    fn update_is_ready(&self) -> bool {
        matches!(
            &self.model.borrow().state,
            Some(SystemState::Managed(m)) if matches!(m.update, UpdateState::Ready(_))
        )
    }

    /// The kept version starts at the next restart.
    fn going_back(&self) -> bool {
        matches!(
            &self.model.borrow().state,
            Some(SystemState::Managed(m)) if matches!(m.previous, GoBack::Queued(_))
        )
    }

    /// Shows a page and keeps the sidebar in step.
    pub fn show_page(&self, page: Page) {
        let index = Page::ALL.iter().position(|p| *p == page).unwrap_or(0) as i32;
        if let Some(row) = self.sidebar.row_at_index(index)
            && !row.is_selected()
        {
            self.sidebar.select_row(Some(&row));
        }
        self.select(page);
    }

    fn select(&self, page: Page) {
        self.stack.set_visible_child_name(page.id());
        self.content_title.set_title(page.title());
        self.content_page.set_title(page.title());
        self.split.set_show_content(true);
    }

    // ---- actions ------------------------------------------------------

    /// First look: show the state at once, then ask the image source.
    pub fn start(self: &Rc<Self>) {
        let me = self.clone();
        glib::spawn_future_local(async move {
            me.run(Busy::Loading, Call::GetStatus).await;
            let managed = matches!(me.model.borrow().state, Some(SystemState::Managed(_)));
            if managed && me.model.borrow().failure.is_none() {
                me.run(Busy::Checking, Call::CheckForUpdate).await;
            }
        });
    }

    pub fn check(self: &Rc<Self>) {
        let me = self.clone();
        glib::spawn_future_local(async move {
            me.run(Busy::Checking, Call::CheckForUpdate).await;
        });
    }

    /// The first look failed, so there is nothing to show but the failure.
    fn cannot_show_state(&self) -> bool {
        let m = self.model.borrow();
        m.state.is_none() && m.failure.is_some()
    }

    fn install(self: &Rc<Self>) {
        let me = self.clone();
        glib::spawn_future_local(async move {
            let outcome = me.run(Busy::Installing, Call::InstallUpdate).await;
            let busy = me.model.borrow().busy;
            match hidden_install_action(outcome, me.window.is_visible(), busy) {
                HiddenInstallAction::None => {}
                HiddenInstallAction::NotifyEnded => me.notify_install_ended(),
                HiddenInstallAction::WithdrawAndClose => {
                    if let Some(app) = me.window.application() {
                        app.withdraw_notification(NOTICE_ID);
                    }
                    me.window.close();
                }
            }
        });
    }

    fn do_go_back(self: &Rc<Self>) {
        let me = self.clone();
        glib::spawn_future_local(async move {
            me.run(Busy::GoingBack, Call::GoBack).await;
        });
    }

    /// Makes one helper call and shows the result. Used by every button.
    async fn run(self: &Rc<Self>, busy: Busy, call: Call) -> RunOutcome {
        if self.model.borrow().busy.is_some() {
            return RunOutcome::Skipped;
        }
        {
            let mut m = self.model.borrow_mut();
            m.busy = Some(busy);
            m.failure = None;
        }
        self.render();
        let result = backend::call(call).await.and_then(|text| {
            BootcHost::parse(&text).map_err(|e| CallError {
                failure: Failure::Status,
                detail: e.to_string(),
                not_image: false,
                cancelled: false,
                state_unknown: false,
            })
        });
        let outcome = self.model.borrow_mut().finish_run(call, result);
        self.render();
        outcome
    }

    fn on_update_primary(self: &Rc<Self>) {
        let state = self.model.borrow().state.clone();
        match state {
            Some(SystemState::Managed(m)) => match m.update {
                UpdateState::Ready(_) => self.confirm_restart(),
                UpdateState::Available(_) => self.install(),
                UpdateState::NoneKnown => self.check(),
            },
            _ => self.start(),
        }
    }

    fn on_go_back_primary(self: &Rc<Self>) {
        if self.cannot_show_state() {
            self.start();
            return;
        }
        let state = self.model.borrow().state.clone();
        if let Some(SystemState::Managed(m)) = state {
            let newer = m.keeps_newer();
            match m.previous {
                GoBack::Available(v) => self.confirm_go_back(v, newer),
                GoBack::Queued(_) => self.confirm_restart(),
                GoBack::Unavailable => {}
            }
        }
    }

    /// "Undo" while going back is queued: asking again flips it back.
    fn on_go_back_secondary(self: &Rc<Self>) {
        if self.cannot_show_state() {
            self.show_details();
            return;
        }
        if self.going_back() {
            self.do_go_back();
        }
    }

    fn confirm_go_back(self: &Rc<Self>, kept: tuna_system_core::Version, newer: bool) {
        let m = text::go_back_confirm(&kept, newer);
        let dialog = adw::AlertDialog::new(Some(&m.title), Some(&m.body));
        dialog.add_responses(&[
            ("cancel", "Cancel"),
            ("go-back", if newer { "Use" } else { "Go Back" }),
        ]);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let me = self.clone();
        dialog.choose(
            Some(&self.window),
            gtk::gio::Cancellable::NONE,
            move |response| {
                if response == "go-back" {
                    me.do_go_back();
                }
            },
        );
    }

    fn confirm_restart(self: &Rc<Self>) {
        let dialog = adw::AlertDialog::new(
            Some("Restart Now?"),
            Some(
                "Save your work and close your documents first. Your computer restarts and finishes the change.",
            ),
        );
        dialog.add_responses(&[("later", "Not Now"), ("restart", "Restart")]);
        dialog.set_response_appearance("restart", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("later"));
        dialog.set_close_response("later");
        let me = self.clone();
        dialog.choose(
            Some(&self.window),
            gtk::gio::Cancellable::NONE,
            move |response| {
                if response == "restart" {
                    let me = me.clone();
                    glib::spawn_future_local(async move {
                        if let Err(detail) = backend::restart().await {
                            me.model.borrow_mut().failure = Some((Failure::Restart, detail));
                            me.render();
                        }
                    });
                }
            },
        );
    }

    fn show_details(&self) {
        let Some((failure, detail)) = self.model.borrow().failure.clone() else {
            return;
        };
        let m = text::failure(failure);
        let dialog = adw::AlertDialog::new(Some(&m.title), Some(&m.body));
        let label = gtk::Label::builder()
            .label(&detail)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .xalign(0.0)
            .css_classes(["monospace", "caption"])
            .build();
        dialog.set_extra_child(Some(&label));
        dialog.add_responses(&[("close", "Close"), ("copy", "Copy")]);
        dialog.set_close_response("close");
        let clipboard = self.window.clipboard();
        dialog.choose(
            Some(&self.window),
            gtk::gio::Cancellable::NONE,
            move |response| {
                if response == "copy" {
                    clipboard.set_text(&detail);
                }
            },
        );
    }

    fn system_info_text(&self) -> String {
        let m = self.model.borrow();
        SystemInfo {
            app_version: env!("CARGO_PKG_VERSION"),
            os: &self.facts.os,
            state: m.state.as_ref(),
            kernel: self.facts.kernel.as_deref(),
            desktop: self.facts.desktop.as_deref(),
            secure_boot: self.facts.secure_boot,
            tpm: self.facts.tpm,
        }
        .to_text()
    }

    fn copy_system_info(&self) {
        self.window.clipboard().set_text(&self.system_info_text());
        self.toasts.add_toast(adw::Toast::new(
            "Copied. Paste it into your request for help.",
        ));
    }

    fn copy_fingerprint(&self) {
        let digest = match &self.model.borrow().state {
            Some(SystemState::Managed(m)) => m.running.digest.clone(),
            _ => return,
        };
        self.window.clipboard().set_text(&digest);
        self.toasts
            .add_toast(adw::Toast::new("Copied the fingerprint."));
    }

    fn about(&self) {
        let dialog = adw::AboutDialog::builder()
            .application_name("TunaOS System")
            .application_icon(APP_ID)
            .version(env!("CARGO_PKG_VERSION"))
            .comments("Your version, updates and the way back, in one window.")
            .developer_name("TunaOS")
            .copyright("© 2026 The TunaOS team")
            .license_type(gtk::License::Apache20)
            .website("https://github.com/tuna-os/tuna-system")
            .issue_url("https://github.com/tuna-os/tuna-system/issues")
            .debug_info(self.system_info_text())
            .debug_info_filename("tunaos-system-information.txt")
            .build();
        dialog.present(Some(&self.window));
    }

    fn shortcuts(&self) {
        let section = adw::ShortcutsSection::new(None);
        for (title, accelerator) in [
            ("Check for Updates", "<Control>r"),
            ("Copy System Information", "<Control><Shift>c"),
            ("Keyboard Shortcuts", "<Control>question"),
            ("Close Window", "<Control>w"),
            ("Quit", "<Control>q"),
        ] {
            section.add(adw::ShortcutsItem::new(title, accelerator));
        }
        let dialog = adw::ShortcutsDialog::new();
        dialog.add(section);
        dialog.present(Some(&self.window));
    }

    // ---- drawing --------------------------------------------------------

    /// Draws every page from the model.
    pub fn render(&self) {
        let m = self.model.borrow();
        // With no state the pages themselves show the failure, and the way to
        // try again. The banner is for a failure on top of a known state.
        match &m.failure {
            Some((failure, _)) if m.state.is_some() => {
                self.banner.set_title(&text::failure(*failure).title);
                self.banner.set_revealed(true);
            }
            _ => self.banner.set_revealed(false),
        }
        sync_check_action(&self.window, &m);
        self.render_overview(&m);
        self.render_updates(&m);
        self.render_go_back(&m);
    }

    fn render_overview(&self, m: &Model) {
        render_overview_to(m, &self.facts.os, &self.overview);
    }

    fn render_updates(&self, m: &Model) {
        render_updates_to(
            m,
            &(
                &self.updates.status,
                &self.updates.primary,
                &self.updates.secondary,
            ),
        );
    }

    fn render_go_back(&self, m: &Model) {
        render_go_back_to(
            m,
            &(
                &self.go_back.status,
                &self.go_back.primary,
                &self.go_back.secondary,
            ),
        );
    }

    // ---- support for screenshots and tests -----------------------------

    pub fn is_busy(&self) -> bool {
        self.model.borrow().busy.is_some()
    }

    pub fn has_state(&self) -> bool {
        self.model.borrow().state.is_some()
    }

    pub fn has_failure(&self) -> bool {
        self.model.borrow().failure.is_some()
    }

    pub fn update_button(&self) -> gtk::Button {
        self.updates.primary.clone()
    }

    pub fn headline(&self) -> adw::ActionRow {
        self.overview.headline.clone()
    }

    /// Going back without the question. Only a story calls it.
    pub fn go_back_unasked(self: &Rc<Self>) {
        self.do_go_back();
    }

    pub fn go_back_button(&self) -> gtk::Button {
        self.go_back.primary.clone()
    }
}

/// Ctrl+R, F5 and the menu entry run a check only where the Updates page offers
/// one: on a managed image, with nothing else running, and no update waiting
/// for the restart.
fn sync_check_action(actions: &impl IsA<gio::ActionMap>, m: &Model) {
    let enabled = m.busy.is_none()
        && matches!(
            &m.state,
            Some(SystemState::Managed(mg)) if !matches!(mg.update, UpdateState::Ready(_))
        );
    if let Some(action) = actions
        .lookup_action("check")
        .and_downcast::<gio::SimpleAction>()
    {
        action.set_enabled(enabled);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum OverviewRow {
    Name,
    Version,
    Built,
    Source,
    Fingerprint,
}

trait OverviewView {
    fn set_headline_tooltip(&self, text: &str);
    fn set_headline_icon(&self, icon: &str, color: Option<&str>);
    fn set_headline_text(&self, title: &str, subtitle: &str);
    fn set_row(&self, row: OverviewRow, value: Option<&str>);
    fn set_copy_info_sensitive(&self, sensitive: bool);
}

impl OverviewView for OverviewPage {
    fn set_headline_tooltip(&self, text: &str) {
        self.headline.set_tooltip_text(Some(text));
    }

    fn set_headline_icon(&self, icon: &str, color: Option<&str>) {
        self.headline_icon.set_icon_name(Some(icon));
        for class in ["success", "error", "accent"] {
            self.headline_icon.remove_css_class(class);
        }
        if let Some(class) = color {
            self.headline_icon.add_css_class(class);
        }
    }

    fn set_headline_text(&self, title: &str, subtitle: &str) {
        self.headline.set_title(title);
        self.headline.set_subtitle(subtitle);
    }

    fn set_row(&self, row: OverviewRow, value: Option<&str>) {
        let target = match row {
            OverviewRow::Name => &self.name,
            OverviewRow::Version => &self.version,
            OverviewRow::Built => &self.built,
            OverviewRow::Source => &self.source,
            OverviewRow::Fingerprint => &self.fingerprint,
        };
        target.set_visible(value.is_some());
        if let Some(v) = value {
            target.set_subtitle(v);
        }
    }

    fn set_copy_info_sensitive(&self, sensitive: bool) {
        self.copy_info.set_sensitive(sensitive);
    }
}

trait StatusView {
    fn show_spinner(&self);
    fn show_icon(&self, name: &str);
    fn set_title(&self, title: &str);
    fn set_description(&self, description: Option<&str>);
    fn set_primary(&self, visible: bool, label: Option<&str>, suggested: Option<bool>);
    fn set_secondary(&self, visible: bool, label: Option<&str>);
    fn set_sensitive(&self, primary: bool, secondary: Option<bool>);
}

impl StatusView for (&adw::StatusPage, &gtk::Button, &gtk::Button) {
    fn show_spinner(&self) {
        show_spinner(self.0);
    }

    fn show_icon(&self, name: &str) {
        show_icon(self.0, name);
    }

    fn set_title(&self, title: &str) {
        self.0.set_title(title);
    }

    fn set_description(&self, description: Option<&str>) {
        self.0.set_description(description);
    }

    fn set_primary(&self, visible: bool, label: Option<&str>, suggested: Option<bool>) {
        self.1.set_visible(visible);
        if let Some(label) = label {
            self.1.set_label(label);
        }
        match suggested {
            Some(true) => self.1.add_css_class("suggested-action"),
            Some(false) => self.1.remove_css_class("suggested-action"),
            None => {}
        }
    }

    fn set_secondary(&self, visible: bool, label: Option<&str>) {
        self.2.set_visible(visible);
        if let Some(label) = label {
            self.2.set_label(label);
        }
    }

    fn set_sensitive(&self, primary: bool, secondary: Option<bool>) {
        self.1.set_sensitive(primary);
        if let Some(s) = secondary {
            self.2.set_sensitive(s);
        }
    }
}

fn set_overview_row(view: &impl OverviewView, row: OverviewRow, value: Option<&str>) {
    let escaped = value.map(escape_markup);
    view.set_row(row, escaped.as_deref());
}

fn set_status_description(view: &impl StatusView, text: Option<&str>) {
    let escaped = text.map(escape_markup);
    view.set_description(escaped.as_deref());
}

fn render_overview_to(m: &Model, os: &OsRelease, view: &impl OverviewView) {
    let os_name = os.display_name().unwrap_or("This computer");
    let going_back = matches!(
        &m.state,
        Some(SystemState::Managed(mg)) if matches!(mg.previous, GoBack::Queued(_))
    );
    view.set_headline_tooltip(if going_back {
        "Open Previous Version"
    } else {
        "Open Updates"
    });
    let (icon, title, body) = match (&m.state, m.busy) {
        (None, _) if let Some((failure, _)) = &m.failure => {
            let msg = text::failure(*failure);
            ("dialog-error-symbolic", msg.title, msg.body)
        }
        (None, _) => (
            "content-loading-symbolic",
            "Looking at your system…".to_string(),
            String::new(),
        ),
        (Some(_), Some(Busy::Checking)) => (
            "content-loading-symbolic",
            "Checking for updates…".to_string(),
            String::new(),
        ),
        (Some(_), Some(Busy::Installing)) => {
            let msg = text::installing();
            ("content-loading-symbolic", msg.title, msg.body)
        }
        // What the next restart does matters more than what a check found.
        (Some(state), _) if going_back => {
            let msg = text::go_back_message(state);
            ("document-open-recent-symbolic", msg.title, msg.body)
        }
        (Some(state), _) => {
            let msg = text::update_headline(state, m.checked);
            let icon = match state {
                SystemState::Managed(mg) => match mg.update {
                    UpdateState::Ready(_) => "software-update-urgent-symbolic",
                    UpdateState::Available(_) => "software-update-available-symbolic",
                    UpdateState::NoneKnown if m.checked => "object-select-symbolic",
                    UpdateState::NoneKnown => "software-update-available-symbolic",
                },
                _ => "dialog-information-symbolic",
            };
            (icon, msg.title, msg.body)
        }
    };
    let color = match icon {
        "object-select-symbolic" => Some("success"),
        "dialog-error-symbolic" => Some("error"),
        "software-update-urgent-symbolic"
        | "software-update-available-symbolic"
        | "document-open-recent-symbolic" => Some("accent"),
        _ => None,
    };
    view.set_headline_icon(icon, color);
    view.set_headline_text(&escape_markup(&title), &escape_markup(&body));

    set_overview_row(view, OverviewRow::Name, Some(os_name));
    let mut version = os.display_version().map(str::to_owned);
    let mut built = None;
    let mut source = None;
    let mut fingerprint = None;
    if let Some(SystemState::Managed(mg)) = &m.state {
        if let Some(v) = &mg.running.version {
            version = Some(v.clone());
        }
        built = mg.running.built.as_ref().map(text::plain_date);
        source = mg.running.reference.clone();
        if !mg.running.digest.is_empty() {
            fingerprint = Some(format!("sha256:{}…", mg.running.short_digest()));
        }
    }
    set_overview_row(view, OverviewRow::Version, version.as_deref());
    set_overview_row(view, OverviewRow::Built, built.as_deref());
    set_overview_row(view, OverviewRow::Source, source.as_deref());
    set_overview_row(view, OverviewRow::Fingerprint, fingerprint.as_deref());
    view.set_copy_info_sensitive(m.state.is_some() || m.failure.is_some());
}

fn render_updates_to(m: &Model, view: &impl StatusView) {
    let working = match m.busy {
        Some(Busy::Checking) => Some(("Checking for updates…".to_string(), None)),
        Some(Busy::Installing) => {
            let msg = text::installing();
            Some((msg.title, Some(msg.body)))
        }
        Some(Busy::GoingBack) => Some(("Getting ready to go back…".to_string(), None)),
        _ => None,
    };
    if let Some((title, body)) = working {
        view.show_spinner();
        view.set_title(&title);
        set_status_description(view, body.as_deref());
        view.set_primary(false, None, None);
        view.set_secondary(false, None);
        return;
    }

    view.set_sensitive(true, None);
    let Some(state) = &m.state else {
        draw_no_state_to(m, view);
        return;
    };
    let msg = text::update_headline(state, m.checked);
    view.set_title(&msg.title);
    set_status_description(view, Some(&msg.body));
    view.set_secondary(false, None);
    match state {
        SystemState::Managed(mg) => match &mg.update {
            UpdateState::Ready(_) => {
                view.show_icon("software-update-urgent-symbolic");
                view.set_primary(true, Some("Restart Now…"), None);
            }
            UpdateState::Available(_) => {
                view.show_icon("software-update-available-symbolic");
                view.set_primary(true, Some("Download and Install"), None);
                view.set_secondary(true, Some("Check Again"));
            }
            UpdateState::NoneKnown => {
                view.show_icon(if m.checked {
                    "object-select-symbolic"
                } else {
                    "software-update-available-symbolic"
                });
                view.set_primary(
                    true,
                    Some(if m.checked {
                        "Check Again"
                    } else {
                        "Check for Updates"
                    }),
                    None,
                );
            }
        },
        _ => {
            view.show_icon("dialog-information-symbolic");
            view.set_primary(false, None, None);
        }
    }
}

fn render_go_back_to(m: &Model, view: &impl StatusView) {
    let Some(state) = &m.state else {
        view.set_sensitive(true, Some(true));
        draw_no_state_to(m, view);
        return;
    };
    let msg = text::go_back_message(state);
    view.set_title(&msg.title);
    set_status_description(view, Some(&msg.body));
    view.show_icon("document-open-recent-symbolic");
    view.set_primary(false, None, None);
    view.set_secondary(false, None);
    if let SystemState::Managed(mg) = state {
        match &mg.previous {
            GoBack::Available(_) => {
                let label = format!("{}…", text::go_back_button(state));
                view.set_primary(true, Some(&label), Some(false));
            }
            GoBack::Queued(_) => {
                view.set_primary(true, Some("Restart Now…"), Some(true));
                view.set_secondary(true, Some("Undo"));
            }
            GoBack::Unavailable => {}
        }
    }
    let idle = m.busy.is_none();
    view.set_sensitive(idle, Some(idle));
}

/// A page before the first answer: still looking, or the reason that there is
/// no answer, with a button to try again when that can help.
fn draw_no_state_to(m: &Model, view: &impl StatusView) {
    let failed = m.failure.as_ref().filter(|_| m.busy.is_none());
    view.set_primary(
        failed.is_some_and(|(failure, _)| failure.can_try_again()),
        None,
        None,
    );
    view.set_secondary(failed.is_some(), None);
    match failed {
        Some((failure, _)) => {
            let msg = text::failure(*failure);
            view.show_icon("dialog-error-symbolic");
            view.set_title(&msg.title);
            set_status_description(view, Some(&msg.body));
            view.set_primary(failure.can_try_again(), Some("Try Again"), Some(true));
            view.set_secondary(true, Some("Details"));
        }
        None => {
            view.show_spinner();
            view.set_title("Looking at your system…");
            set_status_description(view, None);
        }
    }
}

fn gio_menu() -> gtk::gio::Menu {
    let menu = gtk::gio::Menu::new();
    let system = gtk::gio::Menu::new();
    system.append(Some("_Check for Updates"), Some("win.check"));
    system.append(Some("Copy _System Information"), Some("win.copy-info"));
    menu.append_section(None, &system);
    let app = gtk::gio::Menu::new();
    app.append(Some("_Keyboard Shortcuts"), Some("win.shortcuts"));
    app.append(Some("_About TunaOS System"), Some("win.about"));
    menu.append_section(None, &app);
    menu
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use tuna_system_core::{Managed, Version};

    fn available_host() -> BootcHost {
        let path = format!(
            "{}/../../tests/fixtures/bootc/update-available.json",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(&path).unwrap();
        BootcHost::parse(&text).unwrap()
    }

    #[test]
    fn cancelled_install_reports_cancelled_without_recording_failure() {
        let host = available_host();
        let mut model = Model {
            state: Some(SystemState::from_host(&host)),
            checked: true,
            busy: Some(Busy::Installing),
            failure: None,
        };
        let err = CallError {
            failure: Failure::NotAllowed,
            detail: "cancelled".into(),
            not_image: false,
            cancelled: true,
            state_unknown: false,
        };
        let outcome = model.finish_run(Call::InstallUpdate, Err(err));
        assert_eq!(outcome, RunOutcome::Cancelled);
        assert!(model.busy.is_none());
        assert!(model.failure.is_none());
    }

    #[test]
    fn completed_and_failed_installs_report_finished() {
        let host = available_host();
        let mut ok_model = Model {
            state: Some(SystemState::from_host(&host)),
            checked: false,
            busy: Some(Busy::Installing),
            failure: None,
        };
        assert_eq!(
            ok_model.finish_run(Call::InstallUpdate, Ok(host.clone())),
            RunOutcome::Finished
        );
        assert!(ok_model.checked);
        assert!(ok_model.failure.is_none());

        let mut fail_model = Model {
            state: Some(SystemState::from_host(&host)),
            checked: true,
            busy: Some(Busy::Installing),
            failure: None,
        };
        let err = CallError {
            failure: Failure::Update,
            detail: "connection reset".into(),
            not_image: false,
            cancelled: false,
            state_unknown: false,
        };
        assert_eq!(
            fail_model.finish_run(Call::InstallUpdate, Err(err)),
            RunOutcome::Finished
        );
        assert_eq!(
            fail_model.failure,
            Some((Failure::Update, "connection reset".into()))
        );
    }

    #[test]
    fn an_unread_state_after_a_change_leaves_no_stale_state() {
        let host = available_host();
        for call in [Call::InstallUpdate, Call::GoBack] {
            let mut model = Model {
                state: Some(SystemState::from_host(&host)),
                checked: true,
                busy: Some(Busy::GoingBack),
                failure: None,
            };
            let err = CallError {
                failure: Failure::Status,
                detail: "no status".into(),
                not_image: false,
                cancelled: false,
                state_unknown: true,
            };
            assert_eq!(model.finish_run(call, Err(err)), RunOutcome::Finished);
            assert!(model.state.is_none(), "{call:?}");
            assert!(model.busy.is_none());
            assert_eq!(model.failure, Some((Failure::Status, "no status".into())));
        }
    }

    #[test]
    fn hidden_install_decision_withdraws_and_closes_only_when_cancelled_and_idle() {
        assert_eq!(
            hidden_install_action(RunOutcome::Cancelled, false, None),
            HiddenInstallAction::WithdrawAndClose
        );
        assert_eq!(
            hidden_install_action(RunOutcome::Cancelled, false, Some(Busy::Checking)),
            HiddenInstallAction::None
        );
        assert_eq!(
            hidden_install_action(RunOutcome::Cancelled, true, None),
            HiddenInstallAction::None
        );
        assert_eq!(
            hidden_install_action(RunOutcome::Finished, false, None),
            HiddenInstallAction::NotifyEnded
        );
        assert_eq!(
            hidden_install_action(RunOutcome::Finished, true, None),
            HiddenInstallAction::None
        );
        assert_eq!(
            hidden_install_action(RunOutcome::Skipped, false, Some(Busy::Installing)),
            HiddenInstallAction::None
        );
    }

    fn version(text: &str) -> Version {
        Version {
            version: Some(text.to_string()),
            built: None,
            digest: String::new(),
            reference: None,
            architecture: None,
        }
    }

    fn managed_with_running(
        running: Version,
        update: UpdateState,
        previous: GoBack,
    ) -> SystemState {
        SystemState::Managed(Box::new(Managed {
            running,
            update,
            previous,
            has_local_changes: false,
        }))
    }

    fn assert_markup_unescapes_to(markup: &str, expected_text: &str, context: &str) {
        let (_, shown, _) = gtk::pango::parse_markup(markup, '\0')
            .unwrap_or_else(|e| panic!("{context}: invalid Pango markup {markup:?}: {e}"));
        assert_eq!(shown, expected_text, "{context}");
    }

    #[derive(Default)]
    struct RecordingOverview {
        headline_title: RefCell<String>,
        headline_subtitle: RefCell<String>,
        rows: RefCell<HashMap<OverviewRow, Option<String>>>,
    }

    impl OverviewView for RecordingOverview {
        fn set_headline_tooltip(&self, _text: &str) {}
        fn set_headline_icon(&self, _icon: &str, _color: Option<&str>) {}
        fn set_headline_text(&self, title: &str, subtitle: &str) {
            *self.headline_title.borrow_mut() = title.to_string();
            *self.headline_subtitle.borrow_mut() = subtitle.to_string();
        }
        fn set_row(&self, row: OverviewRow, value: Option<&str>) {
            self.rows
                .borrow_mut()
                .insert(row, value.map(str::to_string));
        }
        fn set_copy_info_sensitive(&self, _sensitive: bool) {}
    }

    #[derive(Default)]
    struct RecordingStatus {
        title: RefCell<String>,
        description: RefCell<Option<String>>,
    }

    impl StatusView for RecordingStatus {
        fn show_spinner(&self) {}
        fn show_icon(&self, _name: &str) {}
        fn set_title(&self, title: &str) {
            *self.title.borrow_mut() = title.to_string();
        }
        fn set_description(&self, description: Option<&str>) {
            *self.description.borrow_mut() = description.map(str::to_string);
        }
        fn set_primary(&self, _visible: bool, _label: Option<&str>, _suggested: Option<bool>) {}
        fn set_secondary(&self, _visible: bool, _label: Option<&str>) {}
        fn set_sensitive(&self, _primary: bool, _secondary: Option<bool>) {}
    }

    fn collect_labels(widget: &gtk::Widget, out: &mut Vec<String>) {
        if let Some(label) = widget.downcast_ref::<gtk::Label>() {
            out.push(label.text().to_string());
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            collect_labels(&current, out);
            child = current.next_sibling();
        }
    }

    #[test]
    fn render_escapes_markup_across_overview_updates_and_go_back() {
        let odd_text = "44.1 & <b>new";
        let odd = version(odd_text);
        let mut running = odd.clone();
        running.reference = Some("ghcr.io/tuna/os&1<2>".to_string());
        let os = OsRelease::parse("PRETTY_NAME=\"Tuna & <b>OS\"\nVERSION=\"44.1 & <b>host\"\n");

        let cases = [
            managed_with_running(
                running.clone(),
                UpdateState::Available(odd.clone()),
                GoBack::Available(odd.clone()),
            ),
            managed_with_running(
                running.clone(),
                UpdateState::Ready(odd.clone()),
                GoBack::Unavailable,
            ),
            managed_with_running(running, UpdateState::NoneKnown, GoBack::Queued(odd)),
        ];

        for state in cases {
            let model = Model {
                state: Some(state.clone()),
                checked: true,
                busy: None,
                failure: None,
            };

            let overview = RecordingOverview::default();
            render_overview_to(&model, &os, &overview);
            let going_back = matches!(
                &state,
                SystemState::Managed(mg) if matches!(mg.previous, GoBack::Queued(_))
            );
            let expected_headline = if going_back {
                text::go_back_message(&state)
            } else {
                text::update_headline(&state, true)
            };
            assert_markup_unescapes_to(
                &overview.headline_title.borrow(),
                &expected_headline.title,
                "overview headline title",
            );
            assert_markup_unescapes_to(
                &overview.headline_subtitle.borrow(),
                &expected_headline.body,
                "overview headline subtitle",
            );
            assert_markup_unescapes_to(
                overview.rows.borrow()[&OverviewRow::Name]
                    .as_deref()
                    .unwrap(),
                "Tuna & <b>OS",
                "overview os name",
            );
            assert_markup_unescapes_to(
                overview.rows.borrow()[&OverviewRow::Version]
                    .as_deref()
                    .unwrap(),
                odd_text,
                "overview version",
            );
            assert_markup_unescapes_to(
                overview.rows.borrow()[&OverviewRow::Source]
                    .as_deref()
                    .unwrap(),
                "ghcr.io/tuna/os&1<2>",
                "overview source",
            );

            let updates = RecordingStatus::default();
            render_updates_to(&model, &updates);
            let expected_updates = text::update_headline(&state, true);
            assert_eq!(*updates.title.borrow(), expected_updates.title);
            assert_markup_unescapes_to(
                updates.description.borrow().as_deref().unwrap(),
                &expected_updates.body,
                "updates status description",
            );

            let go_back = RecordingStatus::default();
            render_go_back_to(&model, &go_back);
            let expected_go_back = text::go_back_message(&state);
            assert_eq!(*go_back.title.borrow(), expected_go_back.title);
            assert_markup_unescapes_to(
                go_back.description.borrow().as_deref().unwrap(),
                &expected_go_back.body,
                "go_back status description",
            );
        }

        // Installing and failure states also route StatusPage descriptions through escaping.
        let installing_model = Model {
            state: Some(SystemState::NotImage),
            checked: false,
            busy: Some(Busy::Installing),
            failure: None,
        };
        let updates_installing = RecordingStatus::default();
        render_updates_to(&installing_model, &updates_installing);
        let expected_installing = text::installing();
        assert_eq!(
            *updates_installing.title.borrow(),
            expected_installing.title
        );
        assert_markup_unescapes_to(
            updates_installing.description.borrow().as_deref().unwrap(),
            &expected_installing.body,
            "updates installing description",
        );

        let failed_model = Model {
            state: None,
            checked: false,
            busy: None,
            failure: Some((Failure::Status, "detail".into())),
        };
        let failed_status = RecordingStatus::default();
        render_updates_to(&failed_model, &failed_status);
        let expected_failure = text::failure(Failure::Status);
        assert_eq!(*failed_status.title.borrow(), expected_failure.title);
        assert_markup_unescapes_to(
            failed_status.description.borrow().as_deref().unwrap(),
            &expected_failure.body,
            "failure status description",
        );
    }

    #[test]
    fn rendered_widgets_show_unescaped_text_for_markup_versions() {
        if let Err(err) = adw::init() {
            // CI sets this, so that a missing display cannot pass as a skip.
            assert!(
                std::env::var_os("TUNA_REQUIRE_DISPLAY").is_none(),
                "TUNA_REQUIRE_DISPLAY is set and GTK did not start: {err}"
            );
            return;
        }
        let odd_text = "44.1 & <b>new";
        let odd = version(odd_text);
        let os = OsRelease::parse("PRETTY_NAME=\"Tuna & <b>OS\"\n");
        let overview = OverviewPage::new();
        let updates = UpdatesPage::new();
        let go_back = GoBackPage::new();

        for state in [
            managed_with_running(
                odd.clone(),
                UpdateState::Available(odd.clone()),
                GoBack::Available(odd.clone()),
            ),
            managed_with_running(
                odd.clone(),
                UpdateState::Ready(odd.clone()),
                GoBack::Queued(odd),
            ),
        ] {
            let model = Model {
                state: Some(state.clone()),
                checked: true,
                busy: None,
                failure: None,
            };

            render_overview_to(&model, &os, &overview);
            let mut headline_labels = Vec::new();
            collect_labels(overview.headline.upcast_ref(), &mut headline_labels);
            let expected_headline = if matches!(
                &state,
                SystemState::Managed(mg) if matches!(mg.previous, GoBack::Queued(_))
            ) {
                text::go_back_message(&state)
            } else {
                text::update_headline(&state, true)
            };
            assert!(
                headline_labels.contains(&expected_headline.title),
                "headline title missing in {headline_labels:?}"
            );
            assert!(
                headline_labels.contains(&expected_headline.body),
                "headline body missing in {headline_labels:?}"
            );

            let mut version_labels = Vec::new();
            collect_labels(overview.version.upcast_ref(), &mut version_labels);
            assert!(
                version_labels.iter().any(|l| l == odd_text),
                "overview version missing in {version_labels:?}"
            );

            render_updates_to(
                &model,
                &(&updates.status, &updates.primary, &updates.secondary),
            );
            let mut updates_labels = Vec::new();
            collect_labels(updates.status.upcast_ref(), &mut updates_labels);
            let expected_updates = text::update_headline(&state, true);
            assert!(
                updates_labels.contains(&expected_updates.title),
                "updates title missing in {updates_labels:?}"
            );
            assert!(
                updates_labels.contains(&expected_updates.body),
                "updates description missing in {updates_labels:?}"
            );

            render_go_back_to(
                &model,
                &(&go_back.status, &go_back.primary, &go_back.secondary),
            );
            let mut go_back_labels = Vec::new();
            collect_labels(go_back.status.upcast_ref(), &mut go_back_labels);
            let expected_go_back = text::go_back_message(&state);
            assert!(
                go_back_labels.contains(&expected_go_back.title),
                "go_back title missing in {go_back_labels:?}"
            );
            assert!(
                go_back_labels.contains(&expected_go_back.body),
                "go_back description missing in {go_back_labels:?}"
            );
        }

        // Verify StatusPage::set_title does not parse markup (so escaping it would show &amp;).
        let status_view = (&updates.status, &updates.primary, &updates.secondary);
        status_view.set_title("Title & <b>plain");
        set_status_description(&status_view, Some("Desc & <b>plain"));
        let mut labels = Vec::new();
        collect_labels(updates.status.upcast_ref(), &mut labels);
        assert!(
            labels.contains(&"Title & <b>plain".to_string()),
            "{labels:?}"
        );
        assert!(
            labels.contains(&"Desc & <b>plain".to_string()),
            "{labels:?}"
        );
    }

    fn empty_version() -> Version {
        Version {
            version: None,
            built: None,
            digest: "sha256:a".into(),
            reference: None,
            architecture: None,
        }
    }

    fn managed(update: UpdateState) -> SystemState {
        SystemState::Managed(Box::new(Managed {
            running: empty_version(),
            update,
            previous: GoBack::Unavailable,
            has_local_changes: false,
        }))
    }

    /// Whether `win.check` stays on for this model.
    fn check_enabled(m: &Model) -> bool {
        let group = gio::SimpleActionGroup::new();
        group.add_action(&gio::SimpleAction::new("check", None));
        sync_check_action(&group, m);
        group.is_action_enabled("check")
    }

    fn model(state: Option<SystemState>) -> Model {
        Model {
            state,
            ..Model::default()
        }
    }

    #[test]
    fn check_is_off_where_the_updates_page_offers_none() {
        assert!(!check_enabled(&model(Some(SystemState::NotImage))));
        assert!(!check_enabled(&model(Some(SystemState::LiveSession))));
        assert!(!check_enabled(&model(None)));
        let mut failed = model(None);
        failed.failure = Some((Failure::NotInstalled, String::new()));
        assert!(!check_enabled(&failed));
        assert!(!check_enabled(&model(Some(managed(UpdateState::Ready(
            empty_version()
        ))))));
    }

    #[test]
    fn check_is_off_while_something_runs() {
        for busy in [
            Busy::Loading,
            Busy::Checking,
            Busy::Installing,
            Busy::GoingBack,
        ] {
            let mut m = model(Some(managed(UpdateState::NoneKnown)));
            m.busy = Some(busy);
            assert!(!check_enabled(&m), "{busy:?}");
        }
    }

    #[test]
    fn check_is_on_for_a_managed_image_that_is_idle() {
        assert!(check_enabled(&model(Some(managed(UpdateState::NoneKnown)))));
        assert!(check_enabled(&model(Some(managed(
            UpdateState::Available(empty_version())
        )))));
    }
}
