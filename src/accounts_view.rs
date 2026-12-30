//! What is said about online accounts: the bar and sidebar mark of one that is not working, and the question
//! shown when the Online Accounts tool cannot be started.

use account_bar::{Bar, slots};
use cosmic::iced::{Alignment, Length};
use cosmic::widget::{self, button, column, row, text, tooltip};
use cosmic::{Element, theme};
use eds_calendar::Trouble;
use eds_calendar::health::State;
use eds_calendar::sign_in::{Lists, Notice, SignIns};

use crate::app::{App, MenuAction, Message};
use crate::fl;
use crate::view::one_line;

/// The widest a reason in a tooltip gets before it wraps.
const TIP_W: f32 = 280.0;

/// Says the accounts tool is not installed and offers the command that installs it. The app never runs it.
pub fn dialog(primary: widget::Id) -> Element<'static, Message> {
    let command = eds_calendar::accounts_install_command();
    widget::dialog()
        .title(fl!("accounts-missing-title"))
        .body(fl!("accounts-missing-body"))
        .control(text::monotext(command))
        .primary_action(
            button::suggested(fl!("copy"))
                .id(primary)
                .on_press(Message::Copy(command.to_string())),
        )
        .secondary_action(button::standard(fl!("close")).on_press(Message::AccountsDialogClose))
        .into()
}

/// The bar of one signed-out account. One with a password of its own has nothing to open.
fn bar<'a>(n: &Notice<Lists>, accounts: &SignIns, compact: bool) -> Element<'a, Message> {
    let held = accounts.held(&n.uid);
    let stale = match n.what {
        Lists::Saved => fl!("account-stale-tasks"),
        Lists::Missing | Lists::None => fl!("account-tasks-missing"),
    };
    let name = n.name.as_str();
    let what = if held {
        fl!("account-signed-out", name = name)
    } else {
        fl!("account-password", name = name)
    };
    let hint = if !held {
        fl!("password-next")
    } else if accounts.is_google(&n.uid) {
        format!("{} {}", fl!("sign-in-next"), fl!("sign-in-google"))
    } else {
        fl!("sign-in-next")
    };
    Bar {
        message: format!("{what} {stale}"),
        hint: Some(hint),
        action: held.then(|| (fl!("sign-in"), Message::Menu(MenuAction::Accounts))),
        close: Some((fl!("close"), Message::CloseSignIn(n.uid.clone()))),
    }
    .view(compact)
}

/// The bars to show, `gap` apart, if there is one. Each is known by its account.
pub fn bars(app: &App, compact: bool, gap: f32) -> Option<Element<'_, Message>> {
    let notices = app.sign_in_bars();
    let parts: Vec<(&str, Element<'_, Message>)> = notices
        .iter()
        .map(|n| (n.uid.as_str(), bar(n, &app.sign_ins, compact)))
        .collect();
    (!parts.is_empty()).then(|| slots::named(parts, gap))
}

/// An account's heading in the sidebar: its name, a warning mark with the reason on hover while it does not
/// work, and "Sign in…" under it when `link`.
pub fn heading<'a>(name: String, trouble: Option<&State>, link: bool) -> Element<'a, Message> {
    let sp = theme::spacing();
    let mut title = row::with_capacity(2)
        .spacing(sp.space_xs)
        .align_y(Alignment::Center)
        // Filling, so a long name leaves the mark its room.
        .push(one_line(text::caption_heading(name)).width(Length::Fill));
    if let Some(state) = trouble {
        let reason = match state {
            State::NeedsSignIn => fl!("account-needs-sign-in"),
            State::Unreachable => fl!("account-unreachable"),
            State::Error(message) => match eds_calendar::trouble(message) {
                Trouble::Full => fl!("account-error-full"),
                Trouble::Denied => fl!("account-error-denied"),
                Trouble::Gone => fl!("account-error-gone"),
                Trouble::Other => fl!("account-error"),
            },
            State::Fine => String::new(),
        };
        title = title.push(tooltip(
            account_bar::mark(14),
            widget::container(text::body(reason)).max_width(TIP_W),
            tooltip::Position::Bottom,
        ));
    }
    let mut col = column::with_capacity(2).spacing(sp.space_xxxs).push(title);
    if link {
        col = col
            .push(button::standard(fl!("sign-in")).on_press(Message::Menu(MenuAction::Accounts)));
    }
    col.into()
}
