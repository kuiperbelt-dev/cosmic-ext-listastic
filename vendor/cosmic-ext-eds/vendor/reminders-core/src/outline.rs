//! Changing the order and nesting of tasks in a list: drag, keyboard moves, indent and outdent.
//!
//! Every function takes all tasks and returns copies of the ones that changed, ready to save. An empty result
//! means nothing changed. Order is renumbered 0, 1, 2 ... within the group of siblings, which is the tasks of one
//! list with the same parent (top-level tasks also share a section).

use crate::model::Task;
use crate::smart::by_default;

/// Whether `a` and `b` sit in the same group of siblings.
fn same_group(a: &Task, b: &Task) -> bool {
    a.list == b.list && a.parent == b.parent && (a.parent.is_some() || a.section == b.section)
}

/// Indexes of the group `like` belongs to, in display order. `skip` is left out.
fn group(tasks: &[Task], like: &Task, skip: Option<&str>) -> Vec<usize> {
    let mut v: Vec<usize> = (0..tasks.len())
        .filter(|&i| same_group(&tasks[i], like) && Some(tasks[i].uid.as_str()) != skip)
        .collect();
    v.sort_by(|&a, &b| by_default(&tasks[a], &tasks[b]).then(a.cmp(&b)));
    v
}

fn find(tasks: &[Task], uid: &str) -> Option<usize> {
    tasks.iter().position(|t| t.uid == uid)
}

fn has_children(tasks: &[Task], uid: &str) -> bool {
    tasks.iter().any(|t| t.parent.as_deref() == Some(uid))
}

/// Writes the order 0, 1, 2 ... for `members` (task indexes) and returns the tasks that differ from `tasks`.
fn renumber(tasks: &[Task], members: &[usize], moved: &Task) -> Vec<Task> {
    members
        .iter()
        .enumerate()
        .filter_map(|(n, &i)| {
            let mut t = if tasks[i].uid == moved.uid {
                moved.clone()
            } else {
                tasks[i].clone()
            };
            t.order = Some(n as i64);
            (t != tasks[i]).then_some(t)
        })
        .collect()
}

/// Puts `uid` next to `target` (after it when `after`), taking over the target's parent and section.
/// Does nothing across lists, when the move would nest a task that has subtasks, or inside itself.
pub fn place(tasks: &[Task], uid: &str, target: &str, after: bool) -> Vec<Task> {
    let (Some(x), Some(y)) = (find(tasks, uid), find(tasks, target)) else {
        return Vec::new();
    };
    if x == y || tasks[x].list != tasks[y].list {
        return Vec::new();
    }
    if tasks[y].parent.as_deref() == Some(uid) {
        return Vec::new();
    }
    if tasks[y].parent.is_some() && has_children(tasks, uid) {
        return Vec::new();
    }
    let mut moved = tasks[x].clone();
    moved.parent = tasks[y].parent.clone();
    moved.section = tasks[y].section.clone();
    let mut members = group(tasks, &tasks[y], Some(uid));
    let at = members
        .iter()
        .position(|&i| i == y)
        .expect("target is a member");
    members.insert(if after { at + 1 } else { at }, x);
    renumber(tasks, &members, &moved)
}

/// Moves `uid` one place up (`-1`) or down (`1`) among its siblings.
pub fn step(tasks: &[Task], uid: &str, delta: i32) -> Vec<Task> {
    let Some(x) = find(tasks, uid) else {
        return Vec::new();
    };
    let members = group(tasks, &tasks[x], None);
    let at = members.iter().position(|&i| i == x).expect("a member");
    let to = at as i64 + delta as i64;
    if to < 0 || to as usize >= members.len() {
        return Vec::new();
    }
    let other = &tasks[members[to as usize]].uid;
    place(tasks, uid, other, delta > 0)
}

/// Makes `uid` the last subtask of the sibling above it. One level only: a subtask, or a task that has
/// subtasks, cannot be indented.
pub fn indent(tasks: &[Task], uid: &str) -> Vec<Task> {
    let Some(x) = find(tasks, uid) else {
        return Vec::new();
    };
    if tasks[x].parent.is_some() || has_children(tasks, uid) {
        return Vec::new();
    }
    let members = group(tasks, &tasks[x], None);
    let at = members.iter().position(|&i| i == x).expect("a member");
    let Some(&above) = at.checked_sub(1).and_then(|p| members.get(p)) else {
        return Vec::new();
    };
    let mut moved = tasks[x].clone();
    moved.parent = Some(tasks[above].uid.clone());
    moved.section = tasks[above].section.clone();
    let mut kids = group(tasks, &moved, Some(uid));
    kids.push(x);
    renumber(tasks, &kids, &moved)
}

/// Makes a subtask a top-level task again, right after its parent.
pub fn outdent(tasks: &[Task], uid: &str) -> Vec<Task> {
    let Some(x) = find(tasks, uid) else {
        return Vec::new();
    };
    let Some(p) = tasks[x].parent.as_deref().and_then(|p| find(tasks, p)) else {
        return Vec::new();
    };
    let parent_uid = tasks[p].uid.clone();
    let mut v = place(tasks, uid, &parent_uid, true);
    if v.is_empty() {
        // The parent no longer exists in the list order, so the task stands alone.
        let mut t = tasks[x].clone();
        t.parent = None;
        v.push(t);
    }
    v
}

/// Renumbers the top-level tasks of `section` with `arriving` (task indexes) after the ones already there.
/// Every arriving task, and its subtasks, takes the section.
fn join_section(
    tasks: &[Task],
    list: &str,
    section: Option<&str>,
    arriving: &[usize],
) -> Vec<Task> {
    let mut like = Task::new("");
    like.list = list.to_string();
    like.section = section.map(str::to_string);
    let mut members = group(tasks, &like, None);
    members.retain(|i| !arriving.contains(i));
    members.extend_from_slice(arriving);
    let mut out = Vec::new();
    for (n, &i) in members.iter().enumerate() {
        let mut t = tasks[i].clone();
        if arriving.contains(&i) {
            t.parent = None;
            t.section = like.section.clone();
        }
        t.order = Some(n as i64);
        if t != tasks[i] {
            out.push(t);
        }
    }
    for t in tasks {
        let follows = t
            .parent
            .as_deref()
            .is_some_and(|p| arriving.iter().any(|&i| tasks[i].uid == p));
        let is_arriving = arriving.iter().any(|&i| tasks[i].uid == t.uid);
        if follows && !is_arriving && t.section != like.section {
            let mut t = t.clone();
            t.section = like.section.clone();
            out.push(t);
        }
    }
    out
}

/// Moves `uid` to the end of `section` in its list, as a top-level task. Nothing changes when it is already a
/// top-level task there.
pub fn into_section(tasks: &[Task], uid: &str, section: Option<&str>) -> Vec<Task> {
    let Some(x) = find(tasks, uid) else {
        return Vec::new();
    };
    if tasks[x].parent.is_none() && tasks[x].section.as_deref() == section {
        return Vec::new();
    }
    join_section(tasks, &tasks[x].list, section, &[x])
}

/// The tasks to change when the section `old` of `list` is renamed to `new`, or removed (`None`). Its
/// reminders stay in the list.
pub fn rename_section(tasks: &[Task], list: &str, old: &str, new: Option<&str>) -> Vec<Task> {
    if new == Some(old) {
        return Vec::new();
    }
    let here = |t: &Task| t.list == list && t.section.as_deref() == Some(old);
    let mut top: Vec<usize> = (0..tasks.len())
        .filter(|&i| here(&tasks[i]) && tasks[i].parent.is_none())
        .collect();
    top.sort_by(|&a, &b| by_default(&tasks[a], &tasks[b]).then(a.cmp(&b)));
    let mut out = join_section(tasks, list, new, &top);
    // Subtasks filed under the old name whose parent is elsewhere keep their parent.
    for t in tasks.iter().filter(|t| here(t) && t.parent.is_some()) {
        if !out.iter().any(|o| o.uid == t.uid) {
            let mut t = t.clone();
            t.section = new.map(str::to_string);
            out.push(t);
        }
    }
    out
}

/// The list's section names after `old` is renamed to `new` or removed, keeping their places.
pub fn rename_in_order(order: &[String], old: &str, new: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in order {
        let name = if name == old {
            new
        } else {
            Some(name.as_str())
        };
        if let Some(n) = name
            && !out.iter().any(|o| o == n)
        {
            out.push(n.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(uid: &str, order: Option<i64>) -> Task {
        let mut x = Task::new(uid);
        x.uid = uid.into();
        x.list = "l".into();
        x.order = order;
        x
    }

    fn apply(tasks: &mut [Task], changed: Vec<Task>) {
        for c in changed {
            let i = tasks.iter().position(|t| t.uid == c.uid).unwrap();
            tasks[i] = c;
        }
    }

    /// The uids of one group in display order.
    fn shown(tasks: &[Task], parent: Option<&str>, section: Option<&str>) -> Vec<String> {
        let mut like = Task::new("");
        like.list = "l".into();
        like.parent = parent.map(String::from);
        like.section = section.map(String::from);
        group(tasks, &like, None)
            .into_iter()
            .map(|i| tasks[i].uid.clone())
            .collect()
    }

    #[test]
    fn place_before_renumbers_the_group() {
        let mut v = vec![t("a", Some(0)), t("b", Some(1)), t("c", Some(2))];
        let changed = place(&v, "c", "a", false);
        assert_eq!(changed.len(), 3);
        apply(&mut v, changed);
        assert_eq!(shown(&v, None, None), ["c", "a", "b"]);
        let orders: Vec<_> = ["c", "a", "b"]
            .iter()
            .map(|u| v.iter().find(|t| &t.uid == u).unwrap().order)
            .collect();
        assert_eq!(orders, [Some(0), Some(1), Some(2)]);
    }

    #[test]
    fn dragging_up_over_two_rows_in_turn_ends_on_top() {
        let mut v = vec![t("a", Some(0)), t("b", Some(1)), t("c", Some(2))];
        for target in ["b", "a"] {
            let changed = place(&v, "c", target, false);
            apply(&mut v, changed);
        }
        assert_eq!(shown(&v, None, None), ["c", "a", "b"]);
    }

    #[test]
    fn place_after_the_last_and_unordered_tasks() {
        // No order yet: title order a, b, c is the starting point.
        let mut v = vec![t("a", None), t("b", None), t("c", None)];
        let changed = place(&v, "a", "c", true);
        apply(&mut v, changed);
        assert_eq!(shown(&v, None, None), ["b", "c", "a"]);
    }

    #[test]
    fn place_changes_only_what_moved() {
        let v = vec![t("a", Some(0)), t("b", Some(1)), t("c", Some(2))];
        let changed = place(&v, "b", "c", true);
        let uids: Vec<_> = changed.iter().map(|t| t.uid.as_str()).collect();
        assert_eq!(uids, ["c", "b"]);
    }

    #[test]
    fn place_onto_itself_or_across_lists_does_nothing() {
        let mut other = t("z", Some(0));
        other.list = "m".into();
        let v = vec![t("a", Some(0)), other];
        assert!(place(&v, "a", "a", true).is_empty());
        assert!(place(&v, "a", "z", true).is_empty());
        assert!(place(&v, "a", "missing", true).is_empty());
    }

    #[test]
    fn place_into_another_section_adopts_it() {
        let mut a = t("a", Some(0));
        a.section = Some("Kitchen".into());
        let mut b = t("b", Some(0));
        b.section = Some("Garage".into());
        let mut v = vec![a, b];
        let changed = place(&v, "a", "b", true);
        apply(&mut v, changed);
        assert_eq!(v[0].section.as_deref(), Some("Garage"));
        assert_eq!(shown(&v, None, Some("Garage")), ["b", "a"]);
        assert!(shown(&v, None, Some("Kitchen")).is_empty());
    }

    #[test]
    fn a_task_cannot_be_dropped_into_its_own_subtask() {
        let mut kid = t("kid", Some(0));
        kid.parent = Some("p".into());
        let v = vec![t("p", Some(0)), kid];
        assert!(place(&v, "p", "kid", false).is_empty());
    }

    #[test]
    fn a_task_with_subtasks_cannot_become_a_subtask_by_drag() {
        let mut kid = t("kid", Some(0));
        kid.parent = Some("p".into());
        let v = vec![t("p", Some(0)), kid, t("q", Some(1))];
        // q onto kid: fine (q has no subtasks). p onto kid's group would nest p: refused.
        assert!(!place(&v, "q", "kid", true).is_empty());
        let mut kid2 = t("kid2", Some(0));
        kid2.parent = Some("q".into());
        let mut w = v.clone();
        w.push(kid2);
        assert!(place(&w, "q", "kid", true).is_empty());
    }

    #[test]
    fn step_swaps_with_the_neighbor_and_stops_at_the_ends() {
        let mut v = vec![t("a", Some(0)), t("b", Some(1)), t("c", Some(2))];
        assert!(step(&v, "a", -1).is_empty());
        assert!(step(&v, "c", 1).is_empty());
        let changed = step(&v, "a", 1);
        apply(&mut v, changed);
        assert_eq!(shown(&v, None, None), ["b", "a", "c"]);
        let changed = step(&v, "c", -1);
        apply(&mut v, changed);
        assert_eq!(shown(&v, None, None), ["b", "c", "a"]);
    }

    #[test]
    fn indent_nests_under_the_sibling_above() {
        let mut p = t("p", Some(0));
        p.section = Some("Kitchen".into());
        let mut q = t("q", Some(1));
        q.section = Some("Kitchen".into());
        let mut v = vec![p, q];
        let changed = indent(&v, "q");
        apply(&mut v, changed);
        assert_eq!(v[1].parent.as_deref(), Some("p"));
        assert_eq!(v[1].section.as_deref(), Some("Kitchen"));
        assert_eq!(shown(&v, Some("p"), None), ["q"]);
    }

    #[test]
    fn indent_goes_last_among_existing_subtasks() {
        let mut k = t("k", Some(0));
        k.parent = Some("p".into());
        let mut v = vec![t("p", Some(0)), k, t("q", Some(1))];
        let changed = indent(&v, "q");
        apply(&mut v, changed);
        assert_eq!(shown(&v, Some("p"), None), ["k", "q"]);
    }

    #[test]
    fn indent_refuses_the_first_row_subtasks_and_parents() {
        let mut k = t("k", Some(0));
        k.parent = Some("p".into());
        let v = vec![t("p", Some(0)), k, t("q", Some(1))];
        assert!(indent(&v, "p").is_empty(), "first row, nothing above");
        assert!(indent(&v, "k").is_empty(), "already a subtask");
        let w = vec![t("a", Some(0)), t("p", Some(1)), {
            let mut k = t("k", Some(0));
            k.parent = Some("p".into());
            k
        }];
        assert!(indent(&w, "p").is_empty(), "has subtasks");
    }

    #[test]
    fn outdent_goes_right_after_the_parent() {
        let mut k = t("k", Some(0));
        k.parent = Some("p".into());
        k.section = Some("Kitchen".into());
        let mut p = t("p", Some(0));
        p.section = Some("Kitchen".into());
        let mut q = t("q", Some(1));
        q.section = Some("Kitchen".into());
        let mut v = vec![p, k, q];
        let changed = outdent(&v, "k");
        apply(&mut v, changed);
        assert_eq!(v[1].parent, None);
        assert_eq!(shown(&v, None, Some("Kitchen")), ["p", "k", "q"]);
    }

    #[test]
    fn outdent_of_a_top_level_task_does_nothing() {
        let v = vec![t("a", Some(0))];
        assert!(outdent(&v, "a").is_empty());
    }

    fn in_section(uid: &str, order: i64, section: Option<&str>) -> Task {
        let mut x = t(uid, Some(order));
        x.section = section.map(str::to_string);
        x
    }

    #[test]
    fn a_task_moved_into_an_empty_section_takes_its_subtasks() {
        let mut kid = in_section("kid", 0, None);
        kid.parent = Some("a".into());
        let mut v = vec![in_section("a", 0, None), in_section("b", 1, None), kid];
        let changed = into_section(&v, "a", Some("Shed"));
        apply(&mut v, changed);
        assert_eq!(shown(&v, None, Some("Shed")), ["a"]);
        assert_eq!(shown(&v, None, None), ["b"]);
        assert_eq!(v[2].section.as_deref(), Some("Shed"));
        assert_eq!(v[2].parent.as_deref(), Some("a"));
        assert!(into_section(&v, "a", Some("Shed")).is_empty());
    }

    #[test]
    fn a_subtask_moved_into_a_section_stands_on_its_own() {
        let mut kid = in_section("kid", 0, None);
        kid.parent = Some("a".into());
        let mut v = vec![in_section("a", 0, None), kid];
        let changed = into_section(&v, "kid", Some("Shed"));
        apply(&mut v, changed);
        assert_eq!(v[1].parent, None);
        assert_eq!(shown(&v, None, Some("Shed")), ["kid"]);
    }

    #[test]
    fn a_removed_section_leaves_its_tasks_after_the_others() {
        let mut v = vec![
            in_section("a", 0, None),
            in_section("c", 1, Some("Shed")),
            in_section("b", 0, Some("Shed")),
            in_section("z", 0, Some("Attic")),
        ];
        let changed = rename_section(&v, "l", "Shed", None);
        apply(&mut v, changed);
        assert_eq!(shown(&v, None, None), ["a", "b", "c"]);
        assert_eq!(shown(&v, None, Some("Attic")), ["z"]);
    }

    #[test]
    fn a_renamed_section_keeps_its_order_and_its_place() {
        let mut v = vec![
            in_section("b", 1, Some("Shed")),
            in_section("a", 0, Some("Shed")),
        ];
        let changed = rename_section(&v, "l", "Shed", Some("Barn"));
        apply(&mut v, changed);
        assert_eq!(shown(&v, None, Some("Barn")), ["a", "b"]);
        assert!(rename_section(&v, "l", "Barn", Some("Barn")).is_empty());
        assert!(rename_section(&v, "other", "Barn", None).is_empty());
        let order: Vec<String> = ["Attic", "Shed", "Yard"].map(String::from).to_vec();
        assert_eq!(
            rename_in_order(&order, "Shed", Some("Barn")),
            ["Attic", "Barn", "Yard"]
        );
        assert_eq!(
            rename_in_order(&order, "Shed", Some("Yard")),
            ["Attic", "Yard"]
        );
        assert_eq!(rename_in_order(&order, "Shed", None), ["Attic", "Yard"]);
    }
}
