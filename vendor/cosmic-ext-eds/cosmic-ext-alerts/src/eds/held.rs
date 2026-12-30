//! What EDS holds: the lists of past (shown, not dismissed) and snoozed reminders, and taking reminders out of
//! them or putting them in.

use eds_calendar::attach::sends_files;

use super::*;

/// How long the end of the service waits for the last dismissals to be stored.
const STORED_WITHIN: Duration = Duration::from_secs(2);
const WRITTEN_AFTER: Duration = Duration::from_millis(50);

/// Calls `f` for each readable reminder of a list the watcher returned, then frees the list.
///
/// # Safety
/// `list` is NULL or a list of EReminderData that the caller owns.
pub(super) unsafe fn each_reminder(
    list: *mut GSList,
    mut f: impl FnMut(*const EReminderData, Reminder),
) {
    let mut link = list;
    while !link.is_null() {
        // SAFETY: per the contract.
        unsafe {
            let rd = (*link).data as *const EReminderData;
            link = (*link).next;
            if !rd.is_null()
                && let Some(r) = Reminder::from_raw(&raw_of(rd))
            {
                f(rd, r);
            }
        }
    }
    if !list.is_null() {
        // SAFETY: per the contract; nothing uses the list after this.
        unsafe { g_slist_free_full(list, e_reminder_data_free) };
    }
}

/// A held reminder: a copy of ours, freed when this is dropped.
struct Held {
    reminder: Reminder,
    rd: *mut EReminderData,
    /// From the past list, not the snoozed one.
    past: bool,
}

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: a copy made by `held_matching`, freed once.
        unsafe { e_reminder_data_free(self.rd.cast()) };
    }
}

/// The held reminders that `matches` accepts, without those waiting to be dismissed. None while the watcher is
/// off. They count as dealt with from here on.
///
/// A snooze can end on a thread of the watcher at any time, which moves the reminder to the past list. The
/// snoozed list is read first, so that such a reminder is in both copies rather than in neither.
fn held_matching(w: *mut EReminderWatcher, matches: impl Fn(&Reminder) -> bool) -> Vec<Held> {
    let waiting: HashSet<(Identity, i64)> = with_state(|s| {
        s.dismissing
            .iter()
            .map(|d| (d.id.clone(), d.trigger))
            .collect()
    })
    .unwrap_or_default();
    let mut held = Vec::new();
    let mut add = |rd: *const EReminderData, reminder: Reminder, past: bool| {
        if matches(&reminder) && !waiting.contains(&(reminder.id.clone(), reminder.trigger)) {
            held.push(Held {
                reminder,
                // SAFETY: `rd` is a live element of a list the watcher returned.
                rd: unsafe { e_reminder_data_copy(rd) },
                past,
            });
        }
    };
    // SAFETY: the watcher is live; the lists are deep copies.
    unsafe {
        each_reminder(e_reminder_watcher_dup_snoozed(w), |rd, r| add(rd, r, false));
        each_reminder(e_reminder_watcher_dup_past(w), |rd, r| add(rd, r, true));
    }
    with_state(|s| {
        let now = Instant::now();
        s.handled.retain(|(_, _, at)| now - *at < HANDLED_FOR);
        s.handled.extend(
            held.iter()
                .map(|h| (h.reminder.id.clone(), h.reminder.trigger, now)),
        );
    });
    held
}

fn key(id: &Identity) -> (String, String) {
    (id.source.clone(), id.uid.clone())
}

/// Removes a reminder from EDS's lists and leaves the calendar alone: there the alarm may by now belong to
/// another due time.
///
/// # Safety
/// `w` is a live watcher and `rd` a live reminder.
unsafe fn remove(w: *mut EReminderWatcher, rd: *const EReminderData) {
    let canceled = with_state(|s| s.canceled).unwrap_or(std::ptr::null_mut());
    // SAFETY: per the contract; with a canceled cancellable no calendar is opened or written to.
    unsafe { e_reminder_watcher_dismiss_sync(w, rd, canceled, std::ptr::null_mut()) };
}

/// Snoozes what `which` names. A task comes back once: of all that is held for it, under another alarm, an
/// earlier due time or an earlier snooze, only the one shown last stays. Returns how many come back and the
/// tasks and events they belong to.
pub(super) fn snooze_matching(which: &Which, until: i64) -> (u32, HashSet<(String, String)>) {
    let mut groups: Vec<Vec<Held>> = Vec::new();
    let Some(w) = watcher() else {
        return (0, HashSet::new());
    };
    let same = |a: &Reminder, b: &Reminder| {
        a.id == b.id || a.kind == Kind::Task && b.kind == Kind::Task && key(&a.id) == key(&b.id)
    };
    for h in held_matching(w, |r| match r.kind {
        Kind::Task => which.names(&r.id.source, &r.id.uid),
        Kind::Event => which.holds(&r.id),
    }) {
        match groups
            .iter_mut()
            .find(|g| same(&g[0].reminder, &h.reminder))
        {
            Some(g) => g.push(h),
            None => groups.push(vec![h]),
        }
    }
    let mut matched = HashSet::new();
    let n = groups.len() as u32;
    for mut group in groups {
        group.sort_by_key(|h| (h.past, h.reminder.trigger));
        let Some(last) = group.pop() else { continue };
        // SAFETY: the watcher is live and copies what it keeps.
        unsafe {
            for h in &group {
                remove(w, h.rd);
            }
            e_reminder_watcher_snooze(w, last.rd, until);
        }
        matched.insert(key(&last.reminder.id));
    }
    // It is to be shown at its new time, even if that is the time it was due before.
    with_state(|s| s.handled.retain(|(_, due, _)| *due != until));
    (n, matched)
}

/// Stores a reminder EDS has dropped as snoozed until `until`. `component` is its task as it is now.
pub fn restore(shown: &Shown, component: *mut ECalComponent, until: i64) {
    // Two snoozes in a row: EDS has it again since the first.
    if snooze_matching(&Which::Tasks(vec![key(&shown.id)]), until).0 > 0 {
        return;
    }
    let text = |s: &str| CString::new(s).unwrap_or_default();
    let (source, alarm, rid) = (
        text(&shown.id.source),
        text(&shown.id.alarm),
        text(&shown.id.rid),
    );
    let Some(w) = watcher() else {
        return;
    };
    // SAFETY: the watcher and the component are live; each constructor copies what it is given, and what is
    // made here is freed once.
    unsafe {
        let instance = e_cal_component_alarm_instance_new(
            alarm.as_ptr(),
            until,
            shown.occur_start,
            shown.occur_end,
        );
        if !rid.is_empty() {
            e_cal_component_alarm_instance_set_rid(instance, rid.as_ptr());
        }
        let rd = e_reminder_data_new(source.as_ptr(), component, instance);
        e_reminder_watcher_snooze(w, rd, until);
        e_reminder_data_free(rd.cast());
        e_cal_component_alarm_instance_free(instance.cast());
    }
}

/// Removes these from EDS's lists, as their tasks have changed since they were snoozed.
pub fn forget(stale: &[Reminder]) {
    let Some(w) = watcher() else {
        return;
    };
    for h in held_matching(w, |r| {
        stale.iter().any(|s| s.id == r.id && s.trigger == r.trigger)
    }) {
        // SAFETY: the watcher is live.
        unsafe { remove(w, h.rd) };
    }
}

/// Dismisses what `which` names; those of a calendar that is not open yet, as soon as it is. Returns how many
/// and the tasks and events they belong to.
pub(super) fn dismiss_matching(which: &Which) -> (u32, HashSet<(String, String)>) {
    let Some(w) = watcher() else {
        return (0, HashSet::new());
    };
    let mut seen: HashSet<(Identity, i64)> = HashSet::new();
    let mut matched = HashSet::new();
    for h in held_matching(w, |r| which.holds(&r.id)) {
        let r = &h.reminder;
        if !seen.insert((r.id.clone(), r.trigger)) {
            continue;
        }
        matched.insert(key(&r.id));
        // SAFETY: `h.rd` is live; the copy is freed by `dismiss`.
        unsafe {
            let d = Dismissal {
                rd: e_reminder_data_copy(h.rd),
                id: r.id.clone(),
                trigger: r.trigger,
                since: Instant::now(),
                asked: false,
            };
            with_state(|s| s.dismissing.push(d));
        }
    }
    with_state(|s| {
        for d in &mut s.dismissing {
            // SAFETY: the watcher is live, and so are the reminders that wait.
            unsafe { ask_parts(w, d) };
        }
        if !s.dismissing.is_empty() && !s.open_check {
            s.open_check = true;
            // SAFETY: called on the GLib thread; the callback takes no data.
            unsafe { g_timeout_add(OPEN_CHECK_MS, open_check_cb, std::ptr::null_mut()) };
        }
    });
    (seen.len() as u32, matched)
}

/// Asks for the parts of the reminder's event or task once the watcher has opened its calendar; `parts_cb` goes on
/// from there. EDS notes a dismissal in the calendar by sending the whole entry to its server.
///
/// # Safety
/// `w` is a live watcher and `d.rd` a live reminder.
unsafe fn ask_parts(w: *mut EReminderWatcher, d: &mut Dismissal) {
    let Ok(uid) = CString::new(d.id.uid.as_str()) else {
        return;
    };
    // SAFETY: per the contract; the client is a reference of ours, the call holds its own, and `parts_cb` takes the
    // box back.
    unsafe {
        let client = e_reminder_watcher_ref_opened_client(w, e_reminder_data_get_source_uid(d.rd));
        if client.is_null() {
            return;
        }
        if !std::mem::replace(&mut d.asked, true) {
            let which = Box::new((d.id.clone(), d.trigger));
            e_cal_client_get_objects_for_uid(
                client,
                uid.as_ptr(),
                std::ptr::null_mut(),
                parts_cb,
                Box::into_raw(which).cast(),
            );
        }
        g_object_unref(client.cast());
    }
}

/// Dismisses the reminder whose parts have come. The calendar is not told when EDS would send files of this computer
/// with them, or when they could not be read.
unsafe extern "C" fn parts_cb(client: *mut c_void, result: *mut c_void, data: *mut c_void) {
    let client: *mut ECalClient = client.cast();
    let mut list: *mut GSList = std::ptr::null_mut();
    let mut err: *mut GError = std::ptr::null_mut();
    // SAFETY: `ask_parts` made the box; GLib calls this once, with the client and the task's result.
    let (which, read, has_server, folder) = unsafe {
        (
            *Box::from_raw(data.cast::<(Identity, i64)>()),
            e_cal_client_get_objects_for_uid_finish(client, result, &mut list, &mut err) != 0,
            e_client_check_capability(client, c"refresh-supported".as_ptr()) != 0,
            text(e_cal_client_get_local_attachment_store(client)),
        )
    };
    let mut parts = Vec::new();
    let mut link = list;
    while !link.is_null() {
        // SAFETY: a list of components that is ours until it is freed below.
        unsafe {
            parts.push(component_text((*link).data.cast()));
            link = (*link).next;
        }
    }
    if !list.is_null() {
        // SAFETY: nothing uses the list after this.
        unsafe { g_slist_free_full(list, g_object_unref) };
    }
    let tell = if read {
        !has_server || !sends_files(&parts, &folder)
    } else {
        // SAFETY: `err` is NULL or ours.
        let code = unsafe { error_code(err) };
        cosmic_ext_log::warning!("dismiss-unread", "An entry could not be read: {code}");
        false
    };
    if read && !tell {
        cosmic_ext_log::warning!(
            "attachments-unsafe",
            "1 dismissal was kept from its calendar: the entry links to files here"
        );
    }
    with_state(|s| {
        // It is gone when the watcher has ended meanwhile.
        let at = s
            .dismissing
            .iter()
            .position(|d| (&d.id, d.trigger) == (&which.0, which.1));
        if let Some(at) = at {
            let d = s.dismissing.remove(at);
            let cancellable = if tell {
                std::ptr::null_mut()
            } else {
                s.canceled
            };
            // SAFETY: only a live watcher has dismissals waiting; see `dismiss_unopened`.
            unsafe { dismiss(s.watcher, d, cancellable) };
        }
    });
}

/// # Safety
/// `w` is a live watcher and `d.rd` a live reminder, freed here.
unsafe fn dismiss(w: *mut EReminderWatcher, d: Dismissal, cancellable: *mut c_void) {
    // SAFETY: the watcher copies the reminder for the task; the callback receives the watcher.
    unsafe {
        e_reminder_watcher_dismiss(w, d.rd, cancellable, dismissed_cb, std::ptr::null_mut());
        e_reminder_data_free(d.rd.cast());
    }
}

/// Asks for the parts of the waiting ones whose calendar has opened, and dismisses those that have waited too long.
unsafe extern "C" fn open_check_cb(_: *mut c_void) -> gboolean {
    with_state(|s| {
        let (w, canceled) = (s.watcher, s.canceled);
        for mut d in std::mem::take(&mut s.dismissing) {
            // SAFETY: only a live watcher has dismissals waiting; see `dismiss_unopened`.
            unsafe {
                if d.since.elapsed() > OPENS_WITHIN {
                    dismiss(w, d, canceled);
                } else {
                    ask_parts(w, &mut d);
                    s.dismissing.push(d);
                }
            }
        }
        s.open_check = !s.dismissing.is_empty();
        gboolean::from(s.open_check)
    })
    .unwrap_or(0)
}

/// Dismisses the waiting ones without their calendars, before the watcher goes. Returns how many. Each is done
/// on a thread of EDS's that can hang once its reminder is off the lists, so nothing waits for its end.
pub(super) fn dismiss_unopened(s: &mut State) -> usize {
    let waiting = std::mem::take(&mut s.dismissing);
    let n = waiting.len();
    for d in waiting {
        // SAFETY: the watcher is live, as dismissals wait only while it is.
        unsafe { dismiss(s.watcher, d, s.canceled) };
    }
    n
}

/// Like `dismiss_unopened`, and waits until the shared lists are stored without them: the process ends next.
pub(super) fn dismiss_unopened_and_store(s: &mut State) {
    let before = listed(s.settings);
    let waiting = dismiss_unopened(s);
    if waiting == 0 {
        return;
    }
    let limit = Instant::now() + STORED_WITHIN;
    while listed(s.settings) + waiting > before && Instant::now() < limit {
        std::thread::sleep(Duration::from_millis(5));
    }
    // A list reads as changed before it is written: dconf writes in the background, the keyfile backend a
    // moment later on the thread that changed it.
    std::thread::sleep(WRITTEN_AFTER);
    // SAFETY: no arguments.
    unsafe { g_settings_sync() };
}

/// How many reminders the shared lists hold.
fn listed(settings: *mut GSettings) -> usize {
    ["reminders-past", "reminders-snoozed"]
        .iter()
        .map(|key| {
            let key = CString::new(*key).unwrap();
            // SAFETY: the schema has both keys; the array ends with NULL and is ours to free.
            unsafe {
                let all = g_settings_get_strv(settings, key.as_ptr());
                let mut n = 0;
                while !all.is_null() && !(*all.add(n)).is_null() {
                    n += 1;
                }
                g_strfreev(all);
                n
            }
        })
        .sum()
}

unsafe extern "C" fn dismissed_cb(watcher: *mut c_void, result: *mut c_void, _: *mut c_void) {
    let mut err: *mut GError = std::ptr::null_mut();
    // SAFETY: GLib calls this with the watcher and the task's result.
    let ok = unsafe { e_reminder_watcher_dismiss_finish(watcher.cast(), result, &mut err) };
    if ok == 0 {
        // SAFETY: `err` is NULL or ours.
        let (kept_away, code) = unsafe {
            let canceled =
                !err.is_null() && ((*err).domain, (*err).code) == (g_io_error_quark(), CANCELED);
            (canceled, error_code(err))
        };
        // Then the reminder is off the lists, and only its calendar was not told.
        if !kept_away {
            cosmic_ext_log::warning!("dismiss-failed", "A reminder was not dismissed: {code}");
        }
    }
}
