//! Shows the sidebar line and the Sync section in any state, with made-up data and no sync thread.
//!
//!     cargo run -p cosmic-ext-cloud-view --example states -- NAME [dark|light] [WIDTH]
//!
//! At the width of 1100 the drawer is at its widest, at 740 at its narrowest.

use cosmic::app::{Core, Settings, Task};
use cosmic::iced::{Length, Size};
use cosmic::widget;
use cosmic::{Application, Element};
use cosmic_ext_cloud::app::{Account, Service};
use cosmic_ext_cloud::link::{Event, Secret, State, Why};
use cosmic_ext_cloud_view::{Action, Message, Panel, Texts};
use cosmic_ext_parts::{drawer, sidebar};

const NAMES: &str = "choice google google-error server server-error signing-in signing-in-server \
    connected connected-server syncing waiting offline not-synced signed-out signed-out-server full \
    keyring keyring-adopt failed paused";

fn google() -> Account {
    Account {
        service: Service::GoogleDrive,
        url: String::new(),
        user: String::new(),
    }
}

fn server() -> Account {
    Account {
        service: Service::WebDav,
        url: "https://cloud.example.org/remote.php/dav/files/ada/Lists/".into(),
        user: "ada".into(),
    }
}

fn fill(panel: &mut Panel, password: &str) {
    panel.handle(Message::Choose(Some(Service::WebDav)));
    panel.handle(Message::Url("cloud.example.org".into()));
    panel.handle(Message::User("ada".into()));
    panel.handle(Message::Password(Secret(password.into())));
}

fn state_of(name: &str) -> Option<Panel> {
    let offered = vec![Service::GoogleDrive, Service::WebDav];
    let account = match name {
        "choice" | "google" | "google-error" | "server" | "server-error" | "signing-in"
        | "signing-in-server" | "keyring-adopt" => None,
        "connected-server" | "signed-out-server" => Some(server()),
        _ => Some(google()),
    };
    let mut panel = Panel::new(account).offering(offered);
    let at = chrono::Local::now().timestamp();
    let state = match name {
        "choice" => State::Off,
        "google" => {
            panel.handle(Message::Choose(Some(Service::GoogleDrive)));
            State::Off
        }
        "google-error" => {
            panel.handle(Message::Choose(Some(Service::GoogleDrive)));
            panel.event(&Event::Refused(Why::Denied));
            State::Off
        }
        "server" => {
            panel.handle(Message::Choose(Some(Service::WebDav)));
            State::Off
        }
        "server-error" => {
            fill(&mut panel, "wrong");
            panel.event(&Event::Refused(Why::Certificate));
            State::Off
        }
        "signing-in" => {
            panel.handle(Message::Choose(Some(Service::GoogleDrive)));
            panel.handle(Message::Connect);
            State::SigningIn
        }
        "signing-in-server" => {
            fill(&mut panel, "made-up");
            panel.handle(Message::Connect);
            State::SigningIn
        }
        "connected" | "connected-server" => State::Synced { at, failed: 0 },
        "syncing" => State::Syncing,
        "waiting" => State::Waiting(3),
        "offline" => State::Offline,
        "not-synced" => State::Synced { at, failed: 2 },
        "signed-out" | "signed-out-server" => State::SignedOut,
        "full" => State::Full,
        "keyring" | "keyring-adopt" => State::NoKeyring,
        "failed" => State::Failed,
        "paused" => State::Paused("newer"),
        _ => return None,
    };
    panel.event(&Event::State(state));
    Some(panel)
}

fn paused(_: &'static str) -> String {
    "Update Lists to go on syncing".into()
}

struct Shown {
    core: Core,
    panel: Panel,
    open: bool,
    width: f32,
}

#[derive(Clone, Debug)]
enum Msg {
    Sync(Message),
    Settings,
    Close,
}

impl Application for Shown {
    type Executor = cosmic::executor::Default;
    type Flags = (Panel, f32);
    type Message = Msg;
    const APP_ID: &'static str = "dev.kuiperbelt.CloudStates";

    fn core(&self) -> &Core {
        &self.core
    }

    fn core_mut(&mut self) -> &mut Core {
        &mut self.core
    }

    fn init(core: Core, (panel, width): Self::Flags) -> (Self, Task<Msg>) {
        let shown = Shown {
            core,
            panel,
            open: true,
            width,
        };
        (shown, Task::none())
    }

    fn update(&mut self, message: Msg) -> Task<Msg> {
        match message {
            Msg::Sync(message) => {
                let action = self.panel.handle(message);
                if let Some(action) = &action {
                    eprintln!("asked: {action:?}");
                }
                match action {
                    Some(Action::Connect(_) | Action::ConnectServer(..)) => {
                        self.panel.event(&Event::State(State::SigningIn));
                    }
                    Some(Action::Cancel | Action::Disconnect) => {
                        if self.panel.account().is_some() {
                            self.panel.event(&Event::Account(None));
                        }
                        self.panel.event(&Event::State(State::Off));
                    }
                    Some(Action::SyncNow) => self.panel.event(&Event::State(State::Syncing)),
                    None => {}
                }
            }
            Msg::Settings => self.open = true,
            Msg::Close => self.open = false,
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Msg> {
        const SIDEBAR: f32 = 240.0;
        const CONTENT: f32 = 360.0;
        let mut rows = vec![sidebar::row("All", Msg::Settings).open(true).into()];
        rows.extend(self.panel.status_row(&paused, Msg::Settings));
        let content = widget::row::with_capacity(1).push(sidebar::panel(
            rows,
            None,
            Length::Fixed(SIDEBAR),
            false,
        ));
        let open = self.open.then(|| {
            let texts = Texts {
                syncs: "Same times and repeats on all computers",
                paused: &paused,
                h24: true,
            };
            let section = self.panel.section(texts, Msg::Sync);
            let page = widget::settings::view_column(vec![section]);
            drawer::drawer(page, "Close", Msg::Close).title("Settings")
        });
        drawer::with(content, open, drawer::place(self.width - SIDEBAR, CONTENT))
    }
}

fn main() -> cosmic::iced::Result {
    let mut args = std::env::args().skip(1);
    let name = args.next().unwrap_or_default();
    let Some(panel) = state_of(&name) else {
        eprintln!("usage: states NAME [light]\nnames: {NAMES}");
        std::process::exit(2);
    };
    let light = args.next().as_deref() == Some("light");
    let width = args.next().and_then(|w| w.parse().ok()).unwrap_or(1100.0);
    let mut settings = Settings::default().size(Size::new(width, 720.0));
    if light {
        settings = settings.theme(cosmic::Theme::light());
    }
    cosmic::app::run::<Shown>(settings, (panel, width))
}
