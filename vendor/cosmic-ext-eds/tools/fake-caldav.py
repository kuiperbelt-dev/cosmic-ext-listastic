#!/usr/bin/env python3
"""A CalDAV server with server-side scheduling, for tests: one calendar at /cal/ on 127.0.0.1.

  fake-caldav.py [--delay SECONDS] [--tasks] [--port PORT] DIR

--delay holds every answer back for that long, as a slow server does; DIR/delay, when present, is read for each
request and replaces it. --port is where it listens, a free one without it. --tasks makes the calendar a task list (VTODO). DIR holds the calendar: every *.ics there is an object. The server writes DIR/port once it listens,
and keeps each PUT's body as DIR/puts/NNN.ics, which is what a real server would schedule from. It
sends nothing anywhere.

For account discovery it also answers as the principal and home of that one calendar. DIR/color, when
present, holds the calendar's color. DIR/refuse, when present, holds the status every PUT is refused with. DIR/allow,
when present, holds how many more PUTs are taken; after them every PUT and DELETE is refused with 503. DIR/mute, when
present, makes the server take the PUT and close the connection without an answer, once "allow" is used up.
DIR/places, when present, says what happens to a PUT with a changed day (a VEVENT with RECURRENCE-ID) on a time
its series does not have, or skips: "refuse" answers 409, "drop" stores the object without that day (needs
python3-dateutil). DIR/forget, when present, holds a text, and a VEVENT that contains it is never stored. DIR/noetag,
when present, leaves the ETag out of the answer to a PUT, as a server does that stores something else than it was sent.
DIR/counted, when present, gives an object another ETag with every PUT, also with one that leaves it as it was.
DIR/lag, when present, holds for how many seconds after a PUT a GET still answers with what was there before, and
with the ETag of that, or with "unnamed" after the number another one. With "first" after the number, PUTs that follow
within that time do not count: what was there before the first of them is answered,
and lists give its ETag as well. "base" is like "first", and what is answered stays the same one for every PUT as long as
DIR/lag is there.
DIR/drop, when present, holds names of properties, and a PUT is stored without those lines; "VALARM" is every alarm.
DIR/cut, when present, holds "N SKIP": after SKIP more PUTs the next N end with the connection closed, unanswered and not
stored. DIR/end, when present, ends the server at the next PUT, which is not stored.
DIR/after, when present, holds "N|a=>b": right after the Nth PUT from then on another device replaces a with b in that
object; with "a&c=>reset" it takes out every VEVENT that contains a or c, and with "=>touch" every object gets another
ETag. DIR/busy, when present, holds "N STATUS SKIP": after SKIP more PUTs the next N are answered with that status.
DIR/before does the same right before the Nth PUT is looked at. DIR/titles, when present, holds how titles
are stored: "nfc" composes accents, "amp" writes & as &amp;, "untitled" names an empty one "(No title)",
"mark" adds a line of the server's own to every VEVENT without one, and "trim" stores notes without blanks at the end of a
line, with a blank before each line break.
DIR/spread, when present, makes the server do to changed days what Google Calendar does, when a PUT has another series
than the one stored. Another start: every changed day starts at the time of its RECURRENCE-ID and keeps its end.
Another length: it gets that length. Another title or notes: it gets those, also over its own (Google mostly leaves a
title of its own alone). Another place: only a day with the old one gets it. A day whose RECURRENCE-ID is no time of the series is left out. A changed day that was taken
away comes back with the series' texts and times once the series has its place again. All get the highest SEQUENCE,
the last day brought back one more, and a PUT with a lower one than is stored of the same day is answered with 409 and
noted in DIR/refusals.
With "over" in it, that day also takes the place of one that comes in the same PUT that no longer skips the place.
The PUT is answered without an ETag.
A PUT or DELETE with If-Match is refused with 412 unless that is the object's ETag, and a PUT with If-None-Match when
there is an object.
DIR/noget, when present, holds the status that every GET is answered with.
DIR/delaydelete, when present, holds how many seconds a DELETE waits before it is carried out and answered.
Every request's method and path are added to DIR/requests.
"""

import argparse
import hashlib
import os
import re
import threading
import time
import unicodedata
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from xml.sax.saxutils import escape

parser = argparse.ArgumentParser()
parser.add_argument("--delay", type=float, default=0.0)
parser.add_argument("--tasks", action="store_true")
parser.add_argument("--port", type=int, default=0)
parser.add_argument("dir")
args = parser.parse_args()
root = args.dir
component = "VTODO" if args.tasks else "VEVENT"
os.makedirs(os.path.join(root, "puts"), exist_ok=True)
lock = threading.Lock()


def objects():
    return sorted(n for n in os.listdir(root) if n.endswith(".ics"))


def read(name):
    with open(os.path.join(root, name), "rb") as f:
        return f.read()


def text_of(name):
    """What a control file says; None when it is not there."""
    try:
        return read(name).decode().strip()
    except OSError:
        return None


def moment(line, zone):
    """The times a date line names, in UTC for a line in UTC or with a TZID; `zone` counts for one without."""
    from datetime import datetime, timezone
    from zoneinfo import ZoneInfo

    params, values = line.split(":", 1)
    named = re.search(r"TZID=([^;:]+)", params)
    own = ZoneInfo(named[1].strip('"').split("freeassociation.sourceforge.net/")[-1]) if named else zone
    out = []
    for v in values.strip().split(","):
        t = datetime.strptime(v.rstrip("Z"), "%Y%m%dT%H%M%S" if "T" in v else "%Y%m%d")
        if v.endswith("Z"):
            t = t.replace(tzinfo=timezone.utc).astimezone(zone).replace(tzinfo=None)
        elif "T" in v:
            t = t.replace(tzinfo=own).astimezone(zone).replace(tzinfo=None)
        out.append(t)
    return out


def lines(event, name):
    """The lines `name` of an event, unfolded."""
    event = re.sub(r"\r?\n[ \t]", "", event)
    return re.findall(r"(?m)^%s[;:][^\r\n]*" % name, event)


def zone_of(start):
    """The zone that a DTSTART line names."""
    from zoneinfo import ZoneInfo

    named = re.search(r"TZID=([^;:]+)", start)
    return ZoneInfo(named[1].split("freeassociation.sourceforge.net/")[-1] if named else "UTC")


def places(series):
    """A test for whether the time of a date line is one of the series' own, and none it skips."""
    from datetime import timedelta

    from dateutil.rrule import rrulestr

    start = lines(series, "DTSTART")[0]
    zone = zone_of(start)
    first = moment(start, zone)[0]
    dates = lambda name: [t for l in lines(series, name) for t in moment(l, zone)]
    extra, skipped = dates("RDATE") + [first], dates("EXDATE")
    rules = []
    for rule in lines(series, "RRULE"):
        rule = rule.rsplit(":", 1)[1].strip()
        until = re.search(r"UNTIL=([0-9TZ]+)", rule)
        if until:
            rule = rule.replace(until[1], moment(":" + until[1], zone)[0].strftime("%Y%m%dT%H%M%S"))
        rules.append(rrulestr(rule, dtstart=first))

    def fits(line):
        at = moment(line, zone)[0]
        if ("T" in line.rsplit(":", 1)[1]) != ("T" in start.rsplit(":", 1)[1]) or at in skipped:
            return False
        near = lambda r: r.between(at - timedelta(minutes=1), at + timedelta(minutes=1), inc=True)
        return at in extra or any(at in near(r) for r in rules)

    return fits


def without_place(vevents):
    """The changed days among `vevents` whose RECURRENCE-ID is no time of the series."""
    days = [e for e in vevents if lines(e, "RECURRENCE-ID")]
    series = [e for e in vevents if e not in days]
    if not series:
        return days
    fits = places(series[0])
    return [d for d in days if not fits(lines(d, "RECURRENCE-ID")[0])]


# By object, the places that changed days were taken away from, as a RECURRENCE-ID line says them.
left = {}
# What Google copies from a series to its changed days when a write of the series changes it.
SPREAD_TEXTS = ("SUMMARY", "DESCRIPTION")


def behind_itself(name, data):
    """True when a part of the event in `data` has a lower SEQUENCE than the one stored of it."""
    if name not in objects():
        return False

    def numbers(text):
        text = re.sub(r"\r?\n[ \t]", "", text.decode())
        events = re.findall(r"BEGIN:VEVENT.*?END:VEVENT\r?\n", text, re.S)
        place = lambda e: (lines(e, "RECURRENCE-ID") or [""])[0].rsplit(":", 1)[-1]
        return {place(e): int((lines(e, "SEQUENCE") or ["SEQUENCE:0"])[0].split(":")[1]) for e in events}

    stored = numbers(read(name))
    return any(n < stored.get(at, 0) for at, n in numbers(data).items())


def spread(name, data):
    """`data` as Google stores it over the object `name`; see DIR/spread."""
    split = lambda text: re.findall(r"BEGIN:VEVENT.*?END:VEVENT\r?\n", text, re.S)
    is_day = lambda e: bool(lines(e, "RECURRENCE-ID"))
    text = re.sub(r"\r?\n[ \t]", "", data.decode())
    new = next((e for e in split(text) if not is_day(e)), None)
    stored = re.sub(r"\r?\n[ \t]", "", read(name).decode()) if name in objects() else ""
    old = next((e for e in split(stored) if not is_day(e)), None)
    if new is None or old is None:
        return data
    zone = zone_of(lines(new, "DTSTART")[0])
    # The end is written like the start, which is all EDS sends.
    when = lambda e: [moment(lines(e, n)[0], zone)[0] for n in ("DTSTART", "DTEND")]
    length = lambda e: when(e)[1] - when(e)[0]
    moved, longer = when(old)[0] != when(new)[0], length(old) != length(new)
    texts = [n for n in SPREAD_TEXTS if lines(old, n) != lines(new, n)]

    def put(event, name, line):
        event = re.sub(r"(?m)^%s[;:][^\r\n]*\r?\n" % name, "", event)
        return event.replace("BEGIN:VEVENT\r\n", "BEGIN:VEVENT\r\n" + line + "\r\n") if line else event

    def end(event, line):
        """DTEND of `event` for the length of the series, written like the date `line`."""
        form = "%Y%m%dT%H%M%S" if "T" in line.rsplit(":", 1)[1] else "%Y%m%d"
        at = moment(line, zone)[0] + length(new)
        params = "" if line.endswith("Z") else line.split(":", 1)[0].split(";", 1)[-1] if ";" in line else ""
        if line.endswith("Z"):
            params = "TZID=%s" % zone.key
        return put(event, "DTEND", "DTEND" + (";" + params if params else "") + ":" + at.strftime(form))

    days = []
    lost = without_place(split(text))
    for event in [e for e in split(text) if is_day(e) and e not in lost]:
        if moved:
            event = put(event, "DTSTART", "DTSTART" + lines(event, "RECURRENCE-ID")[0][len("RECURRENCE-ID") :])
        if longer:
            event = end(event, lines(event, "DTSTART")[0])
        for n in texts:
            event = put(event, n, next(iter(lines(new, n)), None))
        if lines(event, "LOCATION") == lines(old, "LOCATION"):
            event = put(event, "LOCATION", next(iter(lines(new, "LOCATION")), None))
        days.append(event)
    if text_of("spread") == "over":
        skips = lambda e: [t for l in lines(e, "EXDATE") for t in moment(l, zone)]
        back = [t for t in skips(old) if t not in skips(new)]
        days = [d for d in days if moment(lines(d, "RECURRENCE-ID")[0], zone)[0] not in back]
    before = left.setdefault(name, set())
    before.update(lines(e, "RECURRENCE-ID")[0] for e in split(stored) if is_day(e))
    fits = places(new)
    at = lambda line: moment(line, zone)[0]
    there = [at(lines(d, "RECURRENCE-ID")[0]) for d in days]
    made = []
    for line in sorted(before):
        if at(line) in there:
            before.discard(line)
        if not fits(line) or at(line) in there:
            continue
        before.discard(line)
        there.append(at(line))
        day = new
        for n in ("RRULE", "RDATE", "EXDATE"):
            day = put(day, n, None)
        value = line[len("RECURRENCE-ID") :]
        day = end(put(day, "DTSTART", "DTSTART" + value), "DTSTART" + value)
        made.append(put(day, "RECURRENCE-ID", "RECURRENCE-ID" + value))
    days += made
    head, tail = text[: text.index("BEGIN:VEVENT")], text[text.rindex("END:VEVENT") :].split("\n", 1)[1]
    said = lambda e: max([int(l.split(":")[1]) for l in lines(e, "SEQUENCE")], default=0)
    most = max(said(e) for e in [new] + days if e not in made)
    number = lambda e: most + (1 if made and e == made[-1] else 0)
    return (head + "".join(put(e, "SEQUENCE", "SEQUENCE:%d" % number(e)) for e in [new] + days) + tail).encode()


def kept(data):
    """The object as the server stores it, and how many changed days without a place it was sent."""
    text = data.decode()
    vevents = re.findall(r"BEGIN:VEVENT.*?END:VEVENT\r?\n", text, re.S)
    lost = without_place(vevents) if text_of("places") else []
    forget = text_of("forget")
    for e in lost + [e for e in vevents if forget and forget in e]:
        text = text.replace(e, "")
    return text.encode(), len(lost)


def dropped(data):
    """`data` without the lines that the server does not store."""
    names = (text_of("drop") or "").split()
    if not names:
        return data
    text = re.sub(r"\r?\n[ \t]", "", data.decode())
    if "VALARM" in names:
        text = re.sub(r"BEGIN:VALARM.*?END:VALARM\r?\n", "", text, flags=re.S)
    return re.sub(r"(?m)^(%s)[;:][^\n]*\n" % "|".join(names), "", text).encode()


def titled(data):
    """`data` with its titles as the server stores them."""
    ways = (text_of("titles") or "").split()

    def title(found):
        text = found[1].strip()
        if "nfc" in ways:
            text = unicodedata.normalize("NFC", text)
        if "amp" in ways:
            text = text.replace("\\;", ";").replace("&amp;", "&").replace("&", "&amp;")
        if "untitled" in ways and not text:
            text = "(No title)"
        return "SUMMARY:%s\r\n" % text

    if not ways:
        return data
    text = re.sub(r"\r?\n[ \t]", "", data.decode())
    if "untitled" in ways:
        bare = lambda e: e[0] if "\nSUMMARY" in e[0] else e[0].replace("END:VEVENT", "SUMMARY:\r\nEND:VEVENT")
        text = re.sub(r"BEGIN:VEVENT.*?END:VEVENT", bare, text, flags=re.S)
    if "mark" in ways:
        mark = lambda e: e[0] if "\nX-MARK" in e[0] else e[0].replace("END:VEVENT", "X-MARK:1\r\nEND:VEVENT")
        text = re.sub(r"BEGIN:VEVENT.*?END:VEVENT", mark, text, flags=re.S)
    if "trim" in ways:
        trim = lambda l: " \\n".join(part.rstrip() for part in l[0].rstrip().split("\\n")) + "\r\n"
        text = re.sub(r"(?m)^DESCRIPTION[^\n]*\n", trim, text)
    return re.sub(r"(?m)^SUMMARY[^:\r\n]*:([^\r\n]*)\r?\n", title, text).encode()


def elsewhere(when, name):
    """Lets another device change the object, when DIR/`when` says that it is time."""
    said = text_of(when)
    if said is None:
        return
    nth, change = said.split("|", 1)
    file = os.path.join(root, when)
    if int(nth) > 1:
        with open(file, "w") as f:
            f.write("%d|%s" % (int(nth) - 1, change))
        return
    os.unlink(file)
    old, new = change.split("=>")
    data = read(name).decode()
    if new == "touch":
        with open(os.path.join(root, "touched"), "w") as f:
            f.write(str(time.time()))
        return
    if new == "reset":
        for event in re.findall(r"BEGIN:VEVENT\r\n.*?END:VEVENT\r\n", data, re.S):
            if any(text in event for text in old.split("&")):
                data = data.replace(event, "")
        old = new = ""
    assert old in data, "nothing to change"
    with open(os.path.join(root, name), "wb") as f:
        f.write(data.replace(old, new).encode())


# What a GET still answers with: the time it ends, the old object and its ETag, or no object.
behind = {}
# How many PUTs of each object were stored.
written = {}


def etag(name):
    more = (text_of("touched") or "") + (str(written.get(name, 0)) if text_of("counted") is not None else "")
    return '"%s"' % hashlib.sha1(read(name) + more.encode()).hexdigest()


def listed(name):
    """The version that lists give of an object: with "first" in DIR/lag the one a GET gives."""
    until, old = behind.get(name, (0, None))
    said = text_of("lag") or ""
    if old and time.time() < until and ("first" in said or "base" in said):
        return old[1]
    return etag(name)


writes = 0


def ctag():
    """Another one after every write, also one that left the object as it was."""
    return hashlib.sha1(("%d" % writes + "".join(n + listed(n) for n in objects())).encode()).hexdigest()


def response(href, props):
    return (
        "<D:response><D:href>%s</D:href><D:propstat><D:prop>%s</D:prop>"
        "<D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>" % (href, props)
    )


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def note(self):
        with open(os.path.join(root, "requests"), "a") as f:
            f.write("%s %s\n" % (self.command, self.path))

    def body(self):
        self.note()
        data = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        try:
            delay = float(read("delay"))
        except OSError:
            delay = args.delay
        time.sleep(delay)
        return data

    def send(self, status, data=b"", headers=()):
        self.send_response(status)
        for k, v in headers:
            self.send_header(k, v)
        self.send_header("DAV", "1, 2, 3, access-control, calendar-access, calendar-schedule, calendar-auto-schedule")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def refused(self):
        try:
            return int(read("allow")) == 0
        except OSError:
            return False

    def multistatus(self, parts):
        data = (
            '<?xml version="1.0" encoding="utf-8"?><D:multistatus xmlns:D="DAV:" '
            'xmlns:C="urn:ietf:params:xml:ns:caldav" xmlns:CS="http://calendarserver.org/ns/" '
            'xmlns:I="http://apple.com/ns/ical/">%s</D:multistatus>'
            % "".join(parts)
        ).encode()
        self.send(207, data, [("Content-Type", "application/xml; charset=utf-8")])

    def do_OPTIONS(self):
        self.body()
        self.send(200, headers=[("Allow", "OPTIONS, GET, HEAD, PUT, POST, DELETE, PROPFIND, REPORT")])

    def do_PROPFIND(self):
        self.body()
        with lock:
            parts = []
            who = (
                "<D:current-user-principal><D:href>/principal/</D:href></D:current-user-principal>"
                "<C:calendar-home-set><D:href>/home/</D:href></C:calendar-home-set>"
            )
            try:
                color = "<I:calendar-color>%s</I:calendar-color>" % read("color").decode().strip()
            except OSError:
                color = ""
            calendar = who + (
                "<D:resourcetype><D:collection/><C:calendar/></D:resourcetype>"
                "<D:displayname>Server</D:displayname><CS:getctag>%s</CS:getctag>"
                '<C:supported-calendar-component-set><C:comp name="%s"/></C:supported-calendar-component-set>'
                "%s" % (ctag(), component, color)
            )
            if self.path.rstrip("/") in ("/principal", ""):
                parts.append(response(self.path, who + "<D:resourcetype><D:principal/></D:resourcetype>"))
            elif self.path.rstrip("/") == "/home":
                parts.append(response("/home/", who + "<D:resourcetype><D:collection/></D:resourcetype>"))
                if self.headers.get("Depth") == "1":
                    parts.append(response("/cal/", calendar))
            elif self.path.rstrip("/") == "/cal":
                parts.append(response("/cal/", calendar))
                if self.headers.get("Depth") == "1":
                    parts += [
                        response("/cal/" + n, "<D:resourcetype/><D:getetag>%s</D:getetag>" % escape(listed(n)))
                        for n in objects()
                    ]
            elif self.path[5:] in objects():
                parts.append(response(self.path, "<D:getetag>%s</D:getetag>" % escape(listed(self.path[5:]))))
            self.multistatus(parts)

    def do_PROPPATCH(self):
        self.body()
        self.multistatus([response(self.path, "")])

    def do_REPORT(self):
        asked = self.body().decode()
        with lock:
            multiget = "calendar-multiget" in asked
            parts = []
            for n in objects():
                if multiget and n not in asked:
                    continue
                props = "<D:getetag>%s</D:getetag>" % escape(listed(n))
                if multiget:
                    props += "<C:calendar-data>%s</C:calendar-data>" % escape(read(n).decode())
                parts.append(response("/cal/" + n, props))
            self.multistatus(parts)

    def do_GET(self):
        self.note()
        name = self.path[5:]
        if text_of("noget"):
            return self.send(int(text_of("noget")))
        with lock:
            until, old = behind.get(name, (0, None))
            if time.time() < until:
                if old is None:
                    return self.send(404)
                return self.send(200, old[0], [("ETag", old[1]), ("Content-Type", "text/calendar")])
            if name not in objects():
                return self.send(404)
            self.send(200, read(name), [("ETag", etag(name)), ("Content-Type", "text/calendar")])

    def conflict(self, name):
        there = etag(name) if name in objects() else None
        match = self.headers.get("If-Match")
        return (match is not None and match != there) or (self.headers.get("If-None-Match") and there is not None)

    def do_PUT(self):
        global writes
        data = self.body()
        if os.path.exists(os.path.join(root, "refuse")):
            return self.send(int(read("refuse")))
        name = os.path.basename(self.path)
        with lock:
            if self.refused():
                if not os.path.exists(os.path.join(root, "mute")):
                    return self.send(503)
                writes += 1
                with open(os.path.join(root, name), "wb") as f:
                    f.write(data)
                self.close_connection = True
                return
            count, status, skip = map(int, (text_of("busy") or "0 0 0").split())
            if count:
                with open(os.path.join(root, "busy"), "w") as f:
                    f.write("%d %d %d" % (count if skip else count - 1, status, max(skip - 1, 0)))
                if not skip:
                    return self.send(status)
            if text_of("end") is not None:
                os.unlink(os.path.join(root, "end"))
                os._exit(0)
            count, skip = map(int, (text_of("cut") or "0 0").split())
            if count:
                with open(os.path.join(root, "cut"), "w") as f:
                    f.write("%d %d" % (count if skip else count - 1, max(skip - 1, 0)))
                if not skip:
                    self.close_connection = True
                    return
            elsewhere("before", name)
            if self.conflict(name):
                return self.send(412)
            data, homeless = kept(data)
            if homeless and text_of("places") == "refuse":
                return self.send(409)
            if text_of("spread") is not None and behind_itself(name, data):
                with open(os.path.join(root, "refusals"), "a") as f:
                    f.write("%d\n" % writes)
                return self.send(409)
            data = dropped(titled(data))
            if text_of("spread") is not None:
                data = spread(name, data)
            lag = (text_of("lag") or "0").split()
            if text_of("lag") is None:
                behind.pop(name, None)
            if float(lag[0]):
                old = (read(name), '"behind"' if "unnamed" in lag else etag(name)) if name in objects() else None
                until, first = behind.get(name, (0, None))
                if name in behind and ("base" in lag or "first" in lag and time.time() < until):
                    old = first
                behind[name] = (time.time() + float(lag[0]), old)
            writes += 1
            written[name] = written.get(name, 0) + 1
            if os.path.exists(os.path.join(root, "allow")):
                left = int(read("allow"))
                with open(os.path.join(root, "allow"), "w") as f:
                    f.write(str(left - 1))
            count = len(os.listdir(os.path.join(root, "puts")))
            with open(os.path.join(root, "puts", "%03d.ics" % count), "wb") as f:
                f.write(data)
            with open(os.path.join(root, name), "wb") as f:
                f.write(data)
            own = etag(name)
            elsewhere("after", name)
            quiet = text_of("noetag") is not None or text_of("spread") is not None
            self.send(201, headers=[] if quiet else [("ETag", own)])

    def do_DELETE(self):
        self.body()
        time.sleep(float(text_of("delaydelete") or 0))
        with lock:
            if self.refused():
                return self.send(503)
            if self.conflict(self.path[5:]):
                return self.send(412)
            behind.pop(self.path[5:], None)
            if self.path[5:] in objects():
                os.unlink(os.path.join(root, self.path[5:]))
            self.send(204)


server = ThreadingHTTPServer(("127.0.0.1", args.port), Handler)
with open(os.path.join(root, "port.new"), "w") as f:
    f.write(str(server.server_address[1]))
os.rename(os.path.join(root, "port.new"), os.path.join(root, "port"))
# A test that is killed cannot stop this process: it ends on its own.
threading.Timer(1200, lambda: os._exit(0)).start()
server.serve_forever()
