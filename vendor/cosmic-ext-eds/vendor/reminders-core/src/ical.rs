//! Reading and writing VTODO files (RFC 5545), keeping every property and component this program does not use.

use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};

use crate::model::{Due, DueZone, Priority, Status, Task};
use crate::repeat::Repeat;
use crate::series;

/// The property that holds the flag, as Nextcloud Tasks writes it.
pub const FLAG: &str = "X-PINNED";
pub const SORT_ORDER: &str = "X-APPLE-SORT-ORDER";
pub const ENDEAVOUR_ORDER: &str = "X-ENDEAVOUR-POSITION";
pub const COLLAPSED: &str = "X-OC-HIDESUBTASKS";
pub const SECTION: &str = "X-COSMIC-LISTASTIC-SECTION";
/// The day of the month a repeating task returns to after a short month moved it.
pub const ANCHOR_DAY: &str = "X-COSMIC-LISTASTIC-ANCHOR-DAY";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prop {
    /// Upper case.
    pub name: String,
    /// Name and raw value, as written (quotes kept).
    pub params: Vec<(String, String)>,
    /// The value as written, still escaped.
    pub value: String,
}

impl Prop {
    pub fn new(name: &str, value: &str) -> Prop {
        Prop {
            name: name.to_ascii_uppercase(),
            params: Vec::new(),
            value: value.to_string(),
        }
    }

    pub fn param(&self, name: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.trim_matches('"'))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Component {
    pub name: String,
    pub props: Vec<Prop>,
    pub children: Vec<Component>,
}

impl Component {
    fn prop(&self, name: &str) -> Option<&Prop> {
        self.props.iter().find(|p| p.name == name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError(pub String);

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ParseError {}

fn unfold(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(rest) = raw.strip_prefix([' ', '\t'])
            && let Some(last) = lines.last_mut()
        {
            last.push_str(rest);
            continue;
        }
        lines.push(raw.to_string());
    }
    lines.retain(|l| !l.is_empty());
    lines
}

/// The stored text of one changed date of a repeating task, ready to be stored with the task again: under the `uid`
/// and `parent` the task has now, and without the version a server gave the object it was part of.
pub fn restored_date(stored: &str, uid: &str, parent: Option<&str>) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for line in unfold(stored) {
        let head = line.split(':').next().unwrap_or_default();
        let name = head.split(';').next().unwrap_or_default();
        let line = match name {
            "BEGIN" => {
                depth += 1;
                line
            }
            "END" => {
                depth -= 1;
                line
            }
            "X-EVOLUTION-CALDAV-ETAG" => continue,
            // An alarm has a UID of its own.
            "UID" if depth == 1 => format!("UID:{uid}"),
            "RELATED-TO" if !head.contains("=CHILD") && !head.contains("=SIBLING") => {
                match parent {
                    Some(parent) => format!("{head}:{parent}"),
                    None => continue,
                }
            }
            _ => line,
        };
        out.push_str(&line);
        out.push_str("\r\n");
    }
    out
}

fn parse_line(line: &str) -> Option<Prop> {
    let mut in_quotes = false;
    let mut name_end = None;
    for (i, c) in line.char_indices() {
        match c {
            '"' => in_quotes = !in_quotes,
            ';' | ':' if !in_quotes => {
                name_end = Some((i, c));
                break;
            }
            _ => {}
        }
    }
    let (i, c) = name_end?;
    let name = line[..i].trim().to_ascii_uppercase();
    if name.is_empty() {
        return None;
    }
    let mut params = Vec::new();
    let value;
    if c == ':' {
        value = line[i + 1..].to_string();
    } else {
        let rest = &line[i + 1..];
        let mut in_quotes = false;
        let mut start = 0;
        let mut end = None;
        for (j, ch) in rest.char_indices() {
            match ch {
                '"' => in_quotes = !in_quotes,
                ';' if !in_quotes => {
                    params.push(&rest[start..j]);
                    start = j + 1;
                }
                ':' if !in_quotes => {
                    params.push(&rest[start..j]);
                    end = Some(j);
                    break;
                }
                _ => {}
            }
        }
        value = rest[end? + 1..].to_string();
    }
    let params = params
        .into_iter()
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k.to_ascii_uppercase(), v.to_string()))
        .collect();
    Some(Prop {
        name,
        params,
        value,
    })
}

/// The top-level components of a file.
pub fn parse_components(text: &str) -> Result<Vec<Component>, ParseError> {
    let mut stack: Vec<Component> = Vec::new();
    let mut done: Vec<Component> = Vec::new();
    for line in unfold(text) {
        let Some(p) = parse_line(&line) else { continue };
        match p.name.as_str() {
            "BEGIN" => stack.push(Component {
                name: p.value.to_ascii_uppercase(),
                props: Vec::new(),
                children: Vec::new(),
            }),
            "END" => {
                let c = stack
                    .pop()
                    .ok_or_else(|| ParseError("END without BEGIN".into()))?;
                match stack.last_mut() {
                    Some(parent) => parent.children.push(c),
                    None => done.push(c),
                }
            }
            _ => match stack.last_mut() {
                Some(c) => c.props.push(p),
                None => return Err(ParseError("property outside a component".into())),
            },
        }
    }
    if !stack.is_empty() {
        return Err(ParseError("component not closed".into()));
    }
    Ok(done)
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(o) => out.push(o),
            None => out.push('\\'),
        }
    }
    out
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

/// Splits at commas that are not escaped.
fn split_list(s: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut esc = false;
    for c in s.chars() {
        if esc {
            cur.push('\\');
            cur.push(c);
            esc = false;
        } else if c == '\\' {
            esc = true;
        } else if c == ',' {
            parts.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    parts.push(cur);
    parts
        .iter()
        .map(|p| unescape(p))
        .filter(|p| !p.is_empty())
        .collect()
}

fn parse_date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.get(..8)?, "%Y%m%d").ok()
}

/// A time of day in the named zone as a moment, or `None` for a zone this program does not know.
fn zoned_moment(tzid: &str, t: NaiveDateTime) -> Option<DateTime<Utc>> {
    let tz: chrono_tz::Tz = tzid.parse().ok()?;
    Some(tz.from_local_datetime(&t).earliest()?.with_timezone(&Utc))
}

/// Like `zoned_moment`, where "UTC" is the zone of a time written with a `Z`.
fn zone_moment(tzid: &str, t: NaiveDateTime) -> Option<DateTime<Utc>> {
    if tzid == "UTC" {
        return Some(Utc.from_utc_datetime(&t));
    }
    zoned_moment(tzid, t)
}

/// A DUE value, in the time zone `here`. A time with `Z` or a TZID is converted to `here` for display and
/// remembered in a `DueZone`, so the file keeps its zone. A zone name this program does not know is read as
/// a time in `here`, and still kept.
fn parse_due<Z: TimeZone>(p: &Prop, here: &Z) -> Option<(Due, Option<DueZone>)> {
    let v = p.value.trim();
    if v.len() == 8 {
        return parse_date(v).map(|d| (Due::Date(d), None));
    }
    let utc = v.ends_with('Z');
    let t = NaiveDateTime::parse_from_str(v.trim_end_matches('Z'), "%Y%m%dT%H%M%S").ok()?;
    let tzid = if utc {
        Some("UTC".to_string())
    } else {
        p.param("TZID").map(str::to_string)
    };
    let Some(tzid) = tzid else {
        return Some((Due::DateTime(t), None));
    };
    let moment = if utc {
        Some(Utc.from_utc_datetime(&t))
    } else {
        zoned_moment(&tzid, t)
    };
    let local = moment.map_or(t, |m| m.with_timezone(here).naive_local());
    Some((
        Due::DateTime(local),
        Some(DueZone {
            tzid,
            value: t,
            local,
        }),
    ))
}

fn parse_stamp(s: &str) -> Option<DateTime<Utc>> {
    let t = NaiveDateTime::parse_from_str(s.trim().trim_end_matches('Z'), "%Y%m%dT%H%M%S").ok()?;
    Some(Utc.from_utc_datetime(&t))
}

fn stamp(t: DateTime<Utc>) -> String {
    t.format("%Y%m%dT%H%M%SZ").to_string()
}

/// A duration such as `-PT15M` or `-P1D` as minutes before: `Some(15)`. `None` when it is after the time.
fn parse_trigger(s: &str) -> Option<i32> {
    let s = s.trim();
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let s = s.strip_prefix('P')?;
    let mut minutes = 0i32;
    let mut num = String::new();
    let mut in_time = false;
    for c in s.chars() {
        match c {
            'T' => in_time = true,
            '0'..='9' => num.push(c),
            _ => {
                let n: i32 = num.parse().ok()?;
                num.clear();
                minutes += match (c, in_time) {
                    ('W', false) => n * 7 * 1440,
                    ('D', false) => n * 1440,
                    ('H', true) => n * 60,
                    ('M', true) => n,
                    ('S', true) if n % 60 == 0 => n / 60,
                    _ => return None,
                };
            }
        }
    }
    if !num.is_empty() {
        return None;
    }
    // A trigger after the due time is one only within its day: the morning of a date with no time.
    match neg {
        true => Some(minutes),
        false => (minutes < 1440).then_some(-minutes),
    }
}

fn trigger_text(minutes: i32) -> String {
    let sign = if minutes > 0 { "-" } else { "" };
    let minutes = minutes.unsigned_abs();
    if minutes == 0 {
        "PT0S".to_string()
    } else if minutes.is_multiple_of(1440) {
        format!("{sign}P{}D", minutes / 1440)
    } else if minutes.is_multiple_of(60) {
        format!("{sign}PT{}H", minutes / 60)
    } else {
        format!("{sign}PT{minutes}M")
    }
}

/// The trigger of a relative display alarm, as minutes before.
fn alarm_trigger(c: &Component) -> Option<i32> {
    if c.name != "VALARM" {
        return None;
    }
    let action = c.prop("ACTION")?;
    if !action.value.eq_ignore_ascii_case("DISPLAY") {
        return None;
    }
    let t = c.prop("TRIGGER")?;
    if t.param("VALUE")
        .is_some_and(|v| v.eq_ignore_ascii_case("DATE-TIME"))
    {
        return None;
    }
    parse_trigger(&t.value)
}

/// The relative display alarm this program manages, as minutes before the due time. An alarm counted from
/// the start belongs to the file's own scheme and is left alone: only `RELATED=END` ones, or any when the
/// task has no DTSTART, are taken.
fn alarm_minutes(c: &Component, has_start: bool) -> Option<i32> {
    let minutes = alarm_trigger(c)?;
    let related = c.prop("TRIGGER")?.param("RELATED");
    let from_end = related.map_or(!has_start, |r| r.eq_ignore_ascii_case("END"));
    from_end.then_some(minutes)
}

/// Reads the first VTODO in a file, with times shown in local time.
pub fn parse_todo(text: &str) -> Result<Task, ParseError> {
    parse_todo_in(text, &Local)
}

/// Reads the first VTODO in a file, with times shown in the zone `here`.
pub fn parse_todo_in<Z: TimeZone>(text: &str, here: &Z) -> Result<Task, ParseError> {
    let comps = parse_components(text)?;
    let todo = comps
        .iter()
        .flat_map(|c| std::iter::once(c).chain(c.children.iter()))
        .find(|c| c.name == "VTODO")
        .ok_or_else(|| ParseError("no VTODO".into()))?;
    let mut t = Task::new("");
    t.uid = String::new();
    let mut apple_order = None;
    let mut endeavour_order = None;
    let mut seen_parent = false;
    let mut status = None;
    let mut seen: Vec<&str> = Vec::new();
    for p in &todo.props {
        let first = !seen.contains(&p.name.as_str());
        let keep = match p.name.as_str() {
            "UID" if first => {
                t.uid = p.value.clone();
                false
            }
            "SUMMARY" if first => {
                t.title = unescape(&p.value);
                false
            }
            "DESCRIPTION" if first => {
                t.notes = unescape(&p.value);
                false
            }
            "STATUS" if first => {
                status = Status::from_ical(&p.value);
                false
            }
            "PERCENT-COMPLETE" if first => {
                t.percent = p.value.trim().parse::<u8>().ok().filter(|n| *n <= 100);
                false
            }
            "COMPLETED" if first => {
                t.completed = parse_stamp(&p.value);
                false
            }
            "DUE" if first && parse_due(p, here).is_some() => {
                let (due, zone) = parse_due(p, here).expect("checked");
                t.due = Some(due);
                t.due_zone = zone;
                false
            }
            "PRIORITY" if first => {
                let n = p.value.trim().parse().unwrap_or(0);
                t.priority = Priority::from_ical(n);
                t.priority_read = Some(n).filter(|n| t.priority.to_ical().is_some_and(|w| w != *n));
                false
            }
            "RRULE" if first => {
                t.repeat = Some(Repeat::from_rrule(&p.value));
                false
            }
            "RELATED-TO"
                if !seen_parent
                    && p.param("RELTYPE")
                        .is_none_or(|r| r.eq_ignore_ascii_case("PARENT")) =>
            {
                seen_parent = true;
                t.parent = Some(unescape(&p.value));
                false
            }
            "CATEGORIES" => {
                t.tags.extend(split_list(&p.value));
                false
            }
            FLAG if first => {
                t.flagged = p.value.trim().eq_ignore_ascii_case("true");
                false
            }
            SORT_ORDER if first => {
                apple_order = p.value.trim().parse::<i64>().ok();
                false
            }
            ENDEAVOUR_ORDER if first => {
                endeavour_order = p.value.trim().parse::<i64>().ok();
                true
            }
            COLLAPSED if first => {
                t.collapsed = matches!(p.value.trim(), "1" | "true" | "TRUE");
                false
            }
            SECTION if first => {
                t.section = Some(unescape(&p.value)).filter(|s| !s.is_empty());
                false
            }
            "CREATED" if first => {
                t.created = parse_stamp(&p.value);
                false
            }
            "LAST-MODIFIED" if first => {
                t.modified = parse_stamp(&p.value);
                false
            }
            "DTSTAMP" => false,
            _ => true,
        };
        seen.push(p.name.as_str());
        if keep {
            t.extra_props.push(p.clone());
        }
    }
    let of = |name: &str| todo.props.iter().find(|p| p.name == name);
    if let (Some(start), Some(due), true) = (of("DTSTART"), of("DUE"), t.due.is_some())
        && start.value.trim() == due.value.trim()
        && start.param("TZID") == due.param("TZID")
    {
        t.starts_at_due = true;
        t.extra_props.retain(|p| p.name != "DTSTART");
    }
    t.order = apple_order.or(endeavour_order);
    // Some clients write only COMPLETED or 100 percent.
    t.status = status.unwrap_or(Status::NeedsAction);
    t.done = match status {
        Some(s) => s == Status::Completed,
        None => t.completed.is_some() || t.percent == Some(100),
    };
    if t.done {
        t.status = Status::Completed;
    }
    let mut alarm_taken = false;
    let has_start = todo.props.iter().any(|p| p.name == "DTSTART");
    for c in &todo.children {
        if !alarm_taken && let Some(m) = alarm_minutes(c, has_start) {
            t.notify = Some(m);
            t.alarm = Some(c.clone());
            alarm_taken = true;
        } else {
            t.extra_children.push(c.clone());
        }
    }
    if t.uid.is_empty() {
        return Err(ParseError("VTODO without UID".into()));
    }
    Ok(t)
}

fn fold(line: &str, out: &mut String) {
    let mut width = 0;
    for c in line.chars() {
        let n = c.len_utf8();
        if width + n > 75 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(c);
        width += n;
    }
    out.push_str("\r\n");
}

fn write_prop(p: &Prop, out: &mut String) {
    let mut line = p.name.clone();
    for (k, v) in &p.params {
        line.push(';');
        line.push_str(k);
        line.push('=');
        line.push_str(v);
    }
    line.push(':');
    line.push_str(&p.value);
    fold(&line, out);
}

fn write_component(c: &Component, out: &mut String) {
    fold(&format!("BEGIN:{}", c.name), out);
    for p in &c.props {
        write_prop(p, out);
    }
    for ch in &c.children {
        write_component(ch, out);
    }
    fold(&format!("END:{}", c.name), out);
}

const FORMAT: &str = "%Y%m%dT%H%M%S";

/// `due`, a time in `here`, as the task's own zone writes it. A time that still equals what was read keeps
/// its text; a changed time is converted.
pub(crate) fn written_due<Z: TimeZone>(t: &Task, due: Due, here: &Z) -> Due {
    let (Due::DateTime(local), Some(zone)) = (due, &t.due_zone) else {
        return due;
    };
    if zone.local == local {
        return Due::DateTime(zone.value);
    }
    let moved = here
        .from_local_datetime(&local)
        .earliest()
        .map(|m| m.with_timezone(&Utc));
    Due::DateTime(match (moved, zone.tzid.as_str()) {
        (Some(m), "UTC") => m.naive_utc(),
        (Some(m), id) => match id.parse::<chrono_tz::Tz>() {
            Ok(tz) => m.with_timezone(&tz).naive_local(),
            Err(_) => local,
        },
        (None, _) => local,
    })
}

/// The other way around: `written`, a due in the task's own zone, as shown in `here`, with its moment and
/// the zone to remember.
pub(crate) fn shown_due<Z: TimeZone>(
    t: &Task,
    written: Due,
    here: &Z,
) -> (Due, Option<DateTime<Utc>>, Option<DueZone>) {
    let Due::DateTime(value) = written else {
        return (written, None, t.due_zone.clone());
    };
    let Some(zone) = &t.due_zone else {
        let moment = here.from_local_datetime(&value).earliest();
        return (written, moment.map(|m| m.with_timezone(&Utc)), None);
    };
    let moment = zone_moment(&zone.tzid, value);
    let local = moment.map_or(value, |m| m.with_timezone(here).naive_local());
    let zone = DueZone {
        tzid: zone.tzid.clone(),
        value,
        local,
    };
    (Due::DateTime(local), moment, Some(zone))
}

/// The DUE property, in the zone the task was read with.
fn due_prop<Z: TimeZone>(t: &Task, d: Due, here: &Z) -> Prop {
    let value = match written_due(t, d, here) {
        Due::DateTime(value) => value,
        Due::Date(d) => {
            return Prop {
                name: "DUE".into(),
                params: vec![("VALUE".into(), "DATE".into())],
                value: d.format("%Y%m%d").to_string(),
            };
        }
    };
    let mut p = Prop::new("DUE", &value.format(FORMAT).to_string());
    match t.due_zone.as_ref().map(|z| z.tzid.as_str()) {
        Some("UTC") => p.value.push('Z'),
        Some(id) => p.params.push(("TZID".into(), id.to_string())),
        None => {}
    }
    p
}

/// Whether the task's DTSTART no longer goes with `due`: it lies after it, or one is a date and the other a
/// time.
pub(crate) fn start_misfits(props: &[Prop], due: Option<Due>) -> bool {
    let start = props
        .iter()
        .find(|p| p.name == "DTSTART")
        .and_then(|p| parse_due(p, &Local));
    let (Some((start, _)), Some(due)) = (start, due) else {
        return false;
    };
    start.time().is_some() != due.time().is_some() || start.sort_key() > due.sort_key()
}

/// The remembered day of the month of a repeating task.
pub fn anchor_day(props: &[Prop]) -> Option<u32> {
    props
        .iter()
        .find(|p| p.name == ANCHOR_DAY)
        .and_then(|p| p.value.trim().parse().ok())
}

pub fn set_anchor_day(props: &mut Vec<Prop>, day: Option<u32>) {
    props.retain(|p| p.name != ANCHOR_DAY);
    if let Some(d) = day {
        props.push(Prop::new(ANCHOR_DAY, &d.to_string()));
    }
}

/// Moves DTSTART, which anchors a repeat rule, by whole days, keeping its form and zone.
pub fn shift_dtstart(props: &mut [Prop], days: i64) {
    for p in props.iter_mut().filter(|p| p.name == "DTSTART") {
        if let Some(d) = parse_date(&p.value) {
            let moved = d + chrono::Duration::days(days);
            p.value = format!("{}{}", moved.format("%Y%m%d"), &p.value[8..]);
        }
    }
}

/// The display alarm for `minutes` before the due time: the one the task was read with when it has not
/// changed, that one with only its trigger moved when it has, else a new one.
fn alarm_component(t: &Task, minutes: i32) -> Component {
    if let Some(old) = &t.alarm {
        let mut c = old.clone();
        if alarm_trigger(&c) != Some(minutes)
            && let Some(trig) = c.props.iter_mut().find(|p| p.name == "TRIGGER")
        {
            trig.value = trigger_text(minutes);
            // The new trigger counts from the due time.
            trig.params.retain(|(k, _)| k != "RELATED");
            trig.params.push(("RELATED".into(), "END".into()));
        }
        return c;
    }
    let mut trig = Prop::new("TRIGGER", &trigger_text(minutes));
    trig.params.push(("RELATED".into(), "END".into()));
    Component {
        name: "VALARM".into(),
        props: vec![
            Prop::new("ACTION", "DISPLAY"),
            Prop::new(
                "DESCRIPTION",
                &escape(if t.title.is_empty() {
                    "Reminder"
                } else {
                    &t.title
                }),
            ),
            trig,
        ],
        children: Vec::new(),
    }
}

/// The file text for a task: a calendar with one VTODO.
pub fn write_todo(t: &Task) -> String {
    write_todo_in(t, &Local)
}

/// Like `write_todo`, with the task's times taken to be in the zone `here`.
pub fn write_todo_in<Z: TimeZone>(t: &Task, here: &Z) -> String {
    // The entry of a followed series is on no server: with no text there is nothing that can be sent.
    if series::is_entry(&t.uid) {
        return String::new();
    }
    let mut todo = Component {
        name: "VTODO".into(),
        props: Vec::new(),
        children: Vec::new(),
    };
    let mut add = |name: &str, value: String| todo.props.push(Prop::new(name, &value));
    add("UID", t.uid.clone());
    add(
        "DTSTAMP",
        stamp(t.modified.or(t.created).unwrap_or_else(Utc::now)),
    );
    if let Some(c) = t.created {
        add("CREATED", stamp(c));
    }
    if let Some(m) = t.modified {
        add("LAST-MODIFIED", stamp(m));
    }
    add("SUMMARY", escape(&t.title));
    if !t.notes.is_empty() {
        add("DESCRIPTION", escape(&t.notes));
    }
    if t.done {
        add("STATUS", Status::Completed.to_ical().into());
        add("PERCENT-COMPLETE", "100".into());
        if let Some(c) = t.completed {
            add("COMPLETED", stamp(c));
        }
    } else {
        // A task reopened after COMPLETED starts over; the other states are the file's own.
        let reopened = t.status == Status::Completed;
        let status = if reopened {
            Status::NeedsAction
        } else {
            t.status
        };
        add("STATUS", status.to_ical().into());
        if let Some(n) = t.percent.filter(|_| !reopened) {
            add("PERCENT-COMPLETE", n.to_string());
        }
    }
    if let Some(d) = t.due {
        let due = due_prop(t, d, here);
        // A repeat rule needs the start it counts from; without one, the due is it.
        let has_start = t.extra_props.iter().any(|p| p.name == "DTSTART");
        if !has_start && (t.starts_at_due || t.repeat.is_some()) {
            let mut start = due.clone();
            start.name = "DTSTART".into();
            todo.props.push(start);
        }
        todo.props.push(due);
    }
    let mut add = |name: &str, value: String| todo.props.push(Prop::new(name, &value));
    let as_read = t
        .priority_read
        .filter(|n| Priority::from_ical(*n) == t.priority);
    if let Some(p) = as_read.or(t.priority.to_ical()) {
        add("PRIORITY", p.to_string());
    }
    if let Some(r) = &t.repeat {
        add("RRULE", r.rrule().to_string());
    }
    if let Some(p) = t.parent.as_deref().filter(|p| !series::is_entry(p)) {
        add("RELATED-TO", escape(p));
    }
    if !t.tags.is_empty() {
        let v: Vec<String> = t.tags.iter().map(|g| escape(g)).collect();
        add("CATEGORIES", v.join(","));
    }
    if t.flagged {
        add(FLAG, "true".into());
    }
    if let Some(o) = t.order {
        add(SORT_ORDER, o.to_string());
    }
    if t.collapsed {
        add(COLLAPSED, "1".into());
    }
    if let Some(s) = &t.section {
        add(SECTION, escape(s));
    }
    // A task has a DUE or a DURATION, never both.
    todo.props.extend(
        t.extra_props
            .iter()
            .filter(|p| t.due.is_none() || p.name != "DURATION")
            .cloned(),
    );
    if let Some(m) = t.notify {
        todo.children.push(alarm_component(t, m));
    }
    todo.children.extend(t.extra_children.iter().cloned());
    let cal = Component {
        name: "VCALENDAR".into(),
        props: vec![
            Prop::new("VERSION", "2.0"),
            Prop::new("PRODID", "-//cosmic-ext-listastic//EN"),
        ],
        children: vec![todo],
    };
    let mut out = String::new();
    write_component(&cal, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Other App//EN\r\nBEGIN:VTODO\r\nUID:abc-1\r\n\
DTSTAMP:20261201T100000Z\r\nCREATED:20261201T090000Z\r\nSUMMARY:Regrout the shower\\, then seal\r\n\
DESCRIPTION:Line one\\nLine two\r\nSTATUS:NEEDS-ACTION\r\nDUE:20261226T100000\r\nPRIORITY:1\r\n\
RRULE:FREQ=WEEKLY;BYDAY=MO\r\nRELATED-TO:parent-9\r\nCATEGORIES:home,diy\\, big\r\nX-PINNED:true\r\n\
X-APPLE-SORT-ORDER:7\r\nX-OC-HIDESUBTASKS:1\r\nX-COSMIC-LISTASTIC-SECTION:Bathroom\r\n\
X-VENDOR-THING;X-PARAM=\"a:b\":keep me\r\nRELATED-TO;RELTYPE=CHILD:child-1\r\n\
BEGIN:VALARM\r\nACTION:DISPLAY\r\nDESCRIPTION:x\r\nTRIGGER;RELATED=END:-PT15M\r\nEND:VALARM\r\n\
BEGIN:VALARM\r\nACTION:AUDIO\r\nTRIGGER:-PT5M\r\nEND:VALARM\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";

    #[test]
    fn reads_every_field() {
        let t = parse_todo(FULL).unwrap();
        assert_eq!(t.uid, "abc-1");
        assert_eq!(t.title, "Regrout the shower, then seal");
        assert_eq!(t.notes, "Line one\nLine two");
        assert!(!t.done);
        assert_eq!(
            t.due,
            Some(Due::DateTime(
                NaiveDate::from_ymd_opt(2026, 12, 26)
                    .unwrap()
                    .and_hms_opt(10, 0, 0)
                    .unwrap()
            ))
        );
        assert_eq!(t.priority, Priority::High);
        assert_eq!(t.repeat.as_ref().unwrap().rrule(), "FREQ=WEEKLY;BYDAY=MO");
        assert_eq!(t.parent.as_deref(), Some("parent-9"));
        assert_eq!(t.tags, vec!["home", "diy, big"]);
        assert!(t.flagged);
        assert_eq!(t.order, Some(7));
        assert!(t.collapsed);
        assert_eq!(t.section.as_deref(), Some("Bathroom"));
        assert_eq!(t.notify, Some(15));
        assert_eq!(t.created, parse_stamp("20261201T090000Z"));
    }

    #[test]
    fn unknown_things_survive_a_round_trip() {
        let t = parse_todo(FULL).unwrap();
        let text = write_todo(&t);
        assert!(
            text.contains("X-VENDOR-THING;X-PARAM=\"a:b\":keep me\r\n"),
            "{text}"
        );
        assert!(
            text.contains("RELATED-TO;RELTYPE=CHILD:child-1\r\n"),
            "{text}"
        );
        assert!(text.contains("ACTION:AUDIO\r\nTRIGGER:-PT5M\r\n"), "{text}");
        let again = parse_todo(&text).unwrap();
        // A repeat rule without a start gets one, the due.
        assert!(text.contains("DTSTART:20261226T100000\r\n"), "{text}");
        assert!(again.starts_at_due);
        assert_eq!(again.extra_props, t.extra_props);
        assert_eq!(again.extra_children, t.extra_children);
        assert_eq!(again.title, t.title);
        assert_eq!(again.notify, Some(15));
    }

    #[test]
    fn written_files_read_back_the_same() {
        let mut t = Task::new("Buy, sell; trade\nnewline");
        t.notes = "a\\b".into();
        t.due = Some(Due::Date(NaiveDate::from_ymd_opt(2027, 1, 2).unwrap()));
        t.priority = Priority::Low;
        t.flagged = true;
        t.tags = vec!["x, y".into()];
        t.notify = Some(120);
        t.order = Some(-3);
        t.done = true;
        t.status = Status::Completed;
        t.percent = Some(100);
        t.completed = parse_stamp("20261220T080000Z");
        let back = parse_todo(&write_todo(&t)).unwrap();
        let mut want = t.clone();
        want.list = String::new();
        // The alarm component is what was written for `notify`.
        assert_eq!(back.alarm.as_ref().map(|a| a.name.as_str()), Some("VALARM"));
        want.alarm = back.alarm.clone();
        assert_eq!(back, want);
    }

    #[test]
    fn writes_the_caldav_properties() {
        let mut t = Task::new("x");
        t.uid = "u1".into();
        t.due = Some(Due::Date(NaiveDate::from_ymd_opt(2026, 12, 26).unwrap()));
        t.priority = Priority::Medium;
        t.flagged = true;
        t.parent = Some("p".into());
        t.order = Some(4);
        t.section = Some("Kitchen".into());
        t.notify = Some(0);
        let s = write_todo(&t);
        for line in [
            "UID:u1",
            "DUE;VALUE=DATE:20261226",
            "PRIORITY:5",
            "RELATED-TO:p",
            "X-PINNED:true",
            "X-APPLE-SORT-ORDER:4",
            "X-COSMIC-LISTASTIC-SECTION:Kitchen",
            "STATUS:NEEDS-ACTION",
            "TRIGGER;RELATED=END:PT0S",
            "BEGIN:VTODO",
            "END:VTODO",
        ] {
            assert!(s.contains(&format!("{line}\r\n")), "missing {line} in {s}");
        }
        assert!(!s.contains("X-OC-HIDESUBTASKS"));
    }

    #[test]
    fn an_unflagged_task_has_no_flag_property() {
        let t = Task::new("x");
        assert!(!write_todo(&t).contains("X-PINNED"));
    }

    #[test]
    fn priorities_in_other_apps_ranges() {
        let f = |n: &str| {
            parse_todo(&format!("BEGIN:VTODO\nUID:a\nPRIORITY:{n}\nEND:VTODO\n"))
                .unwrap()
                .priority
        };
        assert_eq!(f("3"), Priority::High);
        assert_eq!(f("7"), Priority::Low);
        assert_eq!(f("0"), Priority::None);
    }

    #[test]
    fn related_to_child_is_not_a_parent() {
        let t = parse_todo("BEGIN:VTODO\nUID:a\nRELATED-TO;RELTYPE=SIBLING:s\nRELATED-TO;RELTYPE=PARENT:p\nEND:VTODO\n")
            .unwrap();
        assert_eq!(t.parent.as_deref(), Some("p"));
        assert_eq!(t.extra_props.len(), 1);
    }

    #[test]
    fn endeavour_order_is_used_only_without_an_apple_order() {
        let a = parse_todo("BEGIN:VTODO\nUID:a\nX-ENDEAVOUR-POSITION:3\nEND:VTODO\n").unwrap();
        assert_eq!(a.order, Some(3));
        let b = parse_todo(
            "BEGIN:VTODO\nUID:a\nX-ENDEAVOUR-POSITION:3\nX-APPLE-SORT-ORDER:9\nEND:VTODO\n",
        )
        .unwrap();
        assert_eq!(b.order, Some(9));
        assert_eq!(b.extra_props.len(), 1);
    }

    #[test]
    fn folded_lines_are_joined_and_long_lines_are_folded() {
        let t =
            parse_todo("BEGIN:VTODO\nUID:a\nSUMMARY:Hello \n wide\n  world\nEND:VTODO\n").unwrap();
        assert_eq!(t.title, "Hello wide world");
        let mut long = Task::new(&"é".repeat(100));
        long.uid = "a".into();
        let text = write_todo(&long);
        for l in text.split("\r\n") {
            assert!(l.len() <= 75, "{} bytes: {l}", l.len());
        }
        assert_eq!(parse_todo(&text).unwrap().title, "é".repeat(100));
    }

    #[test]
    fn utc_due_times_become_local() {
        let t = parse_todo("BEGIN:VTODO\nUID:a\nDUE:20261226T150000Z\nEND:VTODO\n").unwrap();
        let want = Utc
            .with_ymd_and_hms(2026, 12, 26, 15, 0, 0)
            .unwrap()
            .with_timezone(&Local)
            .naive_local();
        assert_eq!(t.due, Some(Due::DateTime(want)));
    }

    fn ny() -> chrono_tz::Tz {
        chrono_tz::America::New_York
    }

    fn todo_with(lines: &str) -> String {
        format!("BEGIN:VTODO\r\nUID:a\r\n{lines}END:VTODO\r\n")
    }

    fn at(y: i32, m: u32, d: u32, h: u32, min: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(h, min, 0)
            .unwrap()
    }

    #[test]
    fn a_zoned_due_is_shown_in_local_time_and_keeps_its_zone() {
        // 09:00 in Berlin (UTC+1) on 2027-03-10 is 03:00 in New York (UTC-5).
        let text = todo_with("DUE;TZID=Europe/Berlin:20270310T090000\r\n");
        let t = parse_todo_in(&text, &ny()).unwrap();
        assert_eq!(t.due, Some(Due::DateTime(at(2027, 3, 10, 3, 0))));
        let out = write_todo_in(&t, &ny());
        assert!(
            out.contains("DUE;TZID=Europe/Berlin:20270310T090000\r\n"),
            "{out}"
        );
    }

    #[test]
    fn a_changed_zoned_due_is_written_in_the_same_zone() {
        let text = todo_with("DUE;TZID=Europe/Berlin:20270310T090000\r\n");
        let mut t = parse_todo_in(&text, &ny()).unwrap();
        t.due = Some(Due::DateTime(at(2027, 3, 11, 4, 30)));
        let out = write_todo_in(&t, &ny());
        assert!(
            out.contains("DUE;TZID=Europe/Berlin:20270311T103000\r\n"),
            "{out}"
        );
    }

    #[test]
    fn a_due_changed_to_a_date_drops_the_zone() {
        let text = todo_with("DUE;TZID=Europe/Berlin:20270310T090000\r\n");
        let mut t = parse_todo_in(&text, &ny()).unwrap();
        t.due = Some(Due::Date(NaiveDate::from_ymd_opt(2027, 3, 12).unwrap()));
        let out = write_todo_in(&t, &ny());
        assert!(out.contains("DUE;VALUE=DATE:20270312\r\n"), "{out}");
        assert!(!out.contains("TZID"), "{out}");
    }

    #[test]
    fn a_utc_due_stays_utc() {
        let text = todo_with("DUE:20261226T150000Z\r\n");
        let t = parse_todo_in(&text, &ny()).unwrap();
        assert_eq!(t.due, Some(Due::DateTime(at(2026, 12, 26, 10, 0))));
        assert!(write_todo_in(&t, &ny()).contains("DUE:20261226T150000Z\r\n"));
        let mut t = t;
        t.due = Some(Due::DateTime(at(2026, 12, 26, 11, 15)));
        assert!(write_todo_in(&t, &ny()).contains("DUE:20261226T161500Z\r\n"));
    }

    #[test]
    fn an_unknown_zone_is_kept_as_written() {
        let text = todo_with("DUE;TZID=Custom/Nowhere:20270310T090000\r\n");
        let t = parse_todo_in(&text, &ny()).unwrap();
        assert_eq!(t.due, Some(Due::DateTime(at(2027, 3, 10, 9, 0))));
        assert!(write_todo_in(&t, &ny()).contains("DUE;TZID=Custom/Nowhere:20270310T090000\r\n"));
    }

    #[test]
    fn a_floating_due_stays_floating() {
        let t = parse_todo_in(&todo_with("DUE:20270310T090000\r\n"), &ny()).unwrap();
        assert!(t.due_zone.is_none());
        assert!(write_todo_in(&t, &ny()).contains("DUE:20270310T090000\r\n"));
    }

    #[test]
    fn cancelled_stays_cancelled_after_a_save() {
        let t = parse_todo(&todo_with("STATUS:CANCELLED\r\n")).unwrap();
        assert!(!t.done && !t.is_open());
        assert!(write_todo(&t).contains("STATUS:CANCELLED\r\n"));
    }

    #[test]
    fn in_process_keeps_its_percent() {
        let t = parse_todo(&todo_with("STATUS:IN-PROCESS\r\nPERCENT-COMPLETE:50\r\n")).unwrap();
        assert!(t.is_open());
        let out = write_todo(&t);
        assert!(
            out.contains("STATUS:IN-PROCESS\r\nPERCENT-COMPLETE:50\r\n"),
            "{out}"
        );
    }

    #[test]
    fn checking_off_and_reopening_changes_the_status() {
        let mut t = parse_todo(&todo_with("STATUS:IN-PROCESS\r\nPERCENT-COMPLETE:50\r\n")).unwrap();
        t.complete(parse_stamp("20261220T080000Z").unwrap());
        let out = write_todo(&t);
        assert!(
            out.contains(
                "STATUS:COMPLETED\r\nPERCENT-COMPLETE:100\r\nCOMPLETED:20261220T080000Z\r\n"
            ),
            "{out}"
        );
        let mut back = parse_todo(&out).unwrap();
        assert!(back.done);
        back.reopen();
        let out = write_todo(&back);
        assert!(out.contains("STATUS:NEEDS-ACTION\r\n"), "{out}");
        assert!(
            !out.contains("PERCENT-COMPLETE") && !out.contains("COMPLETED:"),
            "{out}"
        );
    }

    #[test]
    fn older_clients_that_write_only_completed_or_100_percent_are_done() {
        assert!(
            parse_todo(&todo_with("COMPLETED:20261220T080000Z\r\n"))
                .unwrap()
                .done
        );
        assert!(
            parse_todo(&todo_with("PERCENT-COMPLETE:100\r\n"))
                .unwrap()
                .done
        );
        assert!(
            !parse_todo(&todo_with("PERCENT-COMPLETE:40\r\n"))
                .unwrap()
                .done
        );
        // An explicit STATUS wins.
        assert!(
            !parse_todo(&todo_with(
                "STATUS:NEEDS-ACTION\r\nPERCENT-COMPLETE:100\r\n"
            ))
            .unwrap()
            .done
        );
    }

    const ALARM: &str = "DUE:20270310T090000\r\nBEGIN:VALARM\r\nX-EVOLUTION-ALARM-UID:abc\r\nACTION:DISPLAY\r\n\
DESCRIPTION:Pay\r\nTRIGGER;RELATED=END:-PT15M\r\nX-MOZ-LASTACK:20270310T080000Z\r\nEND:VALARM\r\n";

    #[test]
    fn an_edit_keeps_the_alarm_as_it_was() {
        let text = todo_with(ALARM);
        let mut t = parse_todo(&text).unwrap();
        assert_eq!(t.notify, Some(15));
        t.title = "Pay the bill".into();
        let out = write_todo(&t);
        assert!(
            out.contains(
                "BEGIN:VALARM\r\nX-EVOLUTION-ALARM-UID:abc\r\nACTION:DISPLAY\r\nDESCRIPTION:Pay\r\n\
TRIGGER;RELATED=END:-PT15M\r\nX-MOZ-LASTACK:20270310T080000Z\r\nEND:VALARM\r\n"
            ),
            "{out}"
        );
        assert_eq!(out.matches("BEGIN:VALARM").count(), 1);
    }

    #[test]
    fn changing_the_alert_time_moves_only_the_trigger() {
        let text = todo_with(ALARM);
        let mut t = parse_todo(&text).unwrap();
        t.notify = Some(30);
        let out = write_todo(&t);
        assert!(
            out.contains(
                "BEGIN:VALARM\r\nX-EVOLUTION-ALARM-UID:abc\r\nACTION:DISPLAY\r\nDESCRIPTION:Pay\r\n\
TRIGGER;RELATED=END:-PT30M\r\nX-MOZ-LASTACK:20270310T080000Z\r\nEND:VALARM\r\n"
            ),
            "{out}"
        );
        t.notify = None;
        assert!(!write_todo(&t).contains("VALARM"));
    }

    #[test]
    fn an_alarm_counted_from_the_start_is_not_taken_and_stays() {
        let text = todo_with(
            "DTSTART:20270310T080000\r\nDUE:20270310T090000\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\n\
TRIGGER;RELATED=START:-PT15M\r\nEND:VALARM\r\n",
        );
        let mut t = parse_todo(&text).unwrap();
        assert_eq!(t.notify, None);
        t.notify = Some(10);
        let out = write_todo(&t);
        assert!(out.contains("TRIGGER;RELATED=START:-PT15M\r\n"), "{out}");
        assert!(out.contains("TRIGGER;RELATED=END:-PT10M\r\n"), "{out}");
    }

    #[test]
    fn an_alarm_a_few_seconds_before_is_not_at_the_due_time() {
        let t = parse_todo(&todo_with(
            "BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT30S\r\nEND:VALARM\r\n",
        ))
        .unwrap();
        assert_eq!(t.notify, None);
        assert_eq!(parse_trigger("-PT120S"), Some(2));
    }

    #[test]
    fn alarm_triggers() {
        assert_eq!(parse_trigger("-PT15M"), Some(15));
        assert_eq!(parse_trigger("-PT1H30M"), Some(90));
        assert_eq!(parse_trigger("-P1D"), Some(1440));
        assert_eq!(parse_trigger("-P1W"), Some(10080));
        assert_eq!(parse_trigger("PT0S"), Some(0));
        assert_eq!(parse_trigger("PT9H"), Some(-540));
        assert_eq!(parse_trigger("P2D"), None);
        assert_eq!(trigger_text(-540), "PT9H");
        assert_eq!(parse_trigger("junk"), None);
        assert_eq!(trigger_text(90), "-PT90M");
        assert_eq!(trigger_text(120), "-PT2H");
        assert_eq!(trigger_text(2880), "-P2D");
    }

    #[test]
    fn broken_files_are_errors() {
        assert!(parse_todo("").is_err());
        assert!(parse_todo("BEGIN:VCALENDAR\nEND:VCALENDAR\n").is_err());
        assert!(parse_todo("BEGIN:VTODO\nSUMMARY:no uid\nEND:VTODO\n").is_err());
        assert!(parse_todo("BEGIN:VTODO\nUID:a\n").is_err());
    }

    #[test]
    fn a_todo_without_a_calendar_wrapper_is_read() {
        assert_eq!(
            parse_todo("BEGIN:VTODO\nUID:a\nSUMMARY:x\nEND:VTODO\n")
                .unwrap()
                .title,
            "x"
        );
    }
}

#[cfg(test)]
mod restored_date_tests {
    use super::restored_date;

    #[test]
    fn a_changed_date_goes_back_under_the_uid_and_parent_its_task_has_now() {
        let stored = "BEGIN:VTODO\r\nUID:water-as-it-was-se\r\n nt\r\nRECURRENCE-ID;VALUE=DATE:20270315\r\n\
X-EVOLUTION-CALDAV-ETAG:\"7\"\r\nRELATED-TO;RELTYPE=PARENT:trip\r\nBEGIN:VALARM\r\nUID:bell\r\n\
END:VALARM\r\nEND:VTODO\r\n";
        assert_eq!(
            restored_date(stored, "g-12", Some("g-7")),
            "BEGIN:VTODO\r\nUID:g-12\r\nRECURRENCE-ID;VALUE=DATE:20270315\r\n\
RELATED-TO;RELTYPE=PARENT:g-7\r\nBEGIN:VALARM\r\nUID:bell\r\nEND:VALARM\r\nEND:VTODO\r\n"
        );
        let alone = restored_date(stored, "g-12", None);
        assert!(!alone.contains("RELATED-TO"), "{alone}");
    }
}
