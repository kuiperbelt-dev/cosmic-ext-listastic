//! The drawn sidebar line and Settings section.

use cosmic::iced::{Alignment, Length};
use cosmic::widget::{self, Id, button, column, container, icon, row, settings, text};
use cosmic::{Element, theme};
use cosmic_ext_cloud::app::{Account, Service};
use cosmic_ext_cloud::link::{Secret, State};
use cosmic_ext_parts::{motion, named, sidebar};

use crate::fl::fl;
use crate::panel::{Message, Panel};
use crate::words::{self, Line, line, service_name};

/// What the app says in the section and the line.
#[derive(Clone, Copy)]
pub struct Texts<'a> {
    /// One short line on what syncs.
    pub syncs: &'a str,
    /// The words for the reason of [`State::Paused`].
    pub paused: &'a dyn Fn(&'static str) -> String,
    /// Times as 18:05, not 6:05 PM.
    pub h24: bool,
}

const ICON: u16 = 16;

fn warning_color(t: &cosmic::Theme) -> cosmic::iced::Color {
    t.cosmic().warning_text_color().into()
}

fn warns(t: &cosmic::Theme) -> cosmic::iced::widget::text::Style {
    cosmic::iced::widget::text::Style {
        color: Some(warning_color(t)),
        ..Default::default()
    }
}

fn muted(t: &cosmic::Theme) -> cosmic::iced::widget::text::Style {
    cosmic::iced::widget::text::Style {
        color: Some(t.cosmic().palette.neutral_8.into()),
        ..Default::default()
    }
}

fn small<'a, M: 'a>(words: impl Into<String>, warning: bool) -> Element<'a, M> {
    let words = text::caption(words.into()).width(Length::Fill);
    words
        .class(theme::Text::Custom(if warning { warns } else { muted }))
        .into()
}

fn state_icon<'a, M: 'a>(line: &Line) -> Element<'a, M> {
    let handle = icon::from_name(line.icon).size(ICON).handle();
    if line.warns {
        icon(handle)
            .size(ICON)
            .class(theme::Svg::custom(|t| cosmic::iced::widget::svg::Style {
                color: Some(warning_color(t)),
            }))
            .into()
    } else {
        motion::turning(handle, ICON, line.turns)
    }
}

impl Panel {
    /// The sidebar's row for how the account stands. `on_press` opens Settings. `None` when there is
    /// nothing to say.
    pub fn status_row<M: Clone + 'static>(
        &self,
        paused: &dyn Fn(&'static str) -> String,
        on_press: M,
    ) -> Option<Element<'static, M>> {
        let line = line(&self.state, self.account.as_ref(), paused)?;
        let lead = state_icon(&line);
        let row = sidebar::row(line.words, on_press).lead(lead);
        // What is wrong is read in full. The rest keeps one line, so that a run does not move the rows.
        Some(if line.warns { row.wraps() } else { row }.into())
    }

    /// The "Sync" section of Settings.
    pub fn section<'a, M: Clone + 'static>(
        &'a self,
        texts: Texts<'_>,
        wrap: impl Fn(Message) -> M + Copy + 'static,
    ) -> Element<'a, M> {
        let section = settings::section().title(fl!("section"));
        match &self.account {
            Some(account) => self.connected(section, account, texts, wrap),
            None => self.choice(section, texts, wrap),
        }
        .into()
    }

    /// Not connected: the choice, and what the chosen service needs.
    fn choice<'a, M: Clone + 'static>(
        &'a self,
        mut section: settings::Section<'a, M>,
        texts: Texts<'_>,
        wrap: impl Fn(Message) -> M + Copy + 'static,
    ) -> settings::Section<'a, M> {
        let signing_in = self.state == State::SigningIn;
        let choices = std::iter::once(None).chain(self.offered.iter().copied().map(Some));
        for choice in choices {
            let name = match choice {
                None => fl!("not-synced"),
                Some(Service::WebDav) => fl!("server-choice"),
                Some(service) => words::kind_name(service),
            };
            section = section.add(
                settings::item::builder(name)
                    .radio(choice, Some(self.choice), move |c| wrap(Message::Choose(c)))
                    .on_press_maybe((!signing_in).then(|| wrap(Message::Choose(choice)))),
            );
        }
        // A stored sign-in may be there, unread.
        if self.state == State::NoKeyring && self.choice.is_none() {
            return section.add(settings::item_row(vec![
                small(fl!("keyring-locked"), true),
                button::standard(fl!("sync-now"))
                    .on_press(wrap(Message::SyncNow))
                    .into(),
            ]));
        }
        let Some(service) = self.choice else {
            return section;
        };
        if service == Service::WebDav {
            let mut url = widget::text_input("https://", self.url.as_str())
                .id(Id::new("cloud-url"))
                .on_submit(move |_| wrap(Message::Connect));
            let mut user = widget::text_input("", self.user.as_str())
                .id(Id::new("cloud-user"))
                .on_submit(move |_| wrap(Message::Connect));
            if !signing_in {
                url = url.on_input(move |t| wrap(Message::Url(t)));
                user = user.on_input(move |t| wrap(Message::User(t)));
            }
            section = section
                .add(field(
                    fl!("server-address"),
                    url.into(),
                    Some(fl!("server-address-hint")),
                ))
                .add(field(fl!("user-name"), user.into(), None))
                .add(self.password_field(true, wrap));
        }
        let ready = service != Service::WebDav || self.form_filled();
        section.add(if signing_in {
            self.waiting(wrap)
        } else {
            let said = match self.why {
                Some(why) => small(words::why(why, service), true),
                None => small(texts.syncs, false),
            };
            let connect = button::suggested(fl!("connect"))
                .on_press_maybe(ready.then(|| wrap(Message::Connect)));
            settings::item_row(vec![said, connect.into()]).into()
        })
    }

    /// Connected: who, how it stands, and what to press.
    fn connected<'a, M: Clone + 'static>(
        &'a self,
        mut section: settings::Section<'a, M>,
        account: &'a Account,
        texts: Texts<'_>,
        wrap: impl Fn(Message) -> M + Copy + 'static,
    ) -> settings::Section<'a, M> {
        let server = account.service == Service::WebDav;
        let mut who = column::with_capacity(3)
            .width(Length::Fill)
            .push(text::body(service_name(account)));
        if server {
            who = who.push(small(
                format!("{} · {}", account.user, host(&account.url)),
                false,
            ));
        }
        who = who.push(small(texts.syncs, false));
        section = section.add(settings::item_row(vec![who.into()]));

        let signed_out = self.state == State::SignedOut;
        let signing_in = self.state == State::SigningIn;
        if server && (signed_out || signing_in) {
            section = section.add(self.password_field(words::is_nextcloud(account), wrap));
        }
        section = section.add(if signing_in {
            self.waiting(wrap)
        } else {
            let line = self.state_line(account, texts);
            let said: Element<'a, M> = match self.why {
                Some(why) => small(words::why(why, account.service), true),
                None => match line {
                    Some(line) => {
                        let mut words = text::body(line.words.clone()).width(Length::Fill);
                        if line.warns {
                            words = words.class(theme::Text::Custom(warns));
                        }
                        row::with_capacity(2)
                            .spacing(theme::spacing().space_xxs)
                            .align_y(Alignment::Center)
                            .width(Length::Fill)
                            .push(state_icon(&line))
                            .push(words)
                            .into()
                    }
                    None => container(text::body("")).width(Length::Fill).into(),
                },
            };
            let next: Element<'a, M> = if signed_out {
                let ready = !server || !self.password.0.is_empty();
                button::suggested(fl!("sign-in"))
                    .on_press_maybe(ready.then(|| wrap(Message::Connect)))
                    .into()
            } else {
                button::standard(fl!("sync-now"))
                    .on_press_maybe((self.state != State::Syncing).then(|| wrap(Message::SyncNow)))
                    .into()
            };
            settings::item_row(vec![said, next]).into()
        });
        // Apart from Sync now, so that one is not hit for the other.
        section.add(settings::item_row(vec![
            widget::space::horizontal().width(Length::Fill).into(),
            button::standard(fl!("disconnect"))
                .on_press(wrap(Message::Disconnect))
                .into(),
        ]))
    }

    /// The state in the section's words, which leave the service's name to the row above.
    fn state_line(&self, account: &Account, texts: Texts<'_>) -> Option<Line> {
        let mut line = line(&self.state, Some(account), texts.paused)?;
        line.words = match &self.state {
            State::Syncing => fl!("state-syncing"),
            State::Synced { at, failed: 0 } => match time(*at, texts.h24) {
                Some(time) => fl!("state-synced-at", time = time),
                None => fl!("state-synced"),
            },
            State::Offline => fl!("state-offline"),
            State::SignedOut => fl!("state-signed-out"),
            State::Failed => fl!("state-failed"),
            _ => line.words,
        };
        Some(line)
    }

    /// The row while the browser or the server is waited for.
    fn waiting<'a, M: Clone + 'static>(
        &self,
        wrap: impl Fn(Message) -> M + Copy + 'static,
    ) -> Element<'a, M> {
        let service = self
            .asked
            .or(self.account.as_ref().map(|a| a.service))
            .or(self.choice);
        let words = if service == Some(Service::WebDav) {
            fl!("connecting")
        } else {
            fl!("continue-in-browser")
        };
        settings::item_row(vec![
            container(text::body(words)).width(Length::Fill).into(),
            button::standard(fl!("cancel"))
                .on_press(wrap(Message::Cancel))
                .into(),
        ])
        .into()
    }

    /// `app` asks for an app password, as a Nextcloud wants one; so does a server not known yet.
    fn password_field<'a, M: Clone + 'static>(
        &'a self,
        app: bool,
        wrap: impl Fn(Message) -> M + Copy + 'static,
    ) -> Element<'a, M> {
        let mut input = widget::secure_input(
            "",
            self.password.0.as_str(),
            Some(wrap(Message::ShowPassword)),
            !self.visible,
        )
        .id(Id::new("cloud-password"))
        .on_submit(move |_| wrap(Message::Connect));
        if self.state != State::SigningIn {
            input = input.on_input(move |t| wrap(Message::Password(Secret(t))));
        }
        let (name, hint) = if app {
            (fl!("app-password"), Some(fl!("app-password-hint")))
        } else {
            (fl!("password"), None)
        };
        field(name, input.into(), hint)
    }
}

/// A row of a form: the name at the left, the field at the right, and a line under the field.
fn field<'a, M: Clone + 'static>(
    name: String,
    input: Element<'a, M>,
    hint: Option<String>,
) -> Element<'a, M> {
    // The lines that come and go above a field must not take the keyboard from it.
    let under = column::with_capacity(2)
        .spacing(theme::spacing().space_xxxs)
        .push(named::alone(input))
        .push_maybe(hint.map(|words| small(words, false)));
    row::with_capacity(2)
        .spacing(theme::spacing().space_xs)
        .align_y(Alignment::Center)
        .push(text::body(name).width(Length::FillPortion(2)))
        .push(container(under).width(Length::FillPortion(3)))
        .into()
}

/// The server's name in an address.
fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split('/').next().unwrap_or(rest)
}

/// The time of day of a run, in the computer's time zone.
fn time(unix: i64, h24: bool) -> Option<String> {
    let at = chrono::DateTime::from_timestamp(unix, 0)?.with_timezone(&chrono::Local);
    let format = if h24 { "%H:%M" } else { "%-I:%M %p" };
    Some(at.format(format).to_string())
}
