//! Which notification cards a batch of triggered reminders becomes, and what a card's actions do.
//!
//! An event gets a card of its own. Tasks due in the same minute share one card. A reminder that is
//! already on a card replaces that card instead of adding a second one. Card ids belong to one run of
//! the notification daemon, so they are all forgotten when its owner changes.

use std::collections::BTreeMap;

use chrono::{DateTime, Datelike, TimeZone};
use chrono_tz::Tz;

use crate::reminder::{Identity, Kind, Reminder};

pub const CALENDAR_APP: &str = "io.github.prestonbrown.cosmic_ext_calendar";
pub const LISTASTIC_APP: &str = "io.github.prestonbrown.cosmic_ext_listastic";
pub const CALENDAR_BIN: &str = "cosmic-ext-calendar";
pub const LISTASTIC_BIN: &str = "cosmic-ext-listastic";
/// The name the task app shows on its cards.
pub const LISTASTIC_NAME: &str = "Listastic";

/// The click on a COSMIC card: its popup draws no buttons and runs the first action.
pub const OPEN: &str = "default";
pub const DISMISS: &str = "dismiss";
const SNOOZE_PREFIX: &str = "snooze-";

/// Cards remembered at most; the oldest go first. A card the daemon keeps in its history stays
/// clickable, so cards are not forgotten when they expire.
const MAX_CARDS: usize = 256;

/// How times read on a card.
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    pub zone: Tz,
    pub twelve_hour: bool,
}

/// One card to post.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    pub members: Vec<Identity>,
    pub summary: String,
    pub body: String,
    /// Key and label pairs, `default` (open) first.
    pub actions: Vec<(String, String)>,
    /// The app the card belongs to (the `desktop-entry` hint).
    pub app: &'static str,
    /// The command the open action runs.
    pub open: Vec<String>,
}

/// What a card's action asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Open(Vec<String>),
    Snooze(Vec<Identity>, u32),
    Dismiss(Vec<Identity>),
}

/// The cards a batch becomes. `snooze` holds the snooze choices in minutes. Without `calendar`, which
/// says that Calendar is installed, an event's card offers nothing to open.
pub fn plan(
    batch: &[Reminder],
    snooze: &[u32],
    clock: Clock,
    calendar: bool,
    now: i64,
) -> Vec<Spec> {
    let mut specs = Vec::new();
    let mut task_groups: BTreeMap<i64, Vec<&Reminder>> = BTreeMap::new();
    for r in batch {
        match r.kind {
            Kind::Event => specs.push(event_card(r, snooze, clock, calendar, now)),
            Kind::Task => task_groups
                .entry(r.trigger.div_euclid(60))
                .or_default()
                .push(r),
        }
    }
    for group in task_groups.into_values() {
        specs.push(task_card(&group, snooze, clock, now));
    }
    specs
}

fn actions(open_label: Option<&str>, snooze: &[u32]) -> Vec<(String, String)> {
    let mut a = Vec::new();
    if let Some(label) = open_label {
        a.push((OPEN.to_string(), label.to_string()));
    }
    for m in snooze {
        a.push((format!("{SNOOZE_PREFIX}{m}"), format!("Snooze {m} min")));
    }
    a.push((DISMISS.to_string(), "Dismiss".to_string()));
    a
}

fn event_card(r: &Reminder, snooze: &[u32], clock: Clock, calendar: bool, now: i64) -> Spec {
    let summary = if r.summary.trim().is_empty() {
        "Event".to_string()
    } else {
        r.summary.clone()
    };
    let mut lines = vec![when(r.occur_start, r.occur_end, r.all_day, clock, now)];
    if !r.location.trim().is_empty() {
        lines.push(r.location.clone());
    }
    if calendar {
        lines.push("Click to open in Calendar".to_string());
    }
    let start = DateTime::from_timestamp(r.occur_start, 0)
        .map(|d| d.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_default();
    Spec {
        members: vec![r.id.clone()],
        summary,
        body: lines.join("\n"),
        actions: actions(calendar.then_some("Open in Calendar"), snooze),
        app: if calendar {
            CALENDAR_APP
        } else {
            LISTASTIC_APP
        },
        open: if calendar {
            vec![
                CALENDAR_BIN.into(),
                "--show-event".into(),
                r.id.source.clone(),
                r.id.uid.clone(),
                r.id.rid.clone(),
                start,
            ]
        } else {
            Vec::new()
        },
    }
}

fn task_card(group: &[&Reminder], snooze: &[u32], clock: Clock, now: i64) -> Spec {
    let title = |r: &Reminder| {
        if r.summary.trim().is_empty() {
            "Reminder".to_string()
        } else {
            r.summary.clone()
        }
    };
    let (summary, mut lines) = if let [one] = group {
        let due = if one.occur_end > 0 {
            one.occur_end
        } else {
            one.occur_start
        };
        let mut lines = Vec::new();
        if due > 0 {
            lines.push(format!("Due {}", when(due, due, one.all_day, clock, now)));
        }
        (title(one), lines)
    } else {
        const SHOWN: usize = 3;
        let mut lines: Vec<String> = group.iter().take(SHOWN).map(|r| title(r)).collect();
        if group.len() > SHOWN {
            lines.push(format!("and {} more", group.len() - SHOWN));
        }
        (format!("{} reminders due", group.len()), lines)
    };
    lines.push(format!("Click to open in {LISTASTIC_NAME}"));
    let mut open = vec![LISTASTIC_BIN.to_string(), "--show-due".to_string()];
    for r in group {
        open.push(r.id.source.clone());
        open.push(r.id.uid.clone());
    }
    Spec {
        members: group.iter().map(|r| r.id.clone()).collect(),
        summary,
        body: lines.join("\n"),
        actions: actions(Some(&format!("Open in {LISTASTIC_NAME}")), snooze),
        app: LISTASTIC_APP,
        open,
    }
}

/// "10:00 – 11:30" today, "Thu Mar 11, 10:00 – 11:30" on another day, "Today" or "Thu Mar 11" all day.
pub fn when(start: i64, end: i64, all_day: bool, clock: Clock, now: i64) -> String {
    let at = |t: i64| clock.zone.timestamp_opt(t, 0).single();
    let (Some(s), Some(today)) = (at(start), at(now)) else {
        return String::new();
    };
    let same_day = s.date_naive() == today.date_naive();
    let day = if same_day {
        String::new()
    } else if s.year() == today.year() {
        s.format("%a %b %-d").to_string()
    } else {
        s.format("%a %b %-d %Y").to_string()
    };
    if all_day {
        return if same_day { "Today".into() } else { day };
    }
    let time = |d: &DateTime<Tz>| {
        if clock.twelve_hour {
            d.format("%-I:%M %p").to_string()
        } else {
            d.format("%H:%M").to_string()
        }
    };
    let mut text = time(&s);
    if end > start
        && let Some(e) = at(end)
    {
        text = format!("{text} – {}", time(&e));
    }
    if day.is_empty() {
        text
    } else {
        format!("{day}, {text}")
    }
}

struct Card {
    members: Vec<Identity>,
    open: Vec<String>,
}

/// The cards on the current daemon, by the id it gave them.
#[derive(Default)]
pub struct Cards {
    live: BTreeMap<u32, Card>,
    /// Ids in the order they were posted, for the size limit.
    order: Vec<u32>,
}

impl Cards {
    /// The id of a live card that `spec` replaces: one whose reminders are all on `spec`. 0 for none.
    pub fn replaces(&self, spec: &Spec) -> u32 {
        self.live
            .iter()
            // A card without reminders (a sign-in) is never taken over.
            .find(|(_, c)| {
                !c.members.is_empty() && c.members.iter().all(|m| spec.members.contains(m))
            })
            .map(|(id, _)| *id)
            .unwrap_or(0)
    }

    /// Records that `spec` is on screen as `id`. Its reminders leave any other card, so one action
    /// never reaches a reminder twice.
    pub fn record(&mut self, id: u32, spec: &Spec) {
        self.forget(id);
        let mut emptied = Vec::new();
        for (other, card) in &mut self.live {
            let held = card.members.len();
            card.members.retain(|m| !spec.members.contains(m));
            if card.members.is_empty() && held > 0 {
                emptied.push(*other);
            }
        }
        for e in emptied {
            self.forget(e);
        }
        self.live.insert(
            id,
            Card {
                members: spec.members.clone(),
                open: spec.open.clone(),
            },
        );
        self.order.push(id);
        while self.order.len() > MAX_CARDS {
            let oldest = self.order.remove(0);
            self.live.remove(&oldest);
        }
    }

    fn forget(&mut self, id: u32) {
        self.live.remove(&id);
        self.order.retain(|i| *i != id);
    }

    /// The user picked `key` on card `id`. Snooze and dismiss end the card; open leaves it to the
    /// daemon, which closes it.
    pub fn action(&mut self, id: u32, key: &str) -> Option<Effect> {
        let card = self.live.get(&id)?;
        if key == OPEN {
            return Some(Effect::Open(card.open.clone()));
        }
        let effect = if key == DISMISS {
            Effect::Dismiss(card.members.clone())
        } else {
            let minutes: u32 = key.strip_prefix(SNOOZE_PREFIX)?.parse().ok()?;
            Effect::Snooze(card.members.clone(), minutes.clamp(1, 24 * 60))
        };
        self.forget(id);
        Some(effect)
    }

    /// The daemon closed card `id`. An expired card (reason 1) may sit in the daemon's history and
    /// still be clicked, so it is kept.
    pub fn closed(&mut self, id: u32, reason: u32) {
        if reason != 1 {
            self.forget(id);
        }
    }

    /// A new daemon owns the service: the old ids mean nothing now.
    pub fn daemon_changed(&mut self) {
        self.live.clear();
        self.order.clear();
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.live.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reminder::Action;
    use chrono_tz::America::New_York;

    // Thu 2027-03-11 15:00 UTC = 10:00 in New York.
    const TEN: i64 = 1_804_777_200;
    const CLOCK: Clock = Clock {
        zone: New_York,
        twelve_hour: false,
    };

    fn reminder(kind: Kind, uid: &str, summary: &str, trigger: i64) -> Reminder {
        Reminder {
            id: Identity {
                source: "src".into(),
                uid: uid.into(),
                rid: String::new(),
                alarm: "a1".into(),
            },
            kind,
            trigger,
            occur_start: TEN,
            occur_end: TEN + 90 * 60,
            summary: summary.into(),
            location: String::new(),
            all_day: false,
            completed: false,
            canceled: false,
            due: String::new(),
            action: Action::Display,
        }
    }

    #[test]
    fn times_read_as_the_clock_shows_them() {
        assert_eq!(when(TEN, TEN + 5400, false, CLOCK, TEN), "10:00 – 11:30");
        let twelve = Clock {
            twelve_hour: true,
            ..CLOCK
        };
        assert_eq!(
            when(TEN, TEN + 5400, false, twelve, TEN),
            "10:00 AM – 11:30 AM"
        );
        assert_eq!(when(TEN, TEN, false, CLOCK, TEN), "10:00");
        assert_eq!(
            when(TEN, TEN + 5400, false, CLOCK, TEN - 86_400),
            "Thu Mar 11, 10:00 – 11:30"
        );
        assert_eq!(when(TEN, TEN, true, CLOCK, TEN), "Today");
        assert_eq!(when(TEN, TEN, true, CLOCK, TEN - 86_400), "Thu Mar 11");
        assert_eq!(
            when(TEN, TEN, true, CLOCK, TEN - 365 * 86_400),
            "Thu Mar 11 2027"
        );
    }

    #[test]
    fn an_event_offers_nothing_to_open_without_calendar() {
        let event = reminder(Kind::Event, "a", "Standup", TEN - 600);
        let spec = plan(&[event], &[5], CLOCK, false, TEN - 600).remove(0);
        assert_eq!(spec.body, "10:00 – 11:30");
        let keys: Vec<&str> = spec.actions.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["snooze-5", "dismiss"]);
        assert!(spec.open.is_empty());
        assert_eq!(spec.app, LISTASTIC_APP);
    }

    #[test]
    fn each_event_gets_its_own_card_with_open_first() {
        let mut a = reminder(Kind::Event, "a", "Standup", TEN - 600);
        a.location = "Harbor Room".into();
        let b = reminder(Kind::Event, "b", "", TEN - 600);
        let specs = plan(&[a, b], &[5, 10], CLOCK, true, TEN - 600);
        assert_eq!(specs.len(), 2);
        assert_eq!(specs[0].summary, "Standup");
        assert_eq!(
            specs[0].body,
            "10:00 – 11:30\nHarbor Room\nClick to open in Calendar"
        );
        assert_eq!(specs[1].summary, "Event");
        let keys: Vec<&str> = specs[0].actions.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["default", "snooze-5", "snooze-10", "dismiss"]);
        assert_eq!(specs[0].actions[1].1, "Snooze 5 min");
        assert_eq!(specs[0].app, CALENDAR_APP);
        assert_eq!(
            specs[0].open,
            [
                "cosmic-ext-calendar",
                "--show-event",
                "src",
                "a",
                "",
                "2027-03-11T15:00:00Z"
            ]
        );
    }

    #[test]
    fn tasks_due_in_the_same_minute_share_one_card() {
        let t1 = reminder(Kind::Task, "t1", "Water the plants", TEN + 5);
        let t2 = reminder(Kind::Task, "t2", "Call the garage", TEN + 50);
        let t3 = reminder(Kind::Task, "t3", "Later one", TEN + 60);
        let specs = plan(&[t1, t2, t3], &[10], CLOCK, true, TEN);
        assert_eq!(specs.len(), 2);
        assert_eq!(specs[0].summary, "2 reminders due");
        assert_eq!(
            specs[0].body,
            "Water the plants\nCall the garage\nClick to open in Listastic"
        );
        assert_eq!(specs[0].members.len(), 2);
        assert_eq!(
            specs[0].open,
            [
                "cosmic-ext-listastic",
                "--show-due",
                "src",
                "t1",
                "src",
                "t2"
            ]
        );
        assert_eq!(specs[1].summary, "Later one");
        assert_eq!(specs[1].body, "Due 11:30\nClick to open in Listastic");
        assert_eq!(specs[1].app, LISTASTIC_APP);
    }

    #[test]
    fn a_long_group_names_three_and_counts_the_rest() {
        let group: Vec<Reminder> = (0..5)
            .map(|i| reminder(Kind::Task, &format!("t{i}"), &format!("Task {i}"), TEN))
            .collect();
        let spec = &plan(&group, &[], CLOCK, true, TEN)[0];
        assert_eq!(spec.summary, "5 reminders due");
        assert_eq!(
            spec.body,
            "Task 0\nTask 1\nTask 2\nand 2 more\nClick to open in Listastic"
        );
    }

    fn spec_of(r: &[Reminder]) -> Spec {
        plan(r, &[5], CLOCK, true, TEN).remove(0)
    }

    #[test]
    fn a_reminder_already_on_a_card_replaces_it() {
        let a = reminder(Kind::Event, "a", "A", TEN);
        let mut cards = Cards::default();
        let spec = spec_of(std::slice::from_ref(&a));
        assert_eq!(cards.replaces(&spec), 0);
        cards.record(7, &spec);
        // Back from a snooze: same alarm, later trigger.
        let mut again = a.clone();
        again.trigger += 300;
        assert_eq!(cards.replaces(&spec_of(&[again])), 7);
        let other = reminder(Kind::Event, "b", "B", TEN);
        assert_eq!(cards.replaces(&spec_of(&[other])), 0);
    }

    #[test]
    fn a_reminder_moves_off_a_shared_card_it_only_partly_matches() {
        let t1 = reminder(Kind::Task, "t1", "One", TEN);
        let t2 = reminder(Kind::Task, "t2", "Two", TEN);
        let mut cards = Cards::default();
        cards.record(7, &spec_of(&[t1.clone(), t2.clone()]));
        let alone = spec_of(std::slice::from_ref(&t1));
        // Replacing card 7 would take "Two" off the screen.
        assert_eq!(cards.replaces(&alone), 0);
        cards.record(8, &alone);
        assert_eq!(
            cards.action(7, DISMISS),
            Some(Effect::Dismiss(vec![t2.id.clone()]))
        );
        assert_eq!(
            cards.action(8, DISMISS),
            Some(Effect::Dismiss(vec![t1.id.clone()]))
        );
    }

    #[test]
    fn a_card_without_reminders_is_neither_taken_over_nor_forgotten_by_others() {
        let a = reminder(Kind::Event, "a", "A", TEN);
        let mut cards = Cards::default();
        let mut sign_in = spec_of(std::slice::from_ref(&a));
        sign_in.members.clear();
        sign_in.open = vec!["accounts".to_string()];
        cards.record(1, &sign_in);
        let spec = spec_of(std::slice::from_ref(&a));
        assert_eq!(cards.replaces(&spec), 0);
        cards.record(2, &spec);
        assert_eq!(
            cards.action(1, OPEN),
            Some(Effect::Open(vec!["accounts".to_string()]))
        );
    }

    #[test]
    fn actions_map_to_snooze_dismiss_and_open() {
        let a = reminder(Kind::Event, "a", "A", TEN);
        let mut cards = Cards::default();
        let spec = spec_of(std::slice::from_ref(&a));
        cards.record(7, &spec);
        assert_eq!(cards.action(7, OPEN), Some(Effect::Open(spec.open.clone())));
        // COSMIC closes the card after the click: reason 2.
        cards.closed(7, 2);
        assert_eq!(cards.action(7, DISMISS), None);

        cards.record(8, &spec);
        assert_eq!(
            cards.action(8, "snooze-10"),
            Some(Effect::Snooze(vec![a.id.clone()], 10))
        );
        assert_eq!(cards.action(8, DISMISS), None, "a snoozed card is done");

        cards.record(9, &spec);
        assert_eq!(cards.action(9, "snooze-x"), None);
        assert_eq!(cards.action(9, "bogus"), None);
        assert_eq!(cards.action(10, DISMISS), None, "unknown card");
        assert_eq!(cards.action(9, DISMISS), Some(Effect::Dismiss(vec![a.id])));
    }

    #[test]
    fn an_expired_card_stays_clickable_until_the_daemon_changes() {
        let a = reminder(Kind::Event, "a", "A", TEN);
        let mut cards = Cards::default();
        cards.record(7, &spec_of(std::slice::from_ref(&a)));
        cards.closed(7, 1);
        assert!(cards.action(7, OPEN).is_some());
        cards.closed(7, 3);
        assert_eq!(cards.action(7, OPEN), None);
        cards.record(8, &spec_of(&[a]));
        cards.daemon_changed();
        assert_eq!(cards.action(8, OPEN), None);
        assert_eq!(cards.len(), 0);
    }

    #[test]
    fn the_oldest_cards_go_past_the_limit() {
        let mut cards = Cards::default();
        for i in 0..(MAX_CARDS as u32 + 2) {
            let r = reminder(Kind::Event, &format!("e{i}"), "E", TEN);
            cards.record(i + 1, &spec_of(&[r]));
        }
        assert_eq!(cards.len(), MAX_CARDS);
        assert_eq!(cards.action(1, OPEN), None);
        assert!(cards.action(3, OPEN).is_some());
    }
}
