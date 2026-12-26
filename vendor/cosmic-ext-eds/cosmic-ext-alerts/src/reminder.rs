//! One alarm that EDS's reminder watcher handed over, as plain data, and which of them get a card.

use eds_calendar::text::{split_line, unescape, unfold};

/// Which alarm of which occurrence: the fields EDS's watcher compares to find a reminder in its shared
/// past and snoozed lists, without the trigger time (a snooze moves that).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Identity {
    pub source: String,
    pub uid: String,
    /// The component's RECURRENCE-ID, else the alarm instance's; empty for a single event.
    pub rid: String,
    pub alarm: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Event,
    Task,
}

/// The VALARM's ACTION.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Display,
    Audio,
    Email,
    Procedure,
    /// No ACTION, an unknown one, or no VALARM with the instance's alarm UID.
    Other,
    /// The component text had no VALARM with the instance's alarm UID.
    NotFound,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reminder {
    pub id: Identity,
    pub kind: Kind,
    /// Unix seconds: when the alarm fires, and the occurrence it belongs to.
    pub trigger: i64,
    pub occur_start: i64,
    pub occur_end: i64,
    pub summary: String,
    pub location: String,
    pub all_day: bool,
    pub completed: bool,
    pub canceled: bool,
    /// A task's DUE as its component has it, with the time zone's name; empty without one. Another text
    /// means the task was moved.
    pub due: String,
    pub action: Action,
}

/// What the watcher's EReminderData holds, read out on the EDS thread.
#[derive(Debug, Clone, Default)]
pub struct RawReminder {
    pub source: String,
    pub alarm_uid: String,
    pub instance_rid: String,
    pub trigger: i64,
    pub occur_start: i64,
    pub occur_end: i64,
    /// The component as iCalendar text (one VEVENT or VTODO).
    pub component: String,
}

impl Reminder {
    /// The fields the component alone gives; None as for `from_raw`.
    pub fn from_component(text: &str) -> Option<Reminder> {
        Reminder::from_raw(&RawReminder {
            component: text.into(),
            ..RawReminder::default()
        })
    }

    /// None when the text holds no VEVENT or VTODO.
    pub fn from_raw(raw: &RawReminder) -> Option<Reminder> {
        let mut kind = None;
        let mut in_alarm = false;
        let (mut uid, mut rid, mut summary, mut location) =
            (String::new(), String::new(), String::new(), String::new());
        let (mut all_day, mut completed, mut canceled) = (false, false, false);
        let mut due = String::new();
        let mut action = Action::NotFound;
        let mut alarm_uid = String::new();
        let mut alarm_action = Action::Other;
        for line in unfold(&raw.component) {
            let Some((name, params, value)) = split_line(&line) else {
                continue;
            };
            let value_upper = value.trim().to_ascii_uppercase();
            match name.as_str() {
                "BEGIN" => match value_upper.as_str() {
                    "VEVENT" if kind.is_none() => kind = Some(Kind::Event),
                    "VTODO" if kind.is_none() => kind = Some(Kind::Task),
                    "VALARM" => {
                        in_alarm = true;
                        alarm_uid.clear();
                        alarm_action = Action::Other;
                    }
                    _ => {}
                },
                "END" if value_upper == "VALARM" => {
                    in_alarm = false;
                    if alarm_uid == raw.alarm_uid {
                        action = alarm_action;
                    }
                }
                "END" => {}
                "X-EVOLUTION-ALARM-UID" if in_alarm => alarm_uid = value.trim().to_string(),
                "ACTION" if in_alarm => {
                    alarm_action = match value_upper.as_str() {
                        "DISPLAY" => Action::Display,
                        "AUDIO" => Action::Audio,
                        "EMAIL" => Action::Email,
                        "PROCEDURE" => Action::Procedure,
                        _ => Action::Other,
                    }
                }
                _ if in_alarm || kind.is_none() => {}
                "UID" => uid = value.trim().to_string(),
                "RECURRENCE-ID" => rid = value.trim().to_string(),
                "SUMMARY" => summary = unescape(value),
                "LOCATION" => location = unescape(value),
                "STATUS" => {
                    completed = value_upper == "COMPLETED";
                    canceled = value_upper == "CANCELLED";
                }
                "DUE" => {
                    let zone = params.iter().find(|(k, _)| k == "TZID");
                    let zone = zone.map_or("", |(_, v)| v.as_str());
                    due = format!("{zone}:{}", value.trim());
                }
                "DTSTART" => {
                    all_day = params
                        .iter()
                        .any(|(k, v)| k == "VALUE" && v.eq_ignore_ascii_case("DATE"))
                        || value.trim().len() == 8
                }
                _ => {}
            }
        }
        let kind = kind?;
        if rid.is_empty() {
            rid = raw.instance_rid.clone();
        }
        Some(Reminder {
            id: Identity {
                source: raw.source.clone(),
                uid,
                rid,
                alarm: raw.alarm_uid.clone(),
            },
            kind,
            trigger: raw.trigger,
            occur_start: raw.occur_start,
            occur_end: raw.occur_end,
            summary,
            location,
            all_day,
            completed,
            canceled,
            due,
            action,
        })
    }
}

/// The two EDS settings (`org.gnome.evolution-data-server.calendar`) that evolution-alarm-notify honors
/// before it shows a reminder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Filters {
    pub completed_tasks: bool,
    pub past_events: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Show,
    /// Not shown and dismissed in EDS, as evolution-alarm-notify does.
    Drop,
}

const DAY: i64 = 24 * 60 * 60;

/// Whether a triggered reminder gets a card. Mirrors `e_alarm_notify_process` in EDS: completed tasks
/// and email alarms are dropped; an occurrence that ended before today whose alarm was also due before
/// today is dropped unless it comes back from a snooze. Days are UTC days, as there.
pub fn verdict(r: &Reminder, snoozed: bool, filters: Filters, now: i64) -> Verdict {
    if r.kind == Kind::Task && r.completed && !filters.completed_tasks {
        return Verdict::Drop;
    }
    match r.action {
        Action::Email | Action::Other => return Verdict::Drop,
        Action::Display | Action::Audio | Action::Procedure | Action::NotFound => {}
    }
    if !snoozed && !filters.past_events {
        let occurrence = if r.occur_end > 0 {
            r.occur_end
        } else {
            r.occur_start
        };
        let day = |t: i64| t.div_euclid(DAY);
        if day(occurrence) < day(now) && day(r.trigger) < day(now) {
            return Verdict::Drop;
        }
    }
    Verdict::Show
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVENT: &str = "BEGIN:VEVENT\r\nUID:ev-1\r\nSUMMARY:Design review\\, room 2\r\nLOCATION:Harbor Room\r\nDTSTART;TZID=America/New_York:20270311T100000\r\nBEGIN:VALARM\r\nX-EVOLUTION-ALARM-UID:a-email\r\nACTION:EMAIL\r\nTRIGGER:-PT1H\r\nEND:VALARM\r\nBEGIN:VALARM\r\nX-EVOLUTION-ALARM-UID:a-display\r\nACTION:DISPLAY\r\nTRIGGER:-PT15M\r\nSUMMARY:not the event title\r\nEND:VALARM\r\nEND:VEVENT\r\n";

    fn raw(component: &str, alarm: &str) -> RawReminder {
        RawReminder {
            source: "src-1".into(),
            alarm_uid: alarm.into(),
            instance_rid: String::new(),
            trigger: 1_000,
            occur_start: 2_000,
            occur_end: 3_000,
            component: component.into(),
        }
    }

    #[test]
    fn an_event_alarm_reads_its_title_place_and_the_action_of_its_own_valarm() {
        let r = Reminder::from_raw(&raw(EVENT, "a-display")).unwrap();
        assert_eq!(r.kind, Kind::Event);
        assert_eq!(r.summary, "Design review, room 2");
        assert_eq!(r.location, "Harbor Room");
        assert_eq!(r.action, Action::Display);
        assert!(!r.all_day);
        assert_eq!(
            r.id,
            Identity {
                source: "src-1".into(),
                uid: "ev-1".into(),
                rid: String::new(),
                alarm: "a-display".into()
            }
        );
        assert_eq!(
            Reminder::from_raw(&raw(EVENT, "a-email")).unwrap().action,
            Action::Email
        );
        assert_eq!(
            Reminder::from_raw(&raw(EVENT, "gone")).unwrap().action,
            Action::NotFound
        );
    }

    #[test]
    fn a_task_reads_completion_and_a_moved_occurrence_keeps_its_recurrence_id() {
        let todo = "BEGIN:VTODO\r\nUID:t-1\r\nRECURRENCE-ID:20270310T140000Z\r\nSUMMARY:Pay the bill\r\nSTATUS:COMPLETED\r\nDTSTART;VALUE=DATE:20270310\r\nEND:VTODO\r\n";
        let r = Reminder::from_raw(&raw(todo, "x")).unwrap();
        assert_eq!(r.kind, Kind::Task);
        assert!(r.completed);
        assert!(r.all_day);
        assert_eq!(r.id.rid, "20270310T140000Z");
    }

    #[test]
    fn an_occurrence_of_a_series_takes_the_instance_rid() {
        let mut x = raw(EVENT, "a-display");
        x.instance_rid = "20270312T150000Z".into();
        assert_eq!(Reminder::from_raw(&x).unwrap().id.rid, "20270312T150000Z");
    }

    #[test]
    fn text_without_a_component_is_not_a_reminder() {
        assert_eq!(
            Reminder::from_raw(&raw("BEGIN:VJOURNAL\r\nEND:VJOURNAL\r\n", "a")),
            None
        );
    }

    fn base() -> Reminder {
        Reminder::from_raw(&raw(EVENT, "a-display")).unwrap()
    }

    // 2027-03-07 00:00 UTC.
    const TODAY: i64 = 1_804_377_600;

    #[test]
    fn completed_tasks_and_email_alarms_are_dropped() {
        let f = Filters::default();
        let now = TODAY + 3600;
        let mut r = base();
        r.trigger = now;
        r.occur_start = now;
        r.occur_end = now;
        assert_eq!(verdict(&r, false, f, now), Verdict::Show);
        r.kind = Kind::Task;
        r.completed = true;
        assert_eq!(verdict(&r, false, f, now), Verdict::Drop);
        let shown = Filters {
            completed_tasks: true,
            ..f
        };
        assert_eq!(verdict(&r, false, shown, now), Verdict::Show);
        let mut e = base();
        e.trigger = now;
        e.occur_end = now;
        e.action = Action::Email;
        assert_eq!(verdict(&e, false, f, now), Verdict::Drop);
        e.action = Action::NotFound;
        assert_eq!(verdict(&e, false, f, now), Verdict::Show);
    }

    #[test]
    fn an_occurrence_over_before_today_is_dropped_unless_snoozed_or_asked_for() {
        let f = Filters::default();
        let now = TODAY + 10 * 3600;
        let mut r = base();
        r.trigger = TODAY - 5 * 3600;
        r.occur_start = TODAY - 4 * 3600;
        r.occur_end = TODAY - 3 * 3600;
        assert_eq!(verdict(&r, false, f, now), Verdict::Drop);
        assert_eq!(verdict(&r, true, f, now), Verdict::Show);
        let past = Filters {
            past_events: true,
            ..f
        };
        assert_eq!(verdict(&r, false, past, now), Verdict::Show);
        // Ends today: shown even though the alarm was due yesterday.
        r.occur_end = TODAY + 60;
        assert_eq!(verdict(&r, false, f, now), Verdict::Show);
        // Due today, for an occurrence that ended yesterday (an alarm long after the end).
        r.occur_end = TODAY - 60;
        r.trigger = TODAY + 60;
        assert_eq!(verdict(&r, false, f, now), Verdict::Show);
    }
}
