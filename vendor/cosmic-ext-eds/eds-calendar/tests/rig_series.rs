//! Repeating events with an end, extra dates or instances in another zone, on the private EDS of
//! `tools/test-eds.sh`. Run with `tools/test-eds.sh test`.

mod common;

use chrono::NaiveDateTime;
use common::gym::remote;
use common::{Rig, draft, nd, read, source};
use eds_calendar::{Client, Event, Repeat, Scope, Source};

/// Wednesdays at 9:00 from 3 March to 24 March 2027 (New York changes its clocks on 14 March).
const ENDING: &str = "BEGIN:VEVENT\r\nUID:series@rig\r\nDTSTAMP:20270301T080000Z\r\nSUMMARY:Series\r\n\
DTSTART;TZID=America/New_York:20270303T090000\r\nDTEND;TZID=America/New_York:20270303T093000\r\n\
RRULE:FREQ=WEEKLY;UNTIL=20270324T130000Z\r\nEND:VEVENT\r\n";

fn setup(rig: &Rig, text: &str) -> (Client, Vec<Source>) {
    let c = rig.client();
    let list = c.sources().unwrap();
    c.create_event_text(&source(&list, "Work"), text).unwrap();
    (c, list)
}

fn series(c: &Client, list: &[Source]) -> Vec<Event> {
    let mut v: Vec<Event> = read(c, list, "Work", (3, 1), (4, 15))
        .into_iter()
        .filter(|e| e.summary.starts_with("Series"))
        .collect();
    v.sort_by_key(|e| e.start);
    v
}

fn days(c: &Client, list: &[Source]) -> Vec<NaiveDateTime> {
    series(c, list).iter().map(|e| e.start).collect()
}

fn at(day: u32, h: u32) -> NaiveDateTime {
    nd(2027, 3, day, h, 0)
}

#[test]
fn a_series_with_an_end_keeps_its_last_occurrence_when_moved_and_comes_back() {
    let rig = Rig::start();
    let (c, list) = setup(&rig, ENDING);
    let work = source(&list, "Work");
    let before = days(&c, &list);
    assert_eq!(before, [at(3, 9), at(10, 9), at(17, 9), at(24, 9)]);
    let mut d = draft("Series", at(11, 11), nd(2027, 3, 11, 11, 30));
    d.repeat = Repeat::Unchanged;
    let second = series(&c, &list).remove(1);
    let saved = c
        .modify_event_saving(&work, &second, Scope::All, &d)
        .unwrap()
        .unwrap();
    assert_eq!(
        days(&c, &list),
        [at(4, 11), at(11, 11), at(18, 11), at(25, 11)]
    );
    c.restore_event(&work, &saved).unwrap();
    assert_eq!(days(&c, &list), before);
    // This and following from the third one.
    let mut d = draft("Series", at(18, 11), nd(2027, 3, 18, 11, 30));
    d.repeat = Repeat::Unchanged;
    let third = series(&c, &list).remove(2);
    let saved = c
        .modify_event_saving(&work, &third, Scope::Following, &d)
        .unwrap()
        .unwrap();
    assert_eq!(
        days(&c, &list),
        [at(3, 9), at(10, 9), at(18, 11), at(25, 11)]
    );
    c.restore_event(&work, &saved).unwrap();
    assert_eq!(days(&c, &list), before);
}

#[test]
fn a_series_that_stops_repeating_leaves_the_edited_day_alone_and_comes_back() {
    let rig = Rig::start();
    let (c, list) = setup(&rig, ENDING);
    let work = source(&list, "Work");
    // The first day is deleted and the last one moved to 25 March.
    c.remove_event(&work, &series(&c, &list)[0], Scope::This)
        .unwrap();
    let last = series(&c, &list).remove(2);
    c.modify_event(
        &work,
        &last,
        Scope::This,
        &draft("Series moved", at(25, 15), at(25, 16)),
    )
    .unwrap();
    let before = days(&c, &list);
    assert_eq!(before, [at(10, 9), at(17, 9), at(25, 15)]);
    let mut d = draft("Series", at(17, 9), nd(2027, 3, 17, 9, 30));
    d.repeat = Repeat::Never;
    let shown = series(&c, &list).remove(1);
    let saved = c
        .modify_event_saving(&work, &shown, Scope::All, &d)
        .unwrap()
        .unwrap();
    assert_eq!(days(&c, &list), [at(17, 9)]);
    assert!(!series(&c, &list)[0].repeats);
    c.restore_event(&work, &saved).unwrap();
    assert_eq!(days(&c, &list), before);
}

#[test]
fn an_instance_moved_to_another_zone_is_changed_and_removed_as_itself() {
    let abroad = "BEGIN:VEVENT\r\nUID:series@rig\r\nDTSTAMP:20270301T080000Z\r\nSUMMARY:Series abroad\r\n\
RECURRENCE-ID;TZID=America/New_York:20270310T090000\r\n\
DTSTART;TZID=America/Los_Angeles:20270310T080000\r\nDTEND;TZID=America/Los_Angeles:20270310T083000\r\nEND:VEVENT\r\n";
    let rig = Rig::start();
    let c = rig.client();
    let list = c.sources().unwrap();
    let both = eds_calendar::Saved {
        components: vec![ENDING.into(), abroad.into()],
        ..Default::default()
    };
    c.restore_event(&source(&list, "Work"), &both).unwrap();
    let work = source(&list, "Work");
    let shown = series(&c, &list);
    // 8:00 in Los Angeles is 11:00 in New York; the slot at 9:00 is not shown next to it.
    let utc: Vec<String> = shown
        .iter()
        .map(|e| e.start_utc().format("%d %H:%M").to_string())
        .collect();
    assert_eq!(utc, ["03 14:00", "10 16:00", "17 13:00", "24 13:00"]);
    let saved = c
        .remove_event_saving(&work, &shown[1], Scope::This)
        .unwrap();
    assert_eq!(days(&c, &list), [at(3, 9), at(17, 9), at(24, 9)]);
    c.restore_event(&work, &saved).unwrap();
    assert_eq!(series(&c, &list).len(), 4);
    assert_eq!(series(&c, &list)[1].summary, "Series abroad");
}

#[test]
fn removing_one_extra_date_keeps_the_others() {
    let text = "BEGIN:VEVENT\r\nUID:series@rig\r\nDTSTAMP:20270301T080000Z\r\nSUMMARY:Series\r\n\
DTSTART;TZID=America/New_York:20270303T090000\r\nDTEND;TZID=America/New_York:20270303T093000\r\n\
RDATE;TZID=America/New_York:20270305T090000,20270309T090000\r\nEND:VEVENT\r\n";
    let rig = Rig::start();
    let (c, list) = setup(&rig, text);
    let work = source(&list, "Work");
    let shown = series(&c, &list);
    assert_eq!(days(&c, &list), [at(3, 9), at(5, 9), at(9, 9)]);
    c.remove_event(&work, &shown[1], Scope::This).unwrap();
    assert_eq!(days(&c, &list), [at(3, 9), at(9, 9)]);
}

/// Every day at 9:00 from 8 March 2027.
const DAILY: &str = "BEGIN:VEVENT\r\nUID:daily@rig\r\nDTSTAMP:20270301T080000Z\r\nSUMMARY:Series\r\n\
DTSTART;TZID=America/New_York:20270308T090000\r\nDTEND;TZID=America/New_York:20270308T093000\r\n\
RRULE:FREQ=DAILY\r\nEND:VEVENT\r\n";

/// [`DAILY`] with the 10th renamed "Series ten" and the 11th "Series eleven", both moved to 15:00.
fn two_changed(rig: &Rig) -> (Client, Vec<Source>) {
    let (c, list) = setup(rig, DAILY);
    let work = source(&list, "Work");
    for (day, title) in [(10, "Series ten"), (11, "Series eleven")] {
        let one = series(&c, &list)
            .into_iter()
            .find(|e| e.start == at(day, 9))
            .unwrap();
        let mut d = draft(title, at(day, 15), nd(2027, 3, day, 15, 30));
        d.repeat = Repeat::Unchanged;
        c.modify_event(&work, &one, Scope::This, &d).unwrap();
    }
    (c, list)
}

/// The titles and starts up to 13 March.
fn first_days(c: &Client, list: &[Source]) -> Vec<(String, NaiveDateTime)> {
    series(c, list)
        .into_iter()
        .filter(|e| e.start < at(14, 0))
        .map(|e| (e.summary, e.start))
        .collect()
}

fn named(rows: &[(&str, u32, u32)]) -> Vec<(String, NaiveDateTime)> {
    rows.iter()
        .map(|(title, day, hour)| (title.to_string(), at(*day, *hour)))
        .collect()
}

/// The whole series a day later, under `rule`.
fn a_day_later(c: &Client, list: &[Source], rule: Repeat) -> Result<(), eds_calendar::Error> {
    let first = series(c, list).remove(0);
    let mut d = draft("Series", at(9, 9), nd(2027, 3, 9, 9, 30));
    d.repeat = rule;
    c.modify_event(&source(list, "Work"), &first, Scope::All, &d)
}

#[test]
fn a_moved_series_keeps_changed_days_that_follow_each_other() {
    let rig = Rig::start();
    let (c, list) = two_changed(&rig);
    a_day_later(&c, &list, Repeat::Unchanged).unwrap();
    assert_eq!(
        first_days(&c, &list),
        named(&[
            ("Series", 9, 9),
            ("Series", 10, 9),
            ("Series ten", 11, 15),
            ("Series eleven", 12, 15),
            ("Series", 13, 9),
        ])
    );
}

#[test]
fn a_moved_series_with_a_new_end_keeps_the_changed_day_it_still_has() {
    let rig = Rig::start();
    let (c, list) = two_changed(&rig);
    // Through the 11th in New York, so the 12th is gone.
    let rule = Repeat::Other("FREQ=DAILY;UNTIL=20270312T045959Z".into());
    a_day_later(&c, &list, rule).unwrap();
    assert_eq!(
        first_days(&c, &list),
        named(&[("Series", 9, 9), ("Series", 10, 9), ("Series ten", 11, 15)])
    );
}

#[test]
fn a_write_that_fails_half_way_leaves_the_series_as_it_was() {
    let rig = Rig::start();
    let (c, list) = two_changed(&rig);
    let before = first_days(&c, &list);
    // The two moved days, the removal of the first one's old place and the series: each fails in turn.
    for nth in 1..=4 {
        rig.fail_write(nth);
        assert!(a_day_later(&c, &list, Repeat::Unchanged).is_err(), "{nth}");
        assert_eq!(first_days(&c, &list), before, "{nth}");
    }
}

/// Two Wednesdays; both deleted, or the second with every later one after the first was. Nothing is left that no window
/// shows, and an Undo brings the last day back.
#[test]
fn a_series_without_a_day_left_is_gone() {
    let text = ENDING.replace("20270324T130000Z", "20270310T140000Z");
    let rig = Rig::start();
    let (c, list) = setup(&rig, &text);
    let work = source(&list, "Work");
    let stored = || c.snapshot_event(&work, "series@rig").unwrap().components;
    let [first, second] = &series(&c, &list)[..] else {
        panic!("two days");
    };
    let saved = c.remove_event_saving(&work, first, Scope::This).unwrap();
    let before = stored();
    assert_eq!(days(&c, &list), [at(10, 9)]);
    for scope in [Scope::This, Scope::Following] {
        let last = c.remove_event_saving(&work, second, scope).unwrap();
        assert_eq!(stored(), [""; 0], "{scope:?}");
        c.restore_event(&work, &last).unwrap();
        assert_eq!(days(&c, &list), [at(10, 9)], "{scope:?}");
        assert_eq!(common::gym::plain(&stored()), common::gym::plain(&before));
    }
    c.restore_event(&work, &saved).unwrap();
    c.remove_event(&work, first, Scope::This).unwrap();
    let mut d = draft("Series later", at(10, 15), at(10, 16));
    d.repeat = Repeat::Unchanged;
    c.modify_event(&work, second, Scope::This, &d).unwrap();
    let changed = series(&c, &list).remove(0);
    c.remove_event(&work, &changed, Scope::This).unwrap();
    assert_eq!(stored(), [""; 0]);
}

#[test]
fn a_changed_day_that_is_deleted_is_skipped_in_the_zone_of_its_series() {
    let rig = Rig::start();
    let (c, list) = two_changed(&rig);
    let work = source(&list, "Work");
    let skipped = || -> Vec<String> {
        let text = c
            .snapshot_event(&work, "daily@rig")
            .unwrap()
            .components
            .concat();
        text.lines()
            .filter(|l| l.starts_with("EXDATE"))
            .map(str::to_string)
            .collect()
    };
    let ten = series(&c, &list)
        .into_iter()
        .find(|e| e.summary == "Series ten")
        .unwrap();
    let before = c.snapshot_event(&work, "daily@rig").unwrap().components;
    let saved = c.remove_event_saving(&work, &ten, Scope::This).unwrap();
    assert_eq!(skipped(), ["EXDATE;TZID=America/New_York:20270310T090000"]);
    c.restore_event(&work, &saved).unwrap();
    let after = c.snapshot_event(&work, "daily@rig").unwrap().components;
    assert_eq!(common::gym::plain(&after), common::gym::plain(&before));
}

/// Every fourth Wednesday and Saturday 13 March, from which on all are an hour later. A window reads the days it shows
/// and a week on each side.
fn an_extra_date_an_hour_later(c: &Client, list: &[Source], calendar: &str) {
    let text = ENDING
        .replace(
            "FREQ=WEEKLY;UNTIL=20270324T130000Z",
            "FREQ=WEEKLY;INTERVAL=4;UNTIL=20270601T035959Z",
        )
        .replace(
            "END:VEVENT",
            "RDATE;TZID=America/New_York:20270313T090000\r\nEND:VEVENT",
        );
    let place = source(list, calendar);
    c.create_event_text(&place, &text).unwrap();
    let within = |from, to| {
        let all = read(c, list, calendar, from, to).into_iter();
        let mut all: Vec<Event> = all.filter(|e| e.summary.starts_with("Series")).collect();
        all.sort_by_key(|e| e.start);
        all
    };
    let starts = |from, to| -> Vec<NaiveDateTime> {
        let all = within(from, to);
        all.iter().map(|e| e.start).collect()
    };
    let (all, alone) = (((3, 1), (5, 1)), ((3, 6), (3, 21)));
    let april = |hour| nd(2027, 4, 28, hour, 0);
    let before = [at(3, 9), at(13, 9), at(31, 9), april(9)];
    assert_eq!(starts(all.0, all.1), before);
    let extra = within(alone.0, alone.1).remove(0);
    let mut d = draft("Series later", at(13, 10), nd(2027, 3, 13, 10, 30));
    d.repeat = Repeat::Unchanged;
    let saved = c
        .modify_event_saving(&place, &extra, Scope::Following, &d)
        .unwrap()
        .unwrap();
    let seen = within(alone.0, alone.1);
    assert_eq!(seen.len(), 1);
    let one = (seen[0].start, seen[0].summary.as_str());
    assert_eq!(one, (at(13, 10), "Series later"));
    assert_eq!(starts((3, 24), (4, 8)), [at(31, 10)]);
    let after = [at(3, 9), at(13, 10), at(31, 10), april(10)];
    assert_eq!(starts(all.0, all.1), after);
    c.restore_event(&place, &saved).unwrap();
    assert_eq!(starts(all.0, all.1), before);
    assert_eq!(starts(alone.0, alone.1), [at(13, 9)]);
    let first = within(all.0, all.1).remove(0);
    c.remove_event(&place, &first, Scope::All).unwrap();
}

#[test]
fn an_extra_date_with_the_later_ones_is_still_shown_in_its_own_week() {
    let rig = Rig::start();
    let c = rig.client();
    an_extra_date_an_hour_later(&c, &c.sources().unwrap(), "Work");
}

#[test]
fn servers_take_an_extra_date_that_stays_in_the_old_series() {
    let place = remote();
    let list = place.client.sources().unwrap();
    for places in [None, Some("drop"), Some("refuse")] {
        for etag in [true, false] {
            if let Some(places) = places {
                place.control("places", Some(places));
            }
            if !etag {
                place.control("noetag", Some(""));
            }
            println!("places {places:?}, etag {etag}");
            an_extra_date_an_hour_later(&place.client, &list, &place.source.name);
            if places.is_some() {
                place.control("places", None);
            }
            if !etag {
                place.control("noetag", None);
            }
        }
    }
}

/// The first Wednesday is skipped, and from the second one on it is every day.
#[test]
fn a_new_rule_brings_no_skipped_day_before_it_back() {
    let text = ENDING.replace(
        "END:VEVENT",
        "EXDATE;TZID=America/New_York:20270303T090000\r\nEND:VEVENT",
    );
    let rig = Rig::start();
    let (c, list) = setup(&rig, &text);
    let work = source(&list, "Work");
    let before = days(&c, &list);
    assert_eq!(before, [at(10, 9), at(17, 9), at(24, 9)]);
    let mut d = draft("Series", at(10, 9), nd(2027, 3, 10, 9, 30));
    d.repeat = Repeat::Other("FREQ=DAILY;COUNT=3".into());
    let saved = c
        .modify_event_saving(&work, &series(&c, &list)[0], Scope::Following, &d)
        .unwrap()
        .unwrap();
    assert_eq!(days(&c, &list), [at(10, 9), at(11, 9), at(12, 9)]);
    c.restore_event(&work, &saved).unwrap();
    assert_eq!(days(&c, &list), before);
}
