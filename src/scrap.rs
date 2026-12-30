//! Listastic as the owner of its reminders (vendor/scrap-core): the card another app shows for one, its
//! clipboard form, and the bus service. The service holds no reminders: it asks the window, which answers in
//! `app/scrap.rs`.

use std::borrow::Cow;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Datelike, NaiveDate};
use chrono_tz::Tz;
use cosmic::iced::Subscription;
use cosmic::iced::clipboard::mime::AsMimeTypes;
use cosmic::iced::futures::SinkExt;
use reminders_core::model::{Status, new_uid};
use reminders_core::{Due, Task, ical};
use scrap_core::{
    Card, Fault, Formats, Input, Link, MIME, Owner, Part, Query, Server, When, format_of,
};
use tokio::sync::{Notify, oneshot};

use crate::app::Message;
use crate::fl;

/// The type of a reminder.
const CALENDAR: &str = "text/calendar";
/// The action of the card's check box.
const DONE: &str = "done";
/// The action of the card's due.
const DUE: &str = "due";
/// The most text a new reminder is made from, in bytes. The window draws all of it.
const ADD_TEXT: usize = 256 * 1024;
/// How many characters of the notes a card carries.
const NOTES: usize = 300;
/// How many characters of a title a card carries, so that it stays within the size of a card.
const TITLE: usize = 1000;

/// Set whenever the window may have changed a reminder.
static CHANGED: Notify = Notify::const_new();

/// Says that reminders may have changed. Cheap, so the window says it after everything it does.
pub fn poke() {
    CHANGED.notify_one();
}

/// The reminder a link means: the first with this UID that is not cancelled.
pub fn find<'a>(tasks: &'a [Task], uid: &str) -> Option<&'a Task> {
    tasks
        .iter()
        .find(|t| t.uid == uid && t.status != Status::Cancelled)
}

/// The due of a reminder as a card says it. A day stays a day. A time written in a zone is on that zone's
/// clock; any other time is on the clock of `here`.
fn when(t: &Task, here: Tz) -> Option<When> {
    let due = t.due?;
    let local = match due {
        Due::Date(d) => return d.format("%Y-%m-%d").to_string().parse().ok(),
        Due::DateTime(local) => local,
    };
    let clock = "%Y-%m-%dT%H:%M:%S";
    let written = t.due_zone.as_ref().and_then(|z| {
        let Due::DateTime(value) = ical::written_due(t, due, &here) else {
            return None;
        };
        let value = value.format(clock);
        match z.tzid.as_str() {
            "UTC" => format!("{value}Z").parse().ok(),
            zone => format!("{value}[{zone}]").parse().ok(),
        }
    });
    written.or_else(|| {
        format!("{}[{}]", local.format(clock), here.name())
            .parse()
            .ok()
    })
}

/// The due a picked time asks of a reminder; `None` when it does not take it. A day-only due takes a day
/// alone. A due with a time keeps it when only a day is picked, on the clock the card showed it on.
pub fn picked(t: &Task, when: &When, here: Tz) -> Option<Due> {
    // A calendar file has four digits for a year.
    let written = |d: &NaiveDate| (1..=9999).contains(&d.year());
    let day = |d: scrap_core::jiff::civil::Date| {
        NaiveDate::from_ymd_opt(d.year().into(), d.month() as u32, d.day() as u32).filter(written)
    };
    let moment = |seconds: i64| {
        let at = DateTime::from_timestamp(seconds, 0)?.with_timezone(&here);
        written(&at.date_naive()).then(|| Due::DateTime(at.naive_local()))
    };
    match (t.due?, when) {
        (Due::Date(_), When::Day(d)) => day(*d).map(Due::Date),
        (Due::Date(_), _) => None,
        (due @ Due::DateTime(_), When::Day(d)) => {
            let Due::DateTime(written) = ical::written_due(t, due, &here) else {
                return None;
            };
            let to = day(*d)?.and_time(written.time());
            let zone = t.due_zone.as_ref().and_then(|z| match z.tzid.as_str() {
                "UTC" => Some(Tz::UTC),
                id => id.parse::<Tz>().ok(),
            });
            let shown = match zone {
                Some(zone) => to
                    .and_local_timezone(zone)
                    .earliest()
                    .map(|at| at.with_timezone(&here).naive_local()),
                // A time on the clock of this computer, or in a zone nobody knows.
                None => None,
            };
            Some(Due::DateTime(shown.unwrap_or(to)))
        }
        (Due::DateTime(_), When::Local(at)) => moment(at.timestamp().as_second()),
        (Due::DateTime(_), When::Moment(at)) => moment(at.as_second()),
    }
}

/// `text`, cut to `most` characters with a mark where something was left out.
fn cut(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

/// `name`, with the date it is for when the reminder repeats: a repeating one stays open and moves on, so a
/// click or a picked day that was meant for the date before is no longer offered.
fn dated(name: &str, t: &Task) -> String {
    match t.due.filter(|_| t.repeat.is_some() && !t.done) {
        Some(Due::Date(d)) => format!("{name}:{}", d.format("%Y-%m-%d")),
        Some(Due::DateTime(at)) => format!("{name}:{}", at.format("%Y-%m-%dT%H:%M")),
        None => name.into(),
    }
}

/// The action that checks the reminder off.
pub fn action(t: &Task) -> String {
    dated(DONE, t)
}

/// The action that moves its due.
pub fn due_action(t: &Task) -> String {
    dated(DUE, t)
}

/// The reminder's title on one line, not too long.
pub fn title(t: &Task) -> String {
    match t.title.replace(['\r', '\n'], " ").trim() {
        "" => fl!("scrap-untitled"),
        title => cut(title, TITLE),
    }
}

/// The card of a reminder in the list named `list`.
pub fn card(t: &Task, list: &str, here: Tz) -> Card {
    let mut card = Card::new(Link::new(crate::APP_ID, &t.uid).ok(), title(t));
    card.kind = Some(CALENDAR.into());
    card.icon = Some(crate::APP_ID.into());
    card = card.with(Part::CheckBox {
        id: action(t),
        label: fl!("scrap-done"),
        value: t.done,
    });
    if let Some(value) = when(t, here) {
        card = card.with(Part::DateTimeInput {
            id: due_action(t),
            label: fl!("scrap-due"),
            value,
        });
    }
    card = card.with(Part::Fact {
        label: fl!("scrap-list"),
        value: list.to_string(),
    });
    let notes = t.notes.trim();
    if !notes.is_empty() {
        card = card.with(Part::Text {
            text: cut(notes, NOTES),
        });
    }
    card
}

/// A reminder on the clipboard, in every format offered, the richest first.
pub struct Copied(Vec<(&'static str, Vec<u8>)>);

/// The card for apps that know cards, the VTODO for calendar apps, and the card's text for the rest. A
/// reminder that is on no server has no VTODO to offer.
pub fn copied(t: &Task, card: &Card, h24: bool) -> Copied {
    let mut formats = Vec::new();
    if let Ok(json) = card.write() {
        formats.push((MIME, json.into_bytes()));
    }
    let calendar = ical::write_todo(t);
    if !calendar.is_empty() {
        formats.push((CALENDAR, calendar.into_bytes()));
    }
    // The plain form writes the time of a `Time` part only, not of the control that moves it.
    let mut said = card.clone();
    for part in &mut said.parts {
        if let Part::DateTimeInput { label, value, .. } = part {
            *part = Part::Time {
                label: std::mem::take(label),
                value: value.clone(),
            };
        }
    }
    let text = said.to_text(h24).into_bytes();
    for kind in ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"] {
        formats.push((kind, text.clone()));
    }
    Copied(formats)
}

impl AsMimeTypes for Copied {
    fn available(&self) -> Cow<'static, [String]> {
        self.0.iter().map(|(kind, _)| kind.to_string()).collect()
    }

    fn as_bytes(&self, mime_type: &str) -> Option<Cow<'static, [u8]>> {
        self.0
            .iter()
            .find(|(kind, _)| *kind == mime_type)
            .map(|(_, bytes)| Cow::Owned(bytes.clone()))
    }
}

/// The reminders a `List` asks for, open ones first and the soonest due first. `selected` is the reminder
/// selected in the window.
pub fn listed<'a>(tasks: &'a [Task], query: &Query, selected: Option<&str>) -> Vec<&'a Task> {
    if query
        .kind
        .as_deref()
        .is_some_and(|k| !scrap_core::same_type(k, CALENDAR))
    {
        return Vec::new();
    }
    let words = crate::app::words(query.text.as_deref().unwrap_or_default());
    let mut seen = std::collections::HashSet::new();
    let mut found: Vec<&Task> = tasks
        .iter()
        .filter(|t| t.status != Status::Cancelled)
        .filter(|t| !query.selected || selected == Some(t.uid.as_str()))
        // One link each: the first with a UID is the one it means.
        .filter(|t| seen.insert(t.uid.as_str()))
        .filter(|t| crate::app::has_words(t, &words))
        .collect();
    found.sort_by_key(|t| (t.done, t.due.is_none(), t.due.map(Due::sort_key)));
    if let Some(limit) = query.limit {
        found.truncate(limit as usize);
    }
    found
}

/// The reminder that `Add` makes: the VTODO of a calendar, else plain text with the title on its first line.
/// A calendar with an event and no to-do is refused, its plain text too.
/// It is a new one, in no list yet: it takes neither the UID nor the place of what it was copied from, and
/// nothing that would make a server write to people or a computer run something.
pub fn incoming(formats: &Formats) -> Result<Task, Fault> {
    let utf8 = |data: &[u8]| {
        if data.len() > ADD_TEXT {
            return Err(Fault::Refused(fl!("scrap-too-big")));
        }
        String::from_utf8(data.to_vec()).map_err(|_| Fault::Refused(fl!("scrap-nothing")))
    };
    let calendar = format_of(formats, CALENDAR).map(utf8).transpose()?;
    let (mut todos, mut event) = (0, false);
    if let Some(text) = &calendar {
        let parts =
            ical::parse_components(text).map_err(|_| Fault::Refused(fl!("scrap-nothing")))?;
        for c in parts
            .iter()
            .flat_map(|c| std::iter::once(c).chain(c.children.iter()))
        {
            todos += usize::from(c.name == "VTODO");
            event |= c.name == "VEVENT";
        }
    }
    if todos == 0 && event {
        return Err(Fault::Refused(fl!("scrap-event")));
    }
    let mut task = match (todos, format_of(formats, "text/plain"), calendar) {
        (1, _, Some(text)) => {
            // One without a UID gets one like any other.
            let text = text.replacen("BEGIN:VTODO", "BEGIN:VTODO\r\nUID:new", 1);
            let mut t =
                ical::parse_todo(&text).map_err(|_| Fault::Refused(fl!("scrap-nothing")))?;
            t.parent = None;
            t.section = None;
            t.order = None;
            t.collapsed = false;
            t.created = None;
            t.modified = None;
            t.followed = None;
            t.alarm = None;
            t.extra_children.clear();
            // Only what is known to be harmless: an ATTACH that names a file here would have the
            // file sent to the list's server.
            t.extra_props.retain(|p| p.name == "DTSTART");
            if t.status == Status::Cancelled {
                t.status = Status::NeedsAction;
            }
            t
        }
        (0, Some(data), _) => {
            let text = utf8(data)?.replace("\r\n", "\n");
            let (title, notes) = text
                .trim_start()
                .split_once('\n')
                .unwrap_or((text.trim(), ""));
            let mut t = Task::new(title);
            t.notes = notes.trim_matches('\n').trim_end().to_string();
            t
        }
        (0, None, _) => return Err(Fault::Refused(fl!("scrap-nothing"))),
        _ => return Err(Fault::Refused(fl!("scrap-one-only"))),
    };
    task.uid = new_uid();
    task.title = task.title.replace(['\r', '\n'], " ").trim().to_string();
    if task.title.is_empty() && task.notes.trim().is_empty() {
        return Err(Fault::Refused(fl!("scrap-nothing")));
    }
    Ok(task)
}

/// What the service asks the window.
#[derive(Clone, Debug)]
pub enum Ask {
    Card(String),
    /// Check the reminder off, or open it again, with the action its card had.
    Check(String, String, bool),
    /// Show the reminder, with the activation token of the click.
    Show(String, Option<String>),
    List(Query),
    Add(Formats),
    /// Move the reminder's due, with the action its card had.
    Move(String, String, When),
}

#[derive(Debug)]
pub enum Answer {
    Card(Box<Card>),
    Cards(Vec<Card>),
    Link(Link),
    Done,
}

type Reply = oneshot::Sender<Result<Answer, Fault>>;

#[derive(Clone, Debug)]
pub struct Question {
    pub ask: Ask,
    reply: Arc<Mutex<Option<Reply>>>,
}

impl Question {
    pub fn answer(&self, answer: Result<Answer, Fault>) {
        let reply = self.reply.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(reply) = reply {
            let _ = reply.send(answer);
        }
    }
}

#[derive(Clone, Debug)]
pub enum Msg {
    Ask(Question),
    /// Put the selected reminder on the clipboard.
    CopySelected,
}

/// The owner on the bus: each call becomes a question to the window.
#[derive(Clone)]
pub struct Gate(async_channel::Sender<Msg>);

impl Gate {
    async fn ask(&self, ask: Ask) -> Result<Answer, Fault> {
        let (tx, rx) = oneshot::channel();
        let question = Question {
            ask,
            reply: Arc::new(Mutex::new(Some(tx))),
        };
        let gone = || Fault::Failed("the window is closing".into());
        self.0.send(Msg::Ask(question)).await.map_err(|_| gone())?;
        rx.await.map_err(|_| gone())?
    }
}

impl Owner for Gate {
    async fn info(&self, id: &str) -> Result<Card, Fault> {
        match self.ask(Ask::Card(id.into())).await? {
            Answer::Card(card) => Ok(*card),
            _ => Err(Fault::Failed("no card".into())),
        }
    }

    async fn show(&self, id: &str, token: Option<String>) -> Result<(), Fault> {
        self.ask(Ask::Show(id.into(), token)).await.map(drop)
    }

    async fn run(&self, id: &str, action: &str, input: Input) -> Result<(), Fault> {
        match input {
            Input::Check(on) => self
                .ask(Ask::Check(id.into(), action.into(), on))
                .await
                .map(drop),
            Input::Pick(when) => self
                .ask(Ask::Move(id.into(), action.into(), when))
                .await
                .map(drop),
            _ => Err(Fault::NotOffered(action.into())),
        }
    }

    async fn list(&self, query: &Query) -> Result<Vec<Card>, Fault> {
        match self.ask(Ask::List(query.clone())).await? {
            Answer::Cards(cards) => Ok(cards),
            _ => Err(Fault::Failed("no list".into())),
        }
    }

    async fn add(&self, formats: Formats) -> Result<Link, Fault> {
        match self.ask(Ask::Add(formats)).await? {
            Answer::Link(link) => Ok(link),
            _ => Err(Fault::Failed("no link".into())),
        }
    }
}

/// Answers for the app's reminders: `look` takes the questions that change nothing and `change` the others.
/// Questions arrive on `window`, and watchers are told of changes after each [`poke`].
pub async fn start(
    look: &zbus::Connection,
    change: &zbus::Connection,
    window: async_channel::Sender<Msg>,
) -> Result<(), Fault> {
    let gate = Gate(window);
    let server = Server::start(look, change, &[crate::APP_ID, crate::OLD_APP_ID], gate).await?;
    tokio::spawn(async move {
        loop {
            CHANGED.notified().await;
            for id in server.watched().await {
                server.changed(&id).await;
            }
        }
    });
    Ok(())
}

/// Serves on the session bus for as long as the window runs. Without a bus or the name, nothing is served.
pub fn subscription() -> Subscription<Message> {
    Subscription::run_with(7u8, |_| {
        cosmic::iced::stream::channel(
            8,
            |mut out: cosmic::iced::futures::channel::mpsc::Sender<Message>| async move {
                let (tx, rx) = async_channel::unbounded();
                // On its own task: the questions below have to flow while the service starts.
                tokio::spawn(async move {
                    let served = async {
                        let look = zbus::Connection::session().await?;
                        let change = zbus::Connection::session().await?;
                        start(&look, &change, tx).await?;
                        // The connections hold the names for as long as they live.
                        std::future::pending::<()>().await;
                        Ok::<(), Fault>(())
                    };
                    if served.await.is_err() {
                        cosmic_ext_log::warning!(
                            "offer-failed",
                            "Reminders are not offered to other apps"
                        );
                    }
                });
                while let Ok(msg) = rx.recv().await {
                    if out.send(Message::Scrap(msg)).await.is_err() {
                        break;
                    }
                }
                std::future::pending::<()>().await;
            },
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{NaiveDate, NaiveDateTime};
    use reminders_core::model::DueZone;

    const HERE: Tz = chrono_tz::America::New_York;

    fn at(day: u32, hour: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, day)
            .unwrap()
            .and_hms_opt(hour, 0, 0)
            .unwrap()
    }

    fn milk() -> Task {
        let mut t = Task::new("Buy milk");
        t.uid = "a b".into();
        t
    }

    fn times(card: &Card) -> Vec<String> {
        card.parts
            .iter()
            .filter_map(|p| match p {
                Part::DateTimeInput { label, value, .. } => Some(format!("{label} {value}")),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_day_stays_a_day_and_a_time_says_where_its_clock_is() {
        let mut t = milk();
        t.due = Some(Due::Date(at(26, 0).date()));
        assert_eq!(times(&card(&t, "Home", HERE)), ["Due 2026-12-26"]);

        t.due = Some(Due::DateTime(at(26, 19)));
        assert_eq!(
            times(&card(&t, "Home", HERE)),
            ["Due 2026-12-26T19:00:00-05:00[America/New_York]"]
        );

        // Written for Berlin, shown here six hours earlier.
        t.due_zone = Some(DueZone {
            tzid: "Europe/Berlin".into(),
            value: at(27, 1),
            local: at(26, 19),
        });
        assert_eq!(
            times(&card(&t, "Home", HERE)),
            ["Due 2026-12-27T01:00:00+01:00[Europe/Berlin]"]
        );

        t.due_zone = Some(DueZone {
            tzid: "UTC".into(),
            value: at(27, 0),
            local: at(26, 19),
        });
        assert_eq!(times(&card(&t, "Home", HERE)), ["Due 2026-12-27T00:00:00Z"]);
    }

    #[test]
    fn the_box_and_due_of_a_repeating_reminder_name_the_date_it_is_for() {
        let mut t = milk();
        t.due = Some(Due::Date(at(26, 0).date()));
        assert_eq!((action(&t), due_action(&t)), ("done".into(), "due".into()));
        t.repeat = Some(reminders_core::repeat::Repeat::from_rrule("FREQ=WEEKLY"));
        assert_eq!(action(&t), "done:2026-12-26");
        assert_eq!(due_action(&t), "due:2026-12-26");
        t.due = Some(Due::DateTime(at(26, 19)));
        assert_eq!(action(&t), "done:2026-12-26T19:00");
    }

    #[test]
    fn a_cancelled_reminder_is_passed_over() {
        let mut gone = milk();
        gone.status = Status::Cancelled;
        gone.list = "a".into();
        let mut kept = milk();
        kept.list = "b".into();
        assert_eq!(find(&[gone.clone(), kept], "a b").unwrap().list, "b");
        assert!(find(&[gone], "a b").is_none());
    }

    fn day(d: u32) -> When {
        format!("2026-12-{d}").parse().unwrap()
    }

    #[test]
    fn a_picked_day_moves_a_day_and_a_time_is_not_taken_for_one() {
        let mut t = milk();
        assert_eq!(picked(&t, &day(28), HERE), None, "nothing to move");
        t.due = Some(Due::Date(at(26, 0).date()));
        assert_eq!(
            picked(&t, &day(28), HERE),
            Some(Due::Date(at(28, 0).date()))
        );
        let time: When = "2026-12-28T10:00:00Z".parse().unwrap();
        assert_eq!(picked(&t, &time, HERE), None);
    }

    #[test]
    fn a_timed_due_keeps_its_clock_and_its_zone() {
        let mut t = milk();
        t.due = Some(Due::DateTime(at(26, 19)));
        assert_eq!(picked(&t, &day(28), HERE), Some(Due::DateTime(at(28, 19))));
        for (when, here) in [
            ("2026-12-28T09:00:00-05:00[America/New_York]", 9),
            ("2026-12-28T09:00:00-08:00[America/Los_Angeles]", 12),
            ("2026-12-28T14:00:00Z", 9),
        ] {
            let when = when.parse().unwrap();
            assert_eq!(
                picked(&t, &when, HERE),
                Some(Due::DateTime(at(28, here))),
                "{when}"
            );
        }

        // 1:00 on the 27th in Berlin is 19:00 on the 26th here. The card shows Berlin's day, so a day picked
        // there is Berlin's.
        t.due_zone = Some(DueZone {
            tzid: "Europe/Berlin".into(),
            value: at(27, 1),
            local: at(26, 19),
        });
        let moved = picked(&t, &day(29), HERE);
        assert_eq!(moved, Some(Due::DateTime(at(28, 19))));
        // Moved in the window or from a card, the card goes on saying Berlin's clock.
        t.set_due(moved);
        assert_eq!(
            times(&card(&t, "Home", HERE)),
            ["Due 2026-12-29T01:00:00+01:00[Europe/Berlin]"]
        );
    }

    fn titles(tasks: &[Task], query: Query, selected: Option<&str>) -> Vec<String> {
        listed(tasks, &query, selected)
            .iter()
            .map(|t| t.title.clone())
            .collect()
    }

    #[test]
    fn a_list_has_open_reminders_first_the_soonest_due_first() {
        let make = |title: &str, due: Option<u32>, done: bool| {
            let mut t = Task::new(title);
            t.uid = title.into();
            t.due = due.map(|d| Due::Date(at(d, 0).date()));
            t.done = done;
            t
        };
        let mut gone = make("gone", Some(1), false);
        gone.status = Status::Cancelled;
        let mut noted = make("later", Some(29), false);
        noted.notes = "Crème from the shop".into();
        let tasks = [
            make("done", Some(20), true),
            make("undated", None, false),
            noted,
            make("soon", Some(27), false),
            gone,
        ];
        let all = Query::default();
        assert_eq!(
            titles(&tasks, all.clone(), None),
            ["soon", "later", "undated", "done"]
        );
        let limit = Query {
            limit: Some(2),
            ..all.clone()
        };
        assert_eq!(titles(&tasks, limit, None), ["soon", "later"]);
        let words = Query {
            text: Some("shop CREME".into()),
            ..all.clone()
        };
        assert_eq!(titles(&tasks, words, None), ["later"]);
        let selected = Query {
            selected: true,
            ..all.clone()
        };
        assert_eq!(
            titles(&tasks, selected.clone(), Some("undated")),
            ["undated"]
        );
        assert!(titles(&tasks, selected, None).is_empty());
    }

    fn formats(all: &[(&str, &str)]) -> Formats {
        all.iter()
            .map(|(kind, data)| (kind.to_string(), data.as_bytes().to_vec()))
            .collect()
    }

    const VTODO: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VTODO\r\nUID:theirs\r\n\
        SUMMARY:Call the bank\r\nDESCRIPTION:About the card\r\nDUE;VALUE=DATE:20261230\r\nSTATUS:CANCELLED\r\n\
        RELATED-TO:someone\r\nORGANIZER:mailto:a@example.org\r\nATTENDEE:mailto:b@example.org\r\n\
        BEGIN:VALARM\r\nACTION:EMAIL\r\nTRIGGER:-PT1H\r\nATTENDEE:mailto:c@example.org\r\nEND:VALARM\r\n\
        END:VTODO\r\nEND:VCALENDAR\r\n";

    #[test]
    fn a_calendar_makes_a_new_open_reminder_that_writes_to_nobody() {
        let t = incoming(&formats(&[
            ("text/calendar", VTODO),
            ("text/plain", "something else"),
        ]))
        .unwrap();
        assert_eq!(
            (t.title.as_str(), t.notes.as_str()),
            ("Call the bank", "About the card")
        );
        assert_eq!(t.due, Some(Due::Date(at(30, 0).date())));
        assert_ne!(t.uid, "theirs");
        assert!(t.parent.is_none() && t.is_open());
        let written = ical::write_todo(&t);
        for word in ["mailto:", "theirs", "VALARM", "someone"] {
            assert!(!written.contains(word), "{word}: {written}");
        }
        // One with no UID is taken too.
        let bare = VTODO.replace("UID:theirs\r\n", "");
        let t = incoming(&formats(&[("text/calendar", &bare)])).unwrap();
        assert_eq!(t.title, "Call the bank");
    }

    #[test]
    fn text_makes_a_title_of_its_first_line_and_notes_of_the_rest() {
        let made = |all: &[(&str, &str)]| {
            incoming(&formats(all)).map(|t| (t.title.clone(), t.notes.clone()))
        };
        assert_eq!(
            made(&[(
                "text/plain;charset=utf-8",
                "\r\n Buy stamps \r\n\r\nTwenty\r\nblue ones\r\n"
            )])
            .unwrap(),
            ("Buy stamps".into(), "Twenty\nblue ones".into())
        );
        let two = VTODO.replace(
            "END:VTODO\r\n",
            "END:VTODO\r\nBEGIN:VTODO\r\nUID:2\r\nEND:VTODO\r\n",
        );
        let long = "x".repeat(ADD_TEXT + 1);
        for all in [
            &[("text/calendar", two.as_str())][..],
            &[("text/plain", " \n \n")],
            &[("text/plain", &long)],
            &[("image/png", "png")],
        ] {
            assert!(matches!(made(all), Err(Fault::Refused(_))), "{all:.60?}");
        }
    }

    #[test]
    fn an_event_is_refused_and_its_text_is_not_taken_instead() {
        let event = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:e\r\nSUMMARY:Dinner\r\nEND:VEVENT\r\n\
            END:VCALENDAR\r\n";
        for all in [
            &[("text/calendar", event), ("text/plain", "Dinner")][..],
            &[("text/calendar", event)],
        ] {
            let refused = incoming(&formats(all)).map(|t| t.title);
            assert!(
                matches!(&refused, Err(Fault::Refused(why)) if why.contains("event")),
                "{refused:?}"
            );
        }
        // A to-do beside an event is still a reminder.
        let both = VTODO.replace(
            "BEGIN:VTODO",
            "BEGIN:VEVENT\r\nUID:e\r\nEND:VEVENT\r\nBEGIN:VTODO",
        );
        let t = incoming(&formats(&[("text/calendar", &both)])).unwrap();
        assert_eq!(t.title, "Call the bank");
    }
}
