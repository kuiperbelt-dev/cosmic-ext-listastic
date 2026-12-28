//! Shown reminders that EDS has dropped from its list: those of tasks without a start whose alarm is at a fixed
//! time, at each start of the service and each midnight. And tasks that change while they are snoozed.

use super::*;

/// A task with a due date and no start, with an alarm at that moment. EDS has no start for one at a fixed time.
fn due_only(uid: &str, due: DateTime<Utc>, trigger: &str) -> String {
    format!(
        "BEGIN:VTODO\r\nUID:{uid}\r\nDTSTAMP:{now}\r\nSUMMARY:{uid}\r\nDUE:{d}\r\nSTATUS:NEEDS-ACTION\r\nBEGIN:VALARM\r\nX-EVOLUTION-ALARM-UID:{uid}-alarm\r\nACTION:DISPLAY\r\nTRIGGER;{trigger}\r\nEND:VALARM\r\nEND:VTODO\r\n",
        now = stamp(Utc::now()),
        d = stamp(due),
    )
}

fn at_fixed_time(uid: &str, due: DateTime<Utc>) -> String {
    due_only(uid, due, &format!("VALUE=DATE-TIME:{}", stamp(due)))
}

/// Shows the reminders of `uids`, tasks of "Chores", with their cards out of the way.
fn show(rig: &Rig, fake: &Fake, uids: &[&str]) -> DateTime<Utc> {
    let due = Utc::now() + chrono::Duration::seconds(6);
    let chores = source(rig, "Chores");
    for uid in uids {
        rig.client()
            .create_task(&chores, &at_fixed_time(uid, due))
            .unwrap();
    }
    wait_for("the reminders held", CARD, || {
        let past = setting(rig, "reminders-past");
        uids.iter().all(|u| past.contains(&format!("{u}-alarm")))
    });
    fake.next(CARD);
    while fake.posted.recv_timeout(Duration::from_secs(1)).is_ok() {}
    due
}

/// Shows the reminders of `uids` and starts the service again, which makes EDS drop them.
fn dropped_by_eds(rig: &Rig, fake: &Fake, uids: &[&str]) -> (Service, DateTime<Utc>) {
    let mut service = Service::start(rig);
    let due = show(rig, fake, uids);
    assert!(service.stop().success());
    let service = Service::start(rig);
    wait_for("EDS to drop them", Duration::from_secs(10), || {
        !setting(rig, "reminders-past").contains("-alarm")
    });
    (service, due)
}

/// Finishes, removes and moves the tasks named so.
fn change(rig: &Rig, due: DateTime<Utc>) {
    let (c, chores) = (rig.client(), source(rig, "Chores"));
    let done = at_fixed_time("finished", due).replace("NEEDS-ACTION", "COMPLETED");
    c.modify_task(&chores, &done).unwrap();
    c.remove_task(&chores, "removed").unwrap();
    let later = due + chrono::Duration::hours(2);
    c.modify_task(&chores, &at_fixed_time("moved", later))
        .unwrap();
}

#[test]
fn a_task_eds_has_dropped_is_snoozed_over_a_restart_and_returns_once() {
    let rig = Rig::start();
    let fake = Fake::start(&rig.bus);
    let chores = source(&rig, "Chores").uid;
    let (mut service, _) = dropped_by_eds(&rig, &fake, &["water"]);
    let until = Utc::now().timestamp() + 20;
    // Two before the list has answered, as from a card and from the app. When the watcher is just starting a view
    // they are only taken up once the factory goes on.
    let factory = Stopped::factory(&rig);
    std::thread::scope(|s| {
        let (rig, chores) = (&rig, &chores);
        let call = move |until| snooze(rig, &[(chores.as_str(), "water")], until);
        let (a, b) = (
            s.spawn(move || call(until)),
            s.spawn(move || call(until + 3)),
        );
        let asked = Instant::now();
        while log_of(rig).matches("snoozed 0 until").count() < 2
            && asked.elapsed() < Duration::from_secs(1)
        {
            std::thread::sleep(Duration::from_millis(50));
        }
        drop(factory);
        assert_eq!((a.join().unwrap(), b.join().unwrap()), (1, 1));
    });
    assert!(service.stop().success());
    let _service = Service::start(&rig);
    let back = fake.next(Duration::from_secs(60));
    assert_eq!(back.summary, "water");
    assert!(Utc::now().timestamp() >= until);
    assert!(back.body.starts_with("Due "), "{}", back.body);
    fake.none_for(QUIET);
}

#[test]
fn a_snoozed_task_that_is_finished_removed_or_moved_does_not_return() {
    let rig = Rig::start();
    let fake = Fake::start(&rig.bus);
    let chores = source(&rig, "Chores").uid;
    let uids = ["finished", "removed", "moved", "same"];
    let (_service, due) = dropped_by_eds(&rig, &fake, &uids);
    let until = Utc::now().timestamp() + 15;
    let all = uids.map(|u| (chores.as_str(), u));
    assert_eq!(snooze(&rig, &all, until), 4);
    change(&rig, due);
    let back = fake.next(CARD);
    assert_eq!(back.summary, "same");
    assert!(Utc::now().timestamp() >= until);
    fake.none_for(QUIET);
    let held = setting(&rig, "reminders-past") + &setting(&rig, "reminders-snoozed");
    assert_eq!(held.matches("SUMMARY:").count(), 1, "{held}");
    // The moved task's alarm is still to come, so its list is not told of a dismissal.
    let tasks = held_by_the_server(&rig);
    let moved = tasks.iter().find(|t| t.contains("UID:moved")).unwrap();
    assert!(!moved.contains("ACKNOWLEDGED"), "{moved}");
}
