use super::*;

/// A computer whose list `local` is `gtasks::a` at the server.
struct Computer {
    extras: Extras,
    base: Option<Shared>,
    lists: Lists,
    /// The date each reminder has in the list.
    dates: BTreeMap<String, NaiveDate>,
}

fn computer(local: &str) -> Computer {
    let mut lists = Lists::default();
    lists.add(local, "gtasks::a", &Caps::DATE_ONLY);
    Computer {
        extras: Extras::default(),
        base: None,
        lists,
        dates: BTreeMap::new(),
    }
}

impl Computer {
    fn exchange(&mut self, drive: &mut Option<Shared>) {
        let out = merge(
            &self.extras,
            self.base.as_ref(),
            drive.as_ref(),
            &self.lists,
            &self.dates,
        );
        self.extras = out.extras;
        self.base = Some(out.base);
        *drive = Some(out.drive);
    }

    /// The extras as they would be written after a person's change.
    fn set(&mut self, text: &str) {
        let id = self.extras.id.take();
        self.extras = Extras::from_text(text);
        self.extras.id = id;
    }

    /// What is kept, without the file's id.
    fn text(&self) -> String {
        let mut all = self.extras.clone();
        all.id = None;
        all.to_text()
    }
}

/// Two computers that have exchanged `text`.
fn both(text: &str) -> (Computer, Computer, Option<Shared>) {
    let (mut a, mut b, mut drive) = (computer("local-a"), computer("local-b"), None);
    a.set(&text.replace("LIST", "local-a"));
    a.exchange(&mut drive);
    b.exchange(&mut drive);
    (a, b, drive)
}

fn series(list: &str, date: &str) -> String {
    format!(
        "task=followed-series:u1\ndue={date}T000000\nrepeat=FREQ=WEEKLY\nsection=Bins\nparent={list}\n\n"
    )
}

#[test]
fn a_time_set_on_one_and_a_flag_on_the_other_arrive_on_both() {
    let (mut a, mut b, mut drive) = both("task=u1\nmade=1\n\n");
    a.set("task=u1\ndue=20270305T093000\nmade=1\n\n");
    b.set("task=u1\nflagged=1\nmade=1\n\n");
    a.exchange(&mut drive);
    b.exchange(&mut drive);
    a.exchange(&mut drive);
    let all = "task=u1\ndue=20270305T093000\nflagged=1\nmade=1\n\n";
    assert_eq!(a.text(), all);
    assert_eq!(b.text(), all);

    // Both moved the date: the one the list has by now counts, though the other is later.
    a.set("task=u1\ndue=20270309T093000\nflagged=1\nmade=1\n\n");
    b.set("task=u1\ndue=20270307T093000\nflagged=1\nmade=1\n\n");
    b.dates.insert("u1".into(), "2027-03-07".parse().unwrap());
    a.exchange(&mut drive);
    b.exchange(&mut drive);
    assert_eq!(
        b.text(),
        "task=u1\ndue=20270307T093000\nflagged=1\nmade=1\n\n"
    );
}

#[test]
fn a_time_cleared_on_one_and_changed_on_the_other_stays() {
    for clearing_first in [true, false] {
        let (mut a, mut b, mut drive) =
            both("task=u1\ndue=20270305T093000\n\ntask=u2\nflagged=1\n\n");
        a.set("task=u2\nflagged=1\n\n");
        b.set("task=u1\ndue=20270305T180000\n\ntask=u2\nflagged=1\n\n");
        if clearing_first {
            a.exchange(&mut drive);
            b.exchange(&mut drive);
            a.exchange(&mut drive);
        } else {
            b.exchange(&mut drive);
            a.exchange(&mut drive);
        }
        let kept = "task=u1\ndue=20270305T180000\n\ntask=u2\nflagged=1\n\n";
        assert_eq!(a.text(), kept, "clearing first: {clearing_first}");
    }
}

#[test]
fn a_series_moved_on_by_both_takes_the_later_date_and_an_ended_one_stays_ended() {
    let start = series("LIST", "20270301");
    let (mut a, mut b, mut drive) = both(&start);
    a.set(&series("local-a", "20270315"));
    b.set(&series("local-b", "20270308"));
    a.exchange(&mut drive);
    b.exchange(&mut drive);
    assert_eq!(b.text(), series("local-b", "20270315"));

    let (mut a, mut b, mut drive) = both(&format!("{start}task=u2\nflagged=1\n\n"));
    a.set("task=u2\nflagged=1\n\n");
    b.set(&format!(
        "{}task=u2\nflagged=1\n\n",
        series("local-b", "20270308")
    ));
    b.exchange(&mut drive);
    a.exchange(&mut drive);
    b.exchange(&mut drive);
    assert_eq!(a.text(), "task=u2\nflagged=1\n\n");
    assert_eq!(b.text(), "task=u2\nflagged=1\n\n");
}

#[test]
fn a_lost_extras_file_deletes_nothing_on_drive_and_an_emptied_one_does() {
    let (mut a, _, mut drive) = both("task=u1\ndue=20270305T093000\n\ntask=u2\nflagged=1\n\n");
    a.extras = Extras::default();
    a.exchange(&mut drive);
    let all = "task=u1\ndue=20270305T093000\n\ntask=u2\nflagged=1\n\n";
    assert_eq!(a.text(), all);
    let written = drive.unwrap().to_text();
    assert!(
        written.contains("09:30") && written.contains("u2"),
        "{written}"
    );

    // Lost, and written anew with one entry before the next exchange.
    let (mut a, mut b, mut drive) = both("task=u1\ndue=20270305T093000\n\n");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extras.txt");
    a.extras = Extras::update(&path, |x| *x = Extras::from_text("task=u9\nflagged=1\n\n")).unwrap();
    a.exchange(&mut drive);
    b.exchange(&mut drive);
    assert_eq!(
        b.text(),
        "task=u1\ndue=20270305T093000\n\ntask=u9\nflagged=1\n\n"
    );

    // The last entry taken out on purpose, through the file.
    let (mut a, mut b, mut drive) = both("task=u1\ndue=20270305T093000\n\n");
    std::fs::write(&path, a.extras.to_text()).unwrap();
    Extras::update(&path, |x| x.forget("u1")).unwrap();
    a.extras = Extras::load(&path).unwrap();
    a.exchange(&mut drive);
    b.exchange(&mut drive);
    assert_eq!(a.text(), "");
    assert_eq!(b.text(), "");
}

#[test]
fn unknown_keys_are_kept_and_a_newer_or_broken_file_is_not_read() {
    let text = r#"{"format":1,"later":{"x":1},"tasks":{"u1":{"date":"2027-03-05","time":"09:30",
        "color":"red","priority":"urgent"}}}"#;
    let mut drive = Some(Shared::parse(text).unwrap());
    let mut a = computer("local-a");
    a.exchange(&mut drive);
    a.set("task=u1\ndue=20270305T180000\n\n");
    a.exchange(&mut drive);
    let written: Value = serde_json::from_str(&drive.unwrap().to_text()).unwrap();
    assert_eq!(written["later"]["x"], 1);
    assert_eq!(written["tasks"]["u1"]["color"], "red");
    assert_eq!(written["tasks"]["u1"]["priority"], "urgent");
    assert_eq!(written["tasks"]["u1"]["time"], "18:00");
    let newer = r#"{"format":2,"tasks":{}}"#;
    assert_eq!(Shared::parse(newer), Err(Unreadable::Newer));
    assert_eq!(Shared::parse("{\"format\":1,"), Err(Unreadable::Broken));
}

#[test]
fn series_and_sections_go_by_the_servers_list_id_and_others_stay_on_drive() {
    let text = r#"{"format":1,
        "series":{"followed-series:z":{"list":"gtasks::z","title":"Far","repeat":"FREQ=DAILY",
            "date":"2027-03-01"}},
        "lists":{"gtasks::z":{"sections":["Zed"]}}}"#;
    let mut drive = Some(Shared::parse(text).unwrap());
    let (mut a, mut b) = (computer("local-a"), computer("local-b"));
    a.set(&format!(
        "{}list=local-a\nsection=Bills\n\nlist=caldav\nsection=Home\n\n",
        series("local-a", "20270301")
    ));
    a.exchange(&mut drive);
    b.exchange(&mut drive);
    assert_eq!(
        b.text(),
        format!(
            "{}list=local-b\nsection=Bills\n\n",
            series("local-b", "20270301")
        )
    );
    let written = drive.unwrap().to_text();
    assert!(
        written.contains("Far") && written.contains("Zed"),
        "{written}"
    );
    assert!(!written.contains("local-") && !written.contains("Home"));
}
