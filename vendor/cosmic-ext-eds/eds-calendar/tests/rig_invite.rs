//! Invitations on the private EDS of `tools/test-eds.sh`: answers and guests on a local calendar, and what
//! EDS sends to a CalDAV server that does the scheduling (`tools/fake-caldav.py`). Nothing is mailed.

mod common;

use std::path::PathBuf;

use common::{ME, Rig, Server, draft, nd, read, serve, source, wait};
use eds_calendar::ical::Reply;
use eds_calendar::invite::lines_of;
use eds_calendar::{CalendarRead, Client, Source};

fn mine(e: &eds_calendar::Event) -> Reply {
    e.attendees
        .iter()
        .find(|p| p.email == ME)
        .expect("invited")
        .reply
}

#[test]
fn an_answer_changes_only_the_users_own_line_and_the_alert_stays() {
    let rig = Rig::start();
    let c = rig.client();
    let list = c.sources().unwrap();
    let work = source(&list, "Work");
    c.answer_event(&work, "review", ME, Reply::Accepted)
        .unwrap();
    let e = read(&c, &list, "Work", (3, 11), (3, 12)).remove(1);
    assert_eq!(e.uid, "review");
    assert_eq!(mine(&e), Reply::Accepted);
    let lena = e
        .attendees
        .iter()
        .find(|p| p.email.starts_with("lena"))
        .unwrap();
    assert_eq!(lena.reply, Reply::Tentative);
    assert_eq!(
        eds_calendar::alarm::editable(&e.alarms),
        [chrono::Duration::minutes(15)]
    );
    assert_eq!(
        c.answer_event(&work, "review", "nobody@example.test", Reply::Accepted)
            .unwrap_err()
            .0,
        "not-invited"
    );
}

#[test]
fn guests_are_set_on_a_new_event_and_changed_later() {
    let rig = Rig::start();
    let c = rig.client();
    let list = c.sources().unwrap();
    let work = source(&list, "Work");
    let d = draft("Lunch", nd(2027, 3, 12, 12, 0), nd(2027, 3, 12, 13, 0));
    let uid = c
        .create_invited_event(&work, &d, ME, &["lena@example.test".into()])
        .unwrap();
    let lunch = || {
        read(&c, &list, "Work", (3, 12), (3, 13))
            .into_iter()
            .find(|e| e.uid == uid)
            .unwrap()
    };
    assert_eq!(lunch().organizer.unwrap().email, ME);
    let people = |e: &eds_calendar::Event| {
        let mut v: Vec<String> = e.attendees.iter().map(|p| p.email.clone()).collect();
        v.sort();
        v
    };
    assert_eq!(people(&lunch()), ["lena@example.test", ME]);
    c.set_guests(&work, &uid, ME, &["priya@example.test".into()])
        .unwrap();
    assert_eq!(people(&lunch()), ["priya@example.test", ME]);
    assert_eq!(
        c.set_guests(&work, &uid, ME, &["x@y\r\nSUMMARY:z".into()])
            .unwrap_err()
            .0,
        "bad-address"
    );
}

fn calendar(c: &Client, s: &Source) -> CalendarRead {
    c.read_calendar(
        s,
        chrono_tz::America::New_York,
        common::utc(2027, 3, 1),
        common::utc(2027, 4, 1),
    )
    .unwrap()
}

fn puts(server: &Server) -> Vec<String> {
    let mut names: Vec<PathBuf> = std::fs::read_dir(server.dir.join("puts"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    names.sort();
    names
        .iter()
        .map(|p| std::fs::read_to_string(p).unwrap())
        .collect()
}

#[test]
fn the_answer_reaches_a_scheduling_server_as_a_put_it_replies_from() {
    let rig = Rig::start();
    let (server, c, s) = serve(&rig);
    let r = wait("event", || {
        let r = calendar(&c, &s);
        (!r.events.is_empty() && r.sends_invitations).then_some(r)
    });
    assert_eq!(r.address, ME);
    c.answer_event(&s, "offsite", ME, Reply::Accepted).unwrap();
    let sent = wait("put", || puts(&server).into_iter().next());
    let lines = lines_of(&sent);
    assert!(
        lines.contains(&format!("ATTENDEE;PARTSTAT=ACCEPTED:mailto:{ME}")),
        "{sent}"
    );
    // SCHEDULE-AGENT=CLIENT would tell the server to send nothing.
    assert!(!sent.contains("SCHEDULE-AGENT"), "{sent}");
}

/// Renames the 22nd of a weekly event that is on the server with `line` in it. Returns what the server was sent.
fn renamed_with(line: impl Fn(&Rig) -> String) -> Vec<String> {
    let rig = Rig::start();
    let event = format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//rig//EN\r\nBEGIN:VEVENT\r\nUID:choir\r\nDTSTAMP:20270301T080000Z\r\n\
SUMMARY:Choir\r\nDTSTART:20270315T150000Z\r\nDTEND:20270315T160000Z\r\nRRULE:FREQ=WEEKLY;COUNT=3\r\n{}\r\n\
END:VEVENT\r\nEND:VCALENDAR\r\n",
        line(&rig)
    );
    let (server, port) = common::caldav(&rig, "choir", &event, &[]);
    let (c, s) = common::dav_source(&rig, "rig-dav", "Server", "Calendar", &port, "");
    let list = [s.clone()];
    let day = wait("event", || {
        let all = read(&c, &list, "Server", (3, 14), (4, 1));
        (all.len() == 3).then(|| all[1].clone())
    });
    let mut d = draft("Rehearsal", day.start, day.start + day.duration);
    d.zone = chrono_tz::UTC;
    c.modify_event(&s, &day, eds_calendar::Scope::This, &d)
        .unwrap();
    let mut puts: Vec<PathBuf> = std::fs::read_dir(server.dir.join("puts"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    puts.sort();
    let unfolded = |p: &PathBuf| std::fs::read_to_string(p).unwrap().replace("\r\n ", "");
    puts.iter().map(unfolded).collect()
}

#[test]
fn a_file_here_that_a_shared_event_links_to_is_not_sent() {
    let sent = renamed_with(|rig| {
        let file = rig.dir.join("secret.txt");
        std::fs::write(&file, "MADE-UP-SECRET").unwrap();
        // EDS takes the backslash out.
        format!("ATTACH:f\\ile://localhost{}", file.display())
    });
    assert!(sent.last().unwrap().contains("SUMMARY:Rehearsal"));
    // The file's content in base64.
    let secret = "TUFERS1VUC1TRUNSRVQ";
    assert!(sent.iter().all(|put| !put.contains(secret)), "{sent:?}");
}

#[test]
fn a_file_stored_in_an_event_is_still_in_it_after_an_edit() {
    let sent = renamed_with(|_| {
        "ATTACH;FILENAME=no te.txt;ENCODING=BASE64;VALUE=BINARY:UkVBTC1GSUxF".into()
    });
    let last = sent.last().unwrap();
    assert!(last.contains("SUMMARY:Rehearsal"));
    // Once in the series, once in the changed day.
    assert_eq!(last.matches(":UkVBTC1GSUxF").count(), 2, "{last}");
}
