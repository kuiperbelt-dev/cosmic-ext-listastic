#!/usr/bin/env python3
"""Random edits of random repeating events, and whether each left the right days. For the test `random_edits` in
eds-calendar, which carries the edits out:

  random-edits.py make N SEED             one edit a line, on standard output
  random-edits.py check N SEED < RESULTS  what each left, a line each; prints what is wrong, and exits 1 for it

A line of an edit has, with tabs between: number, scope, start of the occurrence, new start, new end (New York), 1 for
all-day, new rule or -, new title or -, and the event with \\r for each line end. A result has the number, a tab and
"OK " with what is stored then, or "ERR " with the reason of a refusal. SHOW=N prints N examples of each kind.

The days of a rule are found by looking at every day, not the way eds-calendar does.
"""

import os
import random
import re
import sys
from collections import Counter
from datetime import date, datetime, timedelta
from zoneinfo import ZoneInfo

NY = "America/New_York"
CODES = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"]
END = datetime(2031, 1, 1)
FORM = "%Y%m%dT%H%M%S"


def month_length(y, m):
    return (date(y + (m == 12), m % 12 + 1, 1) - date(y, m, 1)).days


def in_zone(t, a, b):
    return t.replace(tzinfo=ZoneInfo(a)).astimezone(ZoneInfo(b)).replace(tzinfo=None)


def clock_changes(t, tz):
    """Whether the clocks of `tz` or New York change within some hours of `t`."""
    hours = timedelta(hours=4)
    away = lambda t, zone: in_zone(t, tz, zone) - in_zone(t, tz, "UTC") if zone != tz else in_zone(t, tz, "UTC") - t
    return any(away(t - hours, z) != away(t + hours, z) for z in (tz, NY))


def rule_days(rule, start, until, limit):
    """The starts of a series, by trying each day."""
    part = dict(p.split("=", 1) for p in rule.split(";"))
    freq, step = part["FREQ"], int(part.get("INTERVAL", 1))
    count = int(part["COUNT"]) if "COUNT" in part else None
    listed = lambda name: part[name].split(",") if name in part else None
    weekdays = listed("BYDAY") and [(int(x[:-2] or 0), CODES.index(x[-2:])) for x in listed("BYDAY")]
    monthdays = listed("BYMONTHDAY") and [int(x) for x in listed("BYMONTHDAY")]
    months = listed("BYMONTH") and [int(x) for x in listed("BYMONTH")]
    first = CODES.index(part.get("WKST", "MO"))
    s = start.date()
    week = lambda d: d - timedelta((d.weekday() - first) % 7)

    def named(d):
        length = month_length(d.year, d.month)
        if monthdays and d.day not in monthdays and d.day - length - 1 not in monthdays:
            return False
        if not weekdays:
            return True
        for nth, weekday in weekdays:
            if weekday != d.weekday():
                continue
            if nth == 0 or freq in ("DAILY", "WEEKLY"):
                return True
            if nth in ((d.day - 1) // 7 + 1, -((length - d.day) // 7 + 1)):
                return True
        return False

    def has(d):
        if months and d.month not in months:
            return False
        if freq == "DAILY":
            return (d - s).days % step == 0 and named(d)
        if freq == "WEEKLY":
            in_week = named(d) if weekdays else d.weekday() == s.weekday()
            return (week(d) - week(s)).days // 7 % step == 0 and in_week
        if freq == "MONTHLY" and ((d.year - s.year) * 12 + d.month - s.month) % step:
            return False
        if freq == "YEARLY" and ((d.year - s.year) % step or not months and d.month != s.month):
            return False
        return named(d) if weekdays or monthdays else d.day == s.day

    out, d = [start], s
    while d < limit.date() and not (count and len(out) >= count):
        d += timedelta(1)
        at = datetime.combine(d, start.time())
        if until and at > until:
            break
        if has(d):
            out.append(at)
    return out


def value_of(line):
    head, value = line.split(":", 1)
    name, *params = head.split(";")
    return name, dict(x.split("=", 1) for x in params), value


def wall(value, params, tz):
    if len(value) == 8:
        return datetime.strptime(value, "%Y%m%d")
    if value.endswith("Z"):
        return in_zone(datetime.strptime(value, FORM + "Z"), "UTC", tz)
    at = datetime.strptime(value, FORM)
    zone = params.get("TZID", tz)
    return at if zone == tz else in_zone(at, zone, tz)


def expand(text, limit=END):
    """All days as (start in the zone of the series, end, title, changed, place in the series), what is not as it should
    be stored, and how many extra dates are on a day of the rule."""
    events, one = [], None
    for line in text.split("\\r"):
        if line == "BEGIN:VEVENT":
            one = []
        elif line == "END:VEVENT":
            events.append(one)
        elif line:
            one.append(value_of(line))
    lines = lambda e, name: [x for x in e if x[0] == name]
    text_of = lambda e, name: lines(e, name)[0][2]
    out, issues, twice = [], [], 0
    for uid in dict.fromkeys(text_of(e, "UID") for e in events):
        own = [e for e in events if text_of(e, "UID") == uid]
        changed = [e for e in own if lines(e, "RECURRENCE-ID")]
        series = [e for e in own if not lines(e, "RECURRENCE-ID")]
        if len(series) != 1:
            issues.append("not one series")
            continue
        series = series[0]
        _, params, value = lines(series, "DTSTART")[0]
        tz = "UTC" if value.endswith("Z") else params.get("TZID", NY)
        all_day = len(value) == 8

        def at(e, name):
            _, params, value = lines(e, name)[0]
            return wall(value, params, tz)

        start = at(series, "DTSTART")
        length = at(series, "DTEND") - start
        starts = [start]
        if len(lines(series, "RRULE")) > 1:
            issues.append("two rules")
        for _, _, rule in lines(series, "RRULE"):
            until = re.search("UNTIL=([^;]+)", rule)
            if until:
                if (len(until[1]) == 8) != all_day:
                    issues.append("end of another type")
                until = wall(until[1], {}, tz) + timedelta(hours=23 if len(until[1]) == 8 else 0)
            starts = rule_days(rule, start, until, limit)
        dates = {}
        for name in ("RDATE", "EXDATE"):
            each = [(p, x) for _, p, v in lines(series, name) for x in v.split(",")]
            if any((len(x) == 8) != all_day for _, x in each):
                issues.append("date of another type")
            dates[name] = [wall(x, p, tz) for p, x in each]
        extra, skipped = dates["RDATE"], dates["EXDATE"]
        if len(set(skipped)) < len(skipped):
            issues.append("day skipped twice")
        if any(t < start for t in extra):
            issues.append("extra date before the start")
        twice += len(set(starts) & set(extra))
        starts = sorted(set(starts + extra))
        places = [at(e, "RECURRENCE-ID") for e in changed]
        if len(set(places)) < len(places):
            issues.append("two days at one place")
        for e, place in zip(changed, places):
            if place not in starts and place < limit:
                issues.append("changed day without a place")
            if place in skipped:
                issues.append("changed day skipped")
            if not lines(e, "STATUS"):
                out.append((at(e, "DTSTART"), at(e, "DTEND"), text_of(e, "SUMMARY"), True, place))
        gone = skipped + places
        out += [(t, t + length, text_of(series, "SUMMARY"), False, t) for t in starts if t not in gone]
    return sorted(out), issues, twice


def dated(name, t, tz, all_day):
    if all_day:
        return f"{name};VALUE=DATE:{t:%Y%m%d}"
    if tz == "UTC":
        return f"{name}:{t:{FORM}}Z"
    return f"{name}:{t:{FORM}}" if tz == "float" else f"{name};TZID={tz}:{t:{FORM}}"


def random_rule(r, kind, start):
    """A rule, and the start for it."""
    step = r.choice([1, 1, 1, 2, 3])
    every = f";INTERVAL={step}" if step > 1 else ""
    if kind == "daily":
        return "FREQ=DAILY" + every, start
    if kind == "weekly":
        days = {start.weekday()} | {r.randrange(7) for _ in range(r.randint(0, 3))}
        rule = "FREQ=WEEKLY" + every
        if r.random() < 0.85:
            rule += ";BYDAY=" + ",".join(CODES[d] for d in sorted(days))
        if r.random() < 0.3:
            rule += ";WKST=" + r.choice(["SU", "MO", "SA"])
        return rule, start
    length = month_length(start.year, start.month)
    if r.random() < 0.3:
        start = start.replace(day=min(length, r.choice([29, 30, 31])))
    code, from_end = CODES[start.weekday()], length - start.day
    how = r.randrange(5)
    rule = ("FREQ=MONTHLY" if kind == "monthly" else "FREQ=YEARLY") + every
    if kind == "yearly" and (how in (1, 2, 4) or r.random() < 0.5):
        rule += f";BYMONTH={start.month}"
    names = [
        "",
        f";BYDAY={(start.day - 1) // 7 + 1}{code}",
        f";BYDAY=-{from_end // 7 + 1}{code}",
        f";BYMONTHDAY={start.day}",
        f";BYMONTHDAY=-{from_end + 1}",
    ]
    return rule + names[how], start


def random_event(r, kind):
    tz = r.choice([NY, NY, NY, "UTC", "float", "Europe/Berlin", "Asia/Tokyo"])
    all_day = r.random() < 0.25
    if all_day:
        tz = NY
    hour, minute = (0, 0) if all_day else (r.choice([9, 12, 18, 23, 1]), r.choice([0, 30]))
    start = datetime(r.choice([2026, 2027]), r.randint(1, 12), r.randint(1, 28), hour, minute)
    rule, start = random_rule(r, kind, start)
    zone = NY if tz == "float" else tz
    span = {"daily": 25, "weekly": 90, "monthly": 500, "yearly": 1500}[kind]
    days = rule_days(rule, start, None, start + timedelta(span))
    end = r.choice(["none", "until", "count", "until"])
    if end == "count":
        rule += f";COUNT={len(days)}"
    if end == "until":
        last = days[-1]
        if all_day:
            rule += f";UNTIL={last:%Y%m%d}"
        else:
            rule += f";UNTIL={last:{FORM}}" if tz == "float" else f";UNTIL={in_zone(last, zone, 'UTC'):{FORM}}Z"
    length = timedelta(days=r.choice([1, 1, 2])) if all_day else timedelta(minutes=r.choice([30, 60, 90]))
    some = lambda n: r.sample(days, min(n, len(days)))
    skipped = some(r.choice([0, 1, 2])) if len(days) > 3 else []
    if len(days) > 3 and r.random() < 0.1:
        # Nothing is shown before the third day.
        skipped = days[:2]
    extra = []
    if r.random() < 0.3:
        for _ in range(r.randint(1, 2)):
            t = r.choice(days) + timedelta(r.choice([1, 2, 3, -1]))
            if t not in days + extra and t > start:
                extra.append(t)
    if end == "until" and r.random() < 0.15:
        extra += [days[-1] + timedelta(n) for n in (r.randint(30, 40), r.randint(60, 70))]
    changed = some(r.choice([0, 1, 2, 3])) + (extra[:1] if r.random() < 0.4 else [])
    changed = [d for d in changed if d not in skipped]
    when = lambda name, t: dated(name, t, tz, all_day)
    lines = ["BEGIN:VEVENT", "UID:s", "SUMMARY:Gym", when("DTSTART", start), when("DTEND", start + length)]
    lines.append("RRULE:" + rule)
    if skipped:
        values = [when("X", t).split(":")[1] for t in skipped[1:]]
        lines.append(",".join([when("EXDATE", skipped[0])] + values))
    lines += [when("RDATE", t) for t in extra] + ["END:VEVENT"]
    for n, place in enumerate(changed):
        title = f"Own{n}" if r.random() < 0.5 else "Gym"
        at = place + (timedelta(r.choice([0, 0, 1])) if all_day else timedelta(hours=r.choice([0, 2, 3])))
        lines += ["BEGIN:VEVENT", "UID:s", "SUMMARY:" + title, when("RECURRENCE-ID", place)]
        lines += [when("DTSTART", at), when("DTEND", at + length), "END:VEVENT"]
    return dict(text="\\r".join(lines) + "\\r", start=start, tz=zone, all_day=all_day, kind=kind, rule=rule, extra=extra)


def random_edits(n, seed):
    r, cases = random.Random(seed), []
    while len(cases) < n:
        case = random_event(r, r.choice(["daily", "weekly", "weekly", "monthly", "monthly", "monthly", "yearly"]))
        before, issues, _ = expand(case["text"])
        if issues or not before:
            continue
        last = min(before[0][0] + timedelta(1200), END - timedelta(70))
        day = r.choice([e for e in before if e[0] < last])
        if sum(e[0] == day[0] for e in before) > 1:
            continue
        scope = r.choice(["all", "following", "all", "following", "delete"])
        act = r.choice(["title", "time", "date", "date", "length", "both", "rule"])
        by, length = timedelta(0), day[1] - day[0]
        if act in ("date", "both"):
            by = timedelta(r.choice([-1, 1, 1, 2, -2, 3, -3, 7]))
        if act in ("time", "both") and not case["all_day"]:
            by += timedelta(hours=r.choice([1, -1, 3, -2]))
        if act == "length":
            length += timedelta(1) if case["all_day"] else timedelta(minutes=30)
        rules = ["FREQ=DAILY", "FREQ=WEEKLY", "FREQ=MONTHLY", "FREQ=DAILY;COUNT=20"]
        case.update(before=before, day=day, scope=scope, act=act, by=by, length=length)
        case["new"] = r.choice(rules) if act == "rule" and scope != "delete" else "-"
        if case["new"] == case["rule"]:
            continue
        start = day[0] + by
        times = [start, start + length]
        if not case["all_day"]:
            ends = [case["start"], case["start"] + by, *times, *day[:2]]
            if any(clock_changes(t, case["tz"]) for t in ends):
                # How long an event is over that hour can be told in two ways.
                continue
            times = [in_zone(t, case["tz"], NY) for t in times]
        title = "New" if act == "title" else "-"
        fields = [len(cases), scope, f"{day[0]:{FORM}}", *(f"{t:{FORM}}" for t in times)]
        fields += [int(case["all_day"]), case["new"], title, case["text"]]
        case["line"] = "\t".join(map(str, fields))
        cases.append(case)
    return cases


def wrong(case, after, issues):
    """What is wrong with the days `after`."""
    found, before, day = set(issues), case["before"], case["day"]
    scope, act, cut = case["scope"], case["act"], day[4]
    limit = END - timedelta(70)
    seen = lambda days, n: [e[:n] for e in days if e[0] < limit]
    keep = [e for e in before if e[4] < cut] if scope != "all" else []
    if scope == "delete":
        return found | ({"wrong days"} if seen(keep, 4) != seen(after, 4) else set())
    if act == "rule":
        # The time of a changed day is its own.
        at = lambda e: (e[0].date(), None if day[3] else e[0].time())
        near = [at(day)] + ([(cut.date(), None)] if day[3] else [])
        if not any(at(e) in near or day[3] and (e[4].date(), None) in near for e in after):
            found.add("edited day gone")
        if scope == "following" and [e[:4] for e in keep] != [e[:4] for e in after if e[4] < cut]:
            found.add("days before the edit changed")
        return found
    move = [e for e in before if e not in keep]

    def new(e):
        title = "New" if act == "title" and e[2] in (day[2], "Gym") else e[2]
        length = case["length"] if act == "length" and (not e[3] or e[4] == cut) else e[1] - e[0]
        return (e[0] + case["by"], e[0] + case["by"] + length, title)

    want, got = sorted([e[:3] for e in keep] + [new(e) for e in move]), sorted(e[:3] for e in after)
    edited = new(day)
    if not any((e[0], e[2]) == (edited[0], edited[2]) for e in got):
        found.add("edited day not where it was put")
    past_rule = scope == "following" and all(e[4] in case["extra"] for e in move)
    if past_rule or case["kind"] in ("daily", "weekly") or (cut + case["by"]).date() == cut.date():
        # All go by one distance.
        if seen(want, 3) != seen(got, 3):
            found.add("wrong days")
        return found
    # One a month or a year: a day of its own for each, in the same number as before.
    kept = [e[:3] for e in keep]
    long_before = min(day[0], edited[0]) - timedelta(31)
    early = lambda days: [e for e in days if e[0] < long_before]
    if Counter(kept) - Counter(got) or scope == "following" and early(kept) != early(got):
        found.add("days before the edit changed")
    own = lambda days: sum(e[2].startswith("Own") for e in days)
    if own(before) > own(after):
        found.add("changed day lost")
    # An extra date can fall on a day of the rule.
    fewer = range(len(case["extra"]) + 1)
    if "UNTIL" in case["rule"] and max(want[-1][0], got[-1][0]) < limit and len(want) - len(got) not in fewer:
        found.add("number of days")
    return found


def shown(e):
    return f"{e[0]:%y-%m-%d %H:%M} to {e[1]:%d %H:%M} {e[2]}{' (changed)' if e[3] else ''}"


def can_lack(rule, d):
    """Whether some months lack the day that such a rule names for `d`."""
    from_end = month_length(d.year, d.month) - d.day + 1
    if "BYDAY" in rule:
        return d.day > 28 or "BYDAY=-5" in rule
    return (from_end if "BYMONTHDAY=-" in rule else d.day) > 28


def known(case, found, twice):
    """Why `found` is accepted after this edit, which left `twice` extra dates on days of the rule; None when it is not."""
    rule, cut = case["rule"], case["day"][4]
    if case["act"] == "rule" and case["scope"] == "all":
        if found == "edited day gone" and "COUNT" in case["new"]:
            return "the new rule ends before that day, and Calendar asks first"
        if found == "extra date before the start":
            return "the new rule has its first day after an extra date"
        return None
    if case["kind"] not in ("monthly", "yearly"):
        return None
    if found == "extra date before the start" and case["scope"] == "all":
        return "an extra date moves by another distance than the first day"
    places = ("changed day skipped", "changed day lost", "edited day not where it was put", "number of days")
    if twice and found in places:
        return "an extra date falls on another day of the series"
    days = [cut, case["start"]]
    if not any(can_lack(rule, d) or can_lack(rule, d + case["by"]) for d in days):
        return None
    if found in ("number of days", "changed day lost"):
        return "some months lack the old or the new day"
    if found == "days before the edit changed" and cut in case["extra"]:
        return "nothing is shown before an extra date, and the rule gets days in more months"
    if "COUNT" in rule and found in ("edited day not where it was put", "changed day without a place"):
        return "a rule that counts ends in another month when some months lack the old or the new day"
    return None


def main():
    what, n, seed = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
    cases = random_edits(n, seed)
    if what == "make":
        print("\n".join(c["line"] for c in cases))
        return 0
    states, bad, passed = Counter(), {}, Counter()
    for number, (case, line) in enumerate(zip(cases, sys.stdin, strict=True)):
        at, result = line.rstrip("\n").split("\t")
        assert int(at) == number
        if result in ("ERR count-rule", "ERR moved-instance"):
            states[result] += 1
            continue
        if not result.startswith("OK "):
            bad.setdefault((result,), []).append((case, result, []))
            continue
        states["compared"] += 1
        after, issues, twice = expand(result[3:])
        for found in wrong(case, after, issues):
            why = known(case, found, twice)
            if why:
                passed[found, why] += 1
            else:
                bad.setdefault((found, case["kind"], case["scope"]), []).append((case, result, after))
    print(", ".join(f"{k}: {v}" for k, v in states.items()))
    for (found, why), times in passed.most_common():
        print(f"accepted {times}: {found} ({why})")
    for kind, some in sorted(bad.items(), key=lambda x: -len(x[1])):
        print(f"WRONG {len(some)}: {', '.join(kind)}")
        some.sort(key=lambda x: len(x[0]["text"]))
        for case, result, after in some[: int(os.environ.get("SHOW", 1))]:
            print(f"  {case['act']} {case['new']}, zone {case['tz']}, by {case['by']}, from {shown(case['day'])}")
            print("  " + case["text"].replace("\\r", "\n  ") + "-->\n  " + result.replace("\\r", "\n  "))
            print("  before:", *map(shown, case["before"][:9]), sep="\n    ")
            print("  after:", *map(shown, after[:9]), sep="\n    ")
    return 1 if bad else 0


sys.exit(main())
