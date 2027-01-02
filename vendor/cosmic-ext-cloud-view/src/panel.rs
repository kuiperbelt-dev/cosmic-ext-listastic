//! What the window knows of the sync, and what is typed into the Sync section.

use cosmic_ext_cloud::app::{Account, Service};
use cosmic_ext_cloud::link::{Event, Link, Secret, State, Why};

/// Something done in the Sync section. The app wraps it and hands it to [`Panel::update`].
#[derive(Clone, Debug)]
pub enum Message {
    /// `None` is "Not synced".
    Choose(Option<Service>),
    Url(String),
    User(String),
    Password(Secret),
    ShowPassword,
    /// Connect, or sign in again.
    Connect,
    Cancel,
    SyncNow,
    Disconnect,
}

/// What a [`Message`] asks of the [`Link`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Connect(Service),
    ConnectServer(String, String, Secret),
    Cancel,
    SyncNow,
    Disconnect,
}

impl Action {
    pub fn send(self, link: &Link) {
        match self {
            Action::Connect(service) => link.connect(service),
            Action::ConnectServer(url, user, password) => link.connect_server(url, user, password),
            Action::Cancel => link.cancel(),
            Action::SyncNow => link.sync_now(),
            Action::Disconnect => link.disconnect(),
        }
    }
}

pub struct Panel {
    pub(crate) account: Option<Account>,
    pub(crate) state: State,
    pub(crate) offered: Vec<Service>,
    pub(crate) choice: Option<Service>,
    /// The service of the sign-in that was asked for last.
    pub(crate) asked: Option<Service>,
    pub(crate) why: Option<Why>,
    pub(crate) url: String,
    pub(crate) user: String,
    pub(crate) password: Secret,
    pub(crate) visible: bool,
}

impl Panel {
    /// `account` is the one the app has kept, as given to [`Link::open`].
    pub fn new(account: Option<Account>) -> Panel {
        Panel {
            account,
            state: State::Off,
            offered: Service::offered(),
            choice: None,
            asked: None,
            why: None,
            url: String::new(),
            user: String::new(),
            password: Secret(String::new()),
            visible: false,
        }
    }

    /// Other services to choose from than [`Service::offered`].
    pub fn offering(mut self, offered: Vec<Service>) -> Panel {
        self.offered = offered;
        self
    }

    pub fn account(&self) -> Option<&Account> {
        self.account.as_ref()
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// Takes in what the [`Link`] said. The app still keeps the account and opens the address of
    /// [`Event::OpenUrl`].
    pub fn event(&mut self, event: &Event) {
        match event {
            Event::OpenUrl(_) => {}
            Event::Account(account) => {
                self.account = account.clone();
                self.password.0.clear();
                self.visible = false;
                self.why = None;
                if account.is_none() {
                    self.choice = None;
                    self.url.clear();
                    self.user.clear();
                }
            }
            Event::State(state) => {
                if *state == State::SigningIn {
                    self.why = None;
                }
                self.state = state.clone();
            }
            Event::Refused(why) => self.why = Some(*why),
        }
    }

    /// Takes in `message` and passes on to `link` what is to be done.
    pub fn update(&mut self, message: Message, link: &Link) {
        if let Some(action) = self.handle(message) {
            action.send(link);
        }
    }

    /// [`Panel::update`] without a [`Link`]: what it would be asked.
    pub fn handle(&mut self, message: Message) -> Option<Action> {
        match message {
            Message::Choose(choice) => {
                self.choice = choice;
                self.why = None;
            }
            Message::Url(url) => self.url = url,
            Message::User(user) => self.user = user,
            Message::Password(password) => self.password = password,
            Message::ShowPassword => self.visible = !self.visible,
            Message::Connect => return self.connect(),
            Message::Cancel => return Some(Action::Cancel),
            Message::SyncNow => return Some(Action::SyncNow),
            Message::Disconnect => return Some(Action::Disconnect),
        }
        None
    }

    fn connect(&mut self) -> Option<Action> {
        // Enter in a field must not start a second try.
        if self.state == State::SigningIn {
            return None;
        }
        let action = match &self.account {
            Some(a) if a.service == Service::WebDav => {
                if self.password.0.is_empty() {
                    return None;
                }
                Action::ConnectServer(a.url.clone(), a.user.clone(), self.password.clone())
            }
            Some(a) => Action::Connect(a.service),
            None => match self.choice? {
                Service::WebDav => {
                    if !self.form_filled() {
                        return None;
                    }
                    Action::ConnectServer(
                        self.url.trim().to_string(),
                        self.user.trim().to_string(),
                        self.password.clone(),
                    )
                }
                service => Action::Connect(service),
            },
        };
        self.why = None;
        self.asked = Some(match &action {
            Action::Connect(service) => *service,
            _ => Service::WebDav,
        });
        Some(action)
    }

    pub(crate) fn form_filled(&self) -> bool {
        !self.url.trim().is_empty() && !self.user.trim().is_empty()
    }
}
