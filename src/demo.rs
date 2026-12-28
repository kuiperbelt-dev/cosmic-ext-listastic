//! Made-up lists for `--demo` and the screenshots. Dates are relative to `now`, so the shapes stay the same.

use chrono::{Duration, NaiveDateTime, NaiveTime};
use reminders_core::repeat::Freq;
use reminders_core::{Caps, Due, MemoryStore, Priority, Repeat, Task, TaskStore};

fn t(h: u32, m: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(h, m, 0).expect("a valid time")
}

pub fn store(now: NaiveDateTime) -> MemoryStore {
    let today = now.date();
    let day = |n: i64| today + Duration::days(n);
    let at = |n: i64, h, m| Due::DateTime(day(n).and_time(t(h, m)));
    let mut s = MemoryStore::new();
    let personal = s.add_list("Personal", Some("#4fc9d8"), "Google", Caps::DATE_ONLY);
    let groceries = s.add_list("Groceries", Some("#6fcf7f"), "Google", Caps::DATE_ONLY);
    let home = s.add_list("Home", Some("#f0a050"), "Nextcloud", Caps::FULL);
    let garden = s.add_list("Garden", Some("#a97be0"), "Nextcloud", Caps::FULL);
    let work = s.add_list("Work", Some("#5b9cf0"), "Microsoft 365", Caps::FULL);

    let mut add = |list: &str, title: &str, f: &dyn Fn(&mut Task)| -> String {
        let mut task = Task::new(title);
        // The same at every start, so a script can name a reminder: `demo-water-the-seedlings`.
        task.uid = format!("demo-{}", title.to_lowercase().replace(' ', "-"));
        task.list = list.to_string();
        f(&mut task);
        let uid = task.uid.clone();
        s.save(&task).expect("the demo list exists");
        uid
    };

    add(&home, "Replace furnace filter", &|t| {
        t.due = Some(at(-1, 18, 0));
        t.repeat = Some(Repeat::every(Freq::Monthly, 3));
    });
    add(&personal, "Call dentist to move cleaning", &|t| {
        t.due = Some(at(0, 9, 0));
        t.priority = Priority::Medium;
        t.flagged = true;
    });
    add(&work, "Send quarterly numbers to Rowan", &|t| {
        t.due = Some(at(0, 11, 30));
        t.notes = "Use the shared sheet, not last month's copy.".into();
    });
    add(&garden, "Water the seedlings", &|t| {
        t.due = Some(at(0, 14, 0));
        t.repeat = Some(Repeat::every(Freq::Daily, 2));
    });
    let shop = add(&groceries, "Pick up groceries", &|t| {
        t.due = Some(Due::Date(day(0)))
    });
    for (i, (name, done)) in [
        ("Oat milk", true),
        ("Eggs", true),
        ("Spinach", true),
        ("Rice", false),
        ("Lemons", false),
        ("Coffee beans", false),
        ("Dish soap", false),
    ]
    .into_iter()
    .enumerate()
    {
        add(&groceries, name, &|t| {
            t.parent = Some(shop.clone());
            t.done = done;
            t.order = Some(i as i64);
        });
    }
    add(&home, "Take recycling to the curb", &|t| {
        t.due = Some(at(0, 20, 0));
        t.priority = Priority::Low;
        t.flagged = true;
        t.repeat = Some(Repeat::on_days(&[chrono::Weekday::Mon]));
    });

    let grout = add(&home, "Regrout the shower", &|t| {
        t.due = Some(at(5, 10, 0));
        t.priority = Priority::High;
        t.flagged = true;
        t.section = Some("Bathroom".into());
        t.notify = Some(0);
        t.notes = "Color: warm gray. Leftover tiles are in the garage, top shelf.".into();
    });
    for (i, (name, due, done)) in [
        ("Buy grout and sealer", None, true),
        ("Rake out old grout", Some(Due::Date(day(3))), false),
        ("Seal after 72 hours", Some(Due::Date(day(8))), false),
        ("Return the tile saw", None, false),
    ]
    .into_iter()
    .enumerate()
    {
        add(&home, name, &|t| {
            t.parent = Some(grout.clone());
            t.due = due;
            t.done = done;
            t.order = Some(i as i64);
            t.section = Some("Bathroom".into());
        });
    }
    add(&home, "Descale the kettle", &|t| {
        t.due = Some(Due::Date(day(12)));
        t.repeat = Some(Repeat::every(Freq::Monthly, 1));
        t.section = Some("Kitchen".into());
    });
    add(&home, "Fix drawer hinge", &|t| {
        t.section = Some("Kitchen".into())
    });
    add(&work, "Review the draft budget", &|t| {
        t.due = Some(Due::Date(day(2)));
        t.priority = Priority::High;
    });
    add(&personal, "Renew library card", &|t| {
        t.due = Some(Due::Date(day(9)))
    });
    add(&garden, "Order tomato stakes", &|t| {
        t.due = Some(Due::Date(day(4)))
    });
    add(&personal, "Book flights for spring", &|t| t.flagged = true);
    add(&work, "File expense report", &|t| {
        t.done = true;
        t.completed = Some(chrono::Utc::now());
    });
    s
}
