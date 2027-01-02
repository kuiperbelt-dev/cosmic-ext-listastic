//! The settings drawer: the default list and who shows alerts.

use cosmic::iced::Length;
use cosmic::widget::{self, button, settings, text};
use cosmic::{Element, theme};
use eds_calendar::alerts::{Alerter, PACKAGE, Service, Status};

use cosmic_ext_cloud_view::Texts;

use crate::app::sync::{Msg, paused};
use crate::app::{App, Message};
use crate::fl;

const ALERTERS: [Alerter; 2] = [Alerter::Cosmic, Alerter::Evolution];

pub fn settings(app: &App) -> Element<'_, Message> {
    let writable: Vec<_> = app.lists.iter().filter(|l| l.caps.writable).collect();
    let names: Vec<String> = writable
        .iter()
        .map(|l| crate::view::short(&l.name))
        .collect();
    let chosen = app
        .default_list()
        .and_then(|d| writable.iter().position(|l| l.id == d.id));
    let lists = settings::section()
        .title(fl!("settings-new"))
        .add(settings::item(
            fl!("settings-default-list"),
            super::keyed_dropdown("settings-list", names, chosen, Message::SettingsList),
        ));
    widget::column::with_capacity(3)
        .spacing(theme::spacing().space_m)
        .push(lists)
        .push_maybe(app.syncing.shown().then(|| sync(app)))
        .push_maybe(app.alerts.service.map(|service| alerts(app, service)))
        .into()
}

/// The "Sync" section, for the lists that keep only dates at their server.
fn sync(app: &App) -> Element<'_, Message> {
    let about = fl!("sync-about");
    let texts = Texts {
        syncs: &about,
        paused: &paused,
        h24: app.h24,
    };
    app.syncing
        .panel
        .section(texts, |m| Message::Sync(Msg::Panel(m)))
}

/// The choice of who shows alerts, and whether anything does.
fn alerts(app: &App, service: Service) -> Element<'_, Message> {
    let section = settings::section().title(fl!("settings-alerts"));
    let at = ALERTERS.iter().position(|a| *a == app.alerts.alerter);
    let line = match service {
        Service::NotCosmic => {
            let line = super::list_pane::silence_text(app).unwrap_or(fl!("alerts-not-cosmic"));
            return section.add(text::body(line)).into();
        }
        // Without the service there is nothing to choose, unless the choice is Evolution.
        Service::Missing if app.alerts.alerter == Alerter::Cosmic => {
            return section
                .add(text::body(fl!("alerts-missing", package = PACKAGE)))
                .into();
        }
        _ if app.alerts.starting && app.alerts.alerter == Alerter::Evolution => {
            Some(fl!("alerts-starting"))
        }
        _ => app.alerts.status.map(|status| match status {
            Status::Cosmic => fl!("alerts-on-cosmic"),
            Status::Evolution { at_login: true } => fl!("alerts-on-evolution"),
            Status::Evolution { at_login: false } => fl!("alerts-on-now-only"),
            Status::EvolutionOff => fl!("alerts-off-here"),
            Status::EvolutionInstead => fl!("alerts-instead"),
        }),
    };
    let mut col = widget::column::with_capacity(3).spacing(theme::spacing().space_xxs);
    if let Some(line) = line {
        col = col.push(text::body(line).width(Length::Fill));
    }
    if app.alerts.status == Some(Status::EvolutionOff) && !app.alerts.starting {
        col = col.push(
            button::standard(fl!("alerts-start")).on_press(Message::AlertsFrom(Alerter::Evolution)),
        );
    }
    if let Some(note) = &app.alerts.note {
        col = col.push(text::body(note.clone()).width(Length::Fill));
    }
    section
        .add(settings::item_row(vec![
            text::body(fl!("settings-alerts-from"))
                .width(Length::Fill)
                .into(),
            super::keyed_dropdown(
                "settings-alerts",
                vec![fl!("alerts-cosmic-long"), fl!("alerts-evolution-long")],
                at,
                |i| Message::AlertsFrom(ALERTERS[i.min(ALERTERS.len() - 1)]),
            ),
        ]))
        .add(col)
        .into()
}
