//! What the computers of one person share of the kept parts (see `extras`): the JSON of the file on Drive, and
//! the merge of it with this computer's extras. No clock is read and nothing here touches a file or the network.
//!
//! `merge` compares three things: the extras here, what Drive holds, and the base, which is what the last
//! exchange left on both. A field changed on one side counts, clearing included. Changed on both, a value
//! beats a clearing, and of two values Drive's stays. Without a base both sides are added together.
//!
//! List ids are made on each computer, so the file names a list by its server's id (`Lists`). Series and
//! sections of a list this computer does not know are left on Drive as they are, and are not in the base.
//!
//! Keys this program does not know, and values it cannot hold, are kept and written back.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use serde_json::{Map, Value, json};

use crate::extras::{Extras, Kept, priority_from, priority_name};
use crate::model::{Due, new_uid};
use crate::repeat::Repeat;
use crate::series::{Series, entry_id, title_key};
use crate::store::Caps;

/// The newest form of the file this program reads and writes. A change that older programs would damage
/// raises it; new keys do not.
const FORMAT: u64 = 1;
/// The key of the base that names the extras file it was made with.
const FILE_ID: &str = "extras_id";
/// A random id written when the file is made, so that a file made anew is told from the one the base was
/// left on: not every service has file ids.
const MADE: &str = "made";
/// The key of the base that names each list's id on this computer.
const LOCAL_IDS: &str = "local_ids";
const DATE: &str = "%Y-%m-%d";
const TIME: &str = "%H:%M";

type Block = Map<String, Value>;

/// Why a shared file is neither merged nor written over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreadable {
    /// It does not parse.
    Broken,
    /// A newer program wrote it.
    Newer,
}

/// The content of the file on Drive, or of the base kept on this computer.
#[derive(Clone, Debug, PartialEq)]
pub struct Shared(Block);

impl Default for Shared {
    fn default() -> Shared {
        let mut doc = Block::new();
        doc.insert("format".into(), FORMAT.into());
        for part in ["tasks", "series", "lists"] {
            doc.insert(part.into(), Block::new().into());
        }
        Shared(doc)
    }
}

impl Shared {
    pub fn parse(text: &str) -> Result<Shared, Unreadable> {
        let Ok(Value::Object(mut doc)) = serde_json::from_str(text) else {
            return Err(Unreadable::Broken);
        };
        match doc.get("format").and_then(Value::as_u64) {
            Some(f) if f > FORMAT => return Err(Unreadable::Newer),
            Some(_) => {}
            None => return Err(Unreadable::Broken),
        }
        for part in ["tasks", "series", "lists"] {
            let blocks = doc.entry(part).or_insert_with(|| Block::new().into());
            if !blocks
                .as_object()
                .is_some_and(|b| b.values().all(Value::is_object))
            {
                return Err(Unreadable::Broken);
            }
        }
        Ok(Shared(doc))
    }

    pub fn to_text(&self) -> String {
        Value::Object(self.0.clone()).to_string()
    }

    /// This content as the base of a merge with the extras and lists that `base` was left by.
    pub fn stamped(mut self, base: &Shared) -> Shared {
        for key in [FILE_ID, LOCAL_IDS] {
            if let Some(value) = base.0.get(key) {
                self.0.insert(key.into(), value.clone());
            }
        }
        self
    }

    fn part(&self, part: &str) -> impl Iterator<Item = &String> {
        self.0
            .get(part)
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(Block::keys)
    }

    fn block(&self, part: &str, id: &str) -> Option<&Block> {
        self.0.get(part)?.get(id)?.as_object()
    }

    /// Writes a block; an empty one is removed.
    fn set(&mut self, part: &str, id: &str, block: Option<Block>) {
        let Some(Value::Object(blocks)) = self.0.get_mut(part) else {
            return;
        };
        match block.filter(|b| !b.is_empty()) {
            Some(b) => blocks.insert(id.to_string(), b.into()),
            None => blocks.remove(id),
        };
    }
}

/// The lists of this computer that have an id at their server.
#[derive(Clone, Debug, Default)]
pub struct Lists {
    /// Local id to server id, and whether the list's sections are shared.
    by_local: BTreeMap<String, (String, bool)>,
    by_server: BTreeMap<String, String>,
}

impl Lists {
    /// Whether no list takes part.
    pub fn is_empty(&self) -> bool {
        self.by_local.is_empty()
    }

    /// Sections are shared only for a list that keeps no `X-` properties; the others keep each task's
    /// section on their server. Of two local lists with one server id, the first takes part.
    pub fn add(&mut self, local: &str, server: &str, caps: &Caps) {
        if !self.by_server.contains_key(server) {
            self.by_server.insert(server.into(), local.into());
            self.by_local
                .insert(local.into(), (server.into(), !caps.props));
        }
    }

    fn server(&self, local: &str) -> Option<&str> {
        self.by_local.get(local).map(|(server, _)| server.as_str())
    }

    fn local(&self, server: &str) -> Option<&str> {
        self.by_server.get(server).map(String::as_str)
    }

    fn sections_of(&self, server: &str) -> Option<&str> {
        let local = self.local(server)?;
        self.by_local.get(local)?.1.then_some(local)
    }
}

/// What an exchange leaves: the extras for this computer, the content for Drive, and the base to keep.
#[derive(Debug)]
pub struct Exchanged {
    pub extras: Extras,
    pub drive: Shared,
    pub base: Shared,
}

/// Merges. `base` is `None` before the first exchange and `drive` while there is no file there. `dates` has
/// the date each reminder has in its list now, by UID, as far as it is known.
///
/// A Drive with no file, or an extras file that was lost, is never read as "everything was deleted": the base
/// counts only with the extras file it was made with (see `extras`) and the shared file it was left on (`MADE`).
/// The extras returned have the extras file's id.
pub fn merge(
    local: &Extras,
    base: Option<&Shared>,
    drive: Option<&Shared>,
    lists: &Lists,
    dates: &BTreeMap<String, NaiveDate>,
) -> Exchanged {
    let id = local.id.clone();
    let base = base.filter(|b| {
        drive.is_some_and(|d| d.0.get(MADE) == b.0.get(MADE))
            && id.is_some()
            && b.0.get(FILE_ID).and_then(Value::as_str) == id.as_deref()
    });
    let anew = drive.is_none();
    let id = id.unwrap_or_else(new_uid);
    let empty = Shared::default();
    let base = base.unwrap_or(&empty);
    let drive = drive.unwrap_or(&empty);
    let mut out = Exchanged {
        extras: local.clone(),
        drive: drive.clone(),
        base: Shared::default(),
    };
    out.extras.id = Some(id.clone());
    if anew {
        let made = Value::from(new_uid());
        out.drive.0.insert(MADE.into(), made.clone());
        out.base.0.insert(MADE.into(), made);
    }
    // Keys of the whole file that are not ours are Drive's.
    for (key, value) in &drive.0 {
        out.base.0.entry(key).or_insert_with(|| value.clone());
    }
    let ids: Block = lists
        .by_server
        .iter()
        .map(|(server, local)| (server.clone(), local.clone().into()))
        .collect();
    // A list that has another id here than at the last exchange was added anew: its old entries here are not
    // under the new id, so the base says nothing about what was removed.
    let same_list =
        |server: &str| base.0.get(LOCAL_IDS).and_then(|m| m.get(server)) == ids.get(server);

    let tasks: BTreeSet<&String> = local
        .tasks
        .keys()
        .chain(base.part("tasks"))
        .chain(drive.part("tasks"))
        .collect();
    let none = Block::new();
    for uid in tasks {
        let b = base.block("tasks", uid);
        let d = drive.block("tasks", uid).unwrap_or(&none);
        let held = local.tasks.get(uid).map(task_block);
        let l = view(held, b, |b| task_block(&kept(b)));
        let merged = merge_task(b.unwrap_or(&none), &l, d, dates.get(uid));
        let here = kept(&merged);
        if here.is_empty() {
            out.extras.tasks.remove(uid);
        } else {
            out.extras.tasks.insert(uid.clone(), here);
        }
        out.base.set("tasks", uid, Some(merged.clone()));
        out.drive.set("tasks", uid, Some(merged));
    }

    let ours = local
        .series
        .iter()
        .filter(|(_, s)| lists.server(&s.list).is_some())
        .map(|(id, _)| id);
    let series: BTreeSet<&String> = ours
        .chain(base.part("series"))
        .chain(drive.part("series"))
        .collect();
    let list_of = |b: &Block| text(b, "list").map(str::to_string);
    let mut merged: BTreeMap<String, Block> = BTreeMap::new();
    let mut handled = Vec::new();
    for id in series {
        let d = drive.block("series", id);
        if d.and_then(list_of)
            .is_some_and(|server| lists.local(&server).is_none())
        {
            continue;
        }
        let b = base
            .block("series", id)
            .filter(|b| list_of(b).is_some_and(|server| same_list(&server)));
        let held = local
            .series
            .get(id)
            .and_then(|s| Some(series_block(s, lists.server(&s.list)?)));
        let round = |b: &Block| match series_from(id, b, "") {
            Some(s) => series_block(&s, text(b, "list").unwrap_or_default()),
            None => Block::new(),
        };
        let l = if held.is_some() || b.is_some_and(|b| round(b).is_empty()) {
            Some(view(held, b, round))
        } else {
            None
        };
        handled.push(id);
        if let Some(block) = merge_series(b, l.as_ref(), d) {
            merged.insert(id.clone(), block);
        }
    }
    one_of_each(&mut merged, drive, &out.drive);
    for id in handled {
        let block = merged.remove(id);
        let here = block.as_ref().and_then(|b| {
            let local = lists.local(text(b, "list")?)?;
            series_from(id, b, local)
        });
        if let Some(s) = here {
            out.extras.series.insert(id.clone(), s);
        } else if local
            .series
            .get(id)
            .is_some_and(|s| lists.server(&s.list).is_some())
        {
            // One of a list not known here is not ours to end.
            out.extras.series.remove(id);
        }
        out.base.set("series", id, block.clone());
        out.drive.set("series", id, block);
    }

    let servers: BTreeSet<&str> = lists
        .by_server
        .keys()
        .map(String::as_str)
        .filter(|server| lists.sections_of(server).is_some())
        .collect();
    for server in servers {
        let Some(local_id) = lists.sections_of(server) else {
            continue;
        };
        let b = base.block("lists", server).filter(|_| same_list(server));
        let d = drive.block("lists", server).unwrap_or(&none);
        let names = local.sections(local_id);
        let held = (!names.is_empty()).then(|| list_block(&names));
        let l = view(held, b, |b| list_block(&names_in(b)));
        let b = b.unwrap_or(&none);
        let mut block = keys(b, &l, d);
        let names = merge_names(&names_in(b), &names_in(&l), &names_in(d));
        if !names.is_empty() {
            block.extend(list_block(&names));
        } else if block.get("sections").is_some_and(Value::is_array) {
            block.remove("sections");
        }
        out.extras.set_sections(local_id, &names_in(&block));
        out.base.set("lists", server, Some(block.clone()));
        out.drive.set("lists", server, Some(block));
    }
    out.base.0.insert(LOCAL_IDS.into(), ids.into());
    out.base.0.insert(FILE_ID.into(), id.into());
    out
}

/// One field: what changed on one side counts; changed on both, a value beats none and Drive's beats ours.
fn three(b: Option<&Value>, l: Option<&Value>, d: Option<&Value>) -> Option<Value> {
    let ours = l != b && (d == b || d.is_none());
    if ours { l } else { d }.cloned()
}

/// `three` for every key.
fn keys(b: &Block, l: &Block, d: &Block) -> Block {
    let all: BTreeSet<&String> = b.keys().chain(l.keys()).chain(d.keys()).collect();
    all.into_iter()
        .filter_map(|k| Some((k.clone(), three(b.get(k), l.get(k), d.get(k))?)))
        .collect()
}

/// This computer's block as the file would have it. `held` is what the extras hold, and `round` what they
/// make of a block: a key of the base they cannot hold is unchanged here, not cleared.
fn view(held: Option<Block>, base: Option<&Block>, round: impl Fn(&Block) -> Block) -> Block {
    let Some(base) = base else {
        return held.unwrap_or_default();
    };
    let can_hold = round(base);
    match held {
        Some(mut block) => {
            for (k, v) in base {
                if !can_hold.contains_key(k) && !block.contains_key(k) {
                    block.insert(k.clone(), v.clone());
                }
            }
            block
        }
        None if can_hold.is_empty() => base.clone(),
        None => Block::new(),
    }
}

/// A reminder's block. Its date is there only with its time, and where both sides changed it, it is the date
/// the list has, or else the later one.
fn merge_task(b: &Block, l: &Block, d: &Block, listed: Option<&NaiveDate>) -> Block {
    let mut out = keys(b, l, d);
    if !out.contains_key("time") {
        if [b, l, d].iter().any(|x| x.contains_key("time")) {
            out.remove("date");
        }
        return out;
    }
    let (was, ours, theirs) = (b.get("date"), l.get("date"), d.get("date"));
    let date = match (ours, theirs) {
        (Some(o), Some(t)) if ours != was && theirs != was && o != t => Some(match listed {
            Some(day) => day.format(DATE).to_string().into(),
            None if o.as_str() > t.as_str() => o.clone(),
            None => t.clone(),
        }),
        // A time that stays keeps a date, whichever side still has one.
        _ => three(was, ours, theirs).or_else(|| ours.or(theirs).cloned()),
    };
    if let Some(date) = date {
        out.insert("date".into(), date);
    }
    out
}

/// A series' block; `None` when it has ended.
fn merge_series(b: Option<&Block>, l: Option<&Block>, d: Option<&Block>) -> Option<Block> {
    let (l, d) = match (l, d) {
        (Some(l), Some(d)) => (l, d),
        // Gone on one side: it has ended, unless the other side changed it by hand.
        (one, other) => {
            let left = one.or(other)?;
            return b.is_none_or(|b| by_hand(b, left)).then(|| left.clone());
        }
    };
    let none = Block::new();
    let b = b.unwrap_or(&none);
    let mut out = keys(b, l, d);
    // The date it moved on to goes with its anchor day and the count of the rule.
    let (was, ours, theirs) = (text(b, "date"), text(l, "date"), text(d, "date"));
    let ahead = (ours != theirs).then(|| {
        if ours != was && (theirs == was || ours > theirs) {
            l
        } else {
            d
        }
    });
    if let Some(side) = ahead {
        for key in ["date", "anchor"] {
            match side.get(key) {
                Some(v) => out.insert(key.into(), v.clone()),
                None => out.remove(key),
            };
        }
    }
    // A rule changed by hand counts over one that only counted down.
    let (rule_was, rule_ours, rule_theirs) = (rule(b), rule(l), rule(d));
    let side = if rule_ours == rule_theirs {
        ahead
    } else if rule_theirs == rule_was {
        Some(l)
    } else {
        Some(d)
    };
    if let Some(v) = side.and_then(|s| s.get("repeat")) {
        out.insert("repeat".into(), v.clone());
    }
    Some(out)
}

/// The rule without how many times are left.
fn rule(b: &Block) -> String {
    let parts: Vec<&str> = text(b, "repeat")
        .unwrap_or_default()
        .split(';')
        .filter(|p| !p.to_ascii_uppercase().starts_with("COUNT="))
        .collect();
    parts.join(";")
}

/// Whether a person changed something of a series, and it did not only move on.
fn by_hand(was: &Block, now: &Block) -> bool {
    let moves = |k: &str| matches!(k, "date" | "anchor" | "repeat");
    rule(was) != rule(now)
        || was
            .keys()
            .chain(now.keys())
            .any(|k| !moves(k) && was.get(k) != now.get(k))
}

/// Ends the series that would show a reminder twice: one made from a reminder that repeats by itself, and
/// all but one for a list and title, Drive's before ours. The one that stays takes a time it lacks.
fn one_of_each(series: &mut BTreeMap<String, Block>, drive: &Shared, tasks: &Shared) {
    let own: BTreeSet<String> = tasks
        .part("tasks")
        .filter(|uid| {
            tasks
                .block("tasks", uid)
                .is_some_and(|b| b.contains_key("repeat"))
        })
        .map(|uid| entry_id(uid))
        .collect();
    series.retain(|id, _| !own.contains(id));
    let mut ids: Vec<String> = series.keys().cloned().collect();
    ids.sort_by_key(|id| drive.block("series", id).is_none());
    let mut stay: BTreeMap<(String, String), String> = BTreeMap::new();
    for id in ids {
        let block = &series[&id];
        let key = (
            text(block, "list").unwrap_or_default().to_string(),
            title_key(text(block, "title").unwrap_or_default()),
        );
        let Some(first) = stay.get(&key) else {
            stay.insert(key, id);
            continue;
        };
        let gone = series.remove(&id).unwrap_or_default();
        if let Some(kept) = series.get_mut(first) {
            for k in ["time", "notify"] {
                if let Some(v) = gone.get(k) {
                    kept.entry(k).or_insert_with(|| v.clone());
                }
            }
        }
    }
}

/// Section names: one added on either side stays and one removed on either side goes. When both changed the
/// order it is Drive's, then the names only this computer has.
fn merge_names(b: &[String], l: &[String], d: &[String]) -> Vec<String> {
    if l == b {
        return d.to_vec();
    }
    if d == b {
        return l.to_vec();
    }
    let reordered = |side: &[String]| {
        !side
            .iter()
            .filter(|n| b.contains(n))
            .eq(b.iter().filter(|n| side.contains(n)))
    };
    let (first, then) = if reordered(l) && !reordered(d) {
        (l, d)
    } else {
        (d, l)
    };
    let mut out: Vec<String> = Vec::new();
    for name in first.iter().chain(then) {
        let removed = b.contains(name) && !(l.contains(name) && d.contains(name));
        if !removed && !out.contains(name) {
            out.push(name.clone());
        }
    }
    out
}

fn text<'a>(b: &'a Block, key: &str) -> Option<&'a str> {
    b.get(key)?.as_str()
}

fn day(b: &Block) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text(b, "date")?, DATE).ok()
}

fn time(b: &Block) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(text(b, "time")?, TIME).ok()
}

fn number<T: TryFrom<i64>>(b: &Block, key: &str) -> Option<T> {
    T::try_from(b.get(key)?.as_i64()?).ok()
}

/// The block of the values given: `null` and `false` are absent.
fn block(value: Value) -> Block {
    let Value::Object(mut b) = value else {
        return Block::new();
    };
    b.retain(|_, v| !v.is_null() && *v != Value::Bool(false));
    b
}

fn task_block(k: &Kept) -> Block {
    block(json!({
        "date": k.due.map(|t| t.format(DATE).to_string()),
        "time": k.due.map(|t| t.format(TIME).to_string()),
        "repeat": k.repeat,
        "anchor": k.anchor,
        "priority": k.priority.map(priority_name),
        "notify": k.notify,
        "flagged": k.flagged,
        "section": k.section,
        "order": k.order,
        "collapsed": k.collapsed,
        "parent": k.parent,
        "made": k.made,
    }))
}

fn kept(b: &Block) -> Kept {
    let flag = |key: &str| b.get(key).and_then(Value::as_bool).unwrap_or(false);
    let owned = |key: &str| text(b, key).map(str::to_string);
    Kept {
        due: day(b).zip(time(b)).map(|(d, t)| NaiveDateTime::new(d, t)),
        repeat: owned("repeat"),
        anchor: number(b, "anchor"),
        priority: text(b, "priority").and_then(priority_from),
        notify: number(b, "notify"),
        flagged: flag("flagged"),
        section: owned("section"),
        order: number(b, "order"),
        collapsed: flag("collapsed"),
        parent: owned("parent"),
        made: flag("made"),
    }
}

fn series_block(s: &Series, server: &str) -> Block {
    block(json!({
        "list": server,
        "title": s.title,
        "repeat": s.repeat.rrule(),
        "date": s.next.date().format(DATE).to_string(),
        "time": s.next.time().map(|t| t.format(TIME).to_string()),
        "notify": s.notify,
        "anchor": s.anchor_day,
    }))
}

fn series_from(id: &str, b: &Block, list: &str) -> Option<Series> {
    let date = day(b)?;
    Some(Series {
        id: id.to_string(),
        list: list.to_string(),
        title: text(b, "title").unwrap_or_default().to_string(),
        repeat: Repeat::from_rrule(text(b, "repeat")?),
        next: time(b).map_or(Due::Date(date), |t| Due::DateTime(date.and_time(t))),
        notify: number(b, "notify"),
        anchor_day: number(b, "anchor"),
    })
}

fn list_block(names: &[String]) -> Block {
    block(json!({ "sections": names }))
}

fn names_in(b: &Block) -> Vec<String> {
    b.get("sections")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
#[path = "shared_tests.rs"]
mod tests;
