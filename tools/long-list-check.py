#!/usr/bin/env python3
"""A first start with a very long list on a slow server, against a private EDS (vendor/cosmic-ext-eds/tools/test-eds.sh)
in a virtual desktop: 1,400 made-up reminders, 1,200 of them completed. Takes about a minute.

usage: tools/long-list-check.py [SHOTS_DIR]    needs a release build of this app
env:   VINPUT = path of vinput.py. DELAY (seconds, default 1.7) holds back every answer of the server.

The pointer rests on a reminder while the long list arrives above it, and must still be on it after.

Coordinates are for a 1100x720 window. Nothing here touches the live desktop, session bus, accounts or data folder.
"""
import json, os, shutil, subprocess, sys, tempfile, time

from pointer import Pointer

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
EDS_TOOLS = os.path.join(REPO, "vendor", "cosmic-ext-eds", "tools")
BIN = os.environ.get("BIN", f"{REPO}/target/release/cosmic-ext-listastic")
VINPUT = os.environ.get("VINPUT") or os.path.join(os.path.dirname(os.path.abspath(__file__)), "vinput.py")
if not os.path.isfile(VINPUT):
    sys.exit("set VINPUT to the path of vinput.py (a virtual pointer and keyboard for a vdesk instance)")
SHOTS = sys.argv[1] if len(sys.argv) > 1 else None
DELAY = os.environ.get("DELAY", "1.7")
os.environ["VDESK_NAME"] = os.environ.get("VDESK_NAME", "listastic-long")
for v in ("WAYLAND_DISPLAY", "DISPLAY", "DBUS_SESSION_BUS_ADDRESS"):
    os.environ.pop(v, None)

# The circle of the first row in Today, the tile Completed, and the circle of the row before the last of Completed
# scrolled to its end; the last is the one checked off here, today, long before 2027.
FIRST_CIRCLE = (336, int(os.environ.get("FIRST_Y", 229)))
COMPLETED = (150, 282)
OLDEST_CIRCLE = (336, int(os.environ.get("OLDEST_Y", 523)))

work = tempfile.mkdtemp(prefix="listastic-long.")
far = f"{work}/far"
procs, rig, passed = [], None, 0


def log(msg):
    print(time.strftime("%H:%M:%S"), msg, file=sys.stderr, flush=True)


def app_log():
    return open(f"{work}/app.log").read()


def check(what, cond, secs=20.0):
    global passed
    end = time.time() + secs
    while not cond():
        if time.time() > end or procs[-1].poll() is not None:
            print(app_log()[-3000:], file=sys.stderr)
            shot("failed")
            raise SystemExit(f"FAIL {what}")
        time.sleep(0.1)
    passed += 1
    log("ok   " + what)


def vdesk(*a):
    return subprocess.run(["vdesk", *a], capture_output=True, text=True)


def shot(label):
    if SHOTS:
        os.makedirs(SHOTS, exist_ok=True)
        vdesk("shot", f"{SHOTS}/long-{label}.png")


def rig_cmd(*a):
    r = subprocess.run([f"{EDS_TOOLS}/test-eds.sh", *a], capture_output=True, text=True)
    if r.returncode != 0:
        raise SystemExit("the rig failed: " + r.stderr)
    return r.stdout


def task(i):
    """Reminder `i`: the first 200 are open and every fourth has a due date; the completed ones were completed
    from February 1 to 28."""
    done = i >= 200
    lines = ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//rig//EN", "BEGIN:VTODO", f"UID:long{i:04}",
             "DTSTAMP:20270301T080000Z", "CREATED:20270301T080000Z", f"SUMMARY:Long item {i:04}"]
    if i % 3 == 0:
        lines.append("DESCRIPTION:Made-up note.\\nIts second line.")
    if i % 4 == 0:
        lines.append(f"DUE;VALUE=DATE:202703{1 + i % 28:02}")
    if i % 10 == 9:
        lines.append(f"RELATED-TO:long{i - 1:04}")
    lines += [f"COMPLETED:202702{1 + i % 28:02}T120000Z", "STATUS:COMPLETED"] if done else ["STATUS:NEEDS-ACTION"]
    return "\r\n".join(lines + ["END:VTODO", "END:VCALENDAR", ""])


def stored(uid):
    return open(f"{far}/{uid}.ics").read()


def dishes_done():
    text = open(f"{rig}/data/evolution/tasks/rig-chores/tasks.ics").read()
    return any("UID:dishes" in t and "STATUS:COMPLETED" in t for t in text.split("BEGIN:VTODO"))


def server():
    os.makedirs(far)
    for i in range(1400):
        with open(f"{far}/long{i:04}.ics", "w", newline="") as f:
            f.write(task(i))
    procs.append(subprocess.Popen(["python3", "-I", f"{EDS_TOOLS}/fake-caldav.py", "--delay", DELAY, "--tasks", far]))
    while not os.path.exists(f"{far}/port"):
        time.sleep(0.05)
    port = open(f"{far}/port").read()
    with open(f"{rig}/config/evolution/sources/far.source", "w") as f:
        f.write("[Data Source]\nDisplayName=Far\nEnabled=true\n\n[Task List]\nBackendName=caldav\nColor=#9141ac\n\n"
                "[WebDAV Backend]\nResourcePath=/cal/\n\n"
                f"[Authentication]\nHost=127.0.0.1\nPort={port}\nMethod=none\n\n[Security]\nMethod=none\n\n"
                "[Offline]\nStaySynchronized=true\n")
    time.sleep(4)  # the registry lists it


def start():
    global rig
    rig = rig_cmd("start").strip().splitlines()[-1]
    server()
    if vdesk("start", "1100x720").returncode != 0:
        raise SystemExit("vdesk did not start")
    runtime = os.environ["XDG_RUNTIME_DIR"]
    env_file = f"{runtime}/vdesk-{os.environ['VDESK_NAME']}/env"
    sock = dict(l.split("=", 1) for l in open(env_file).read().splitlines() if "=" in l)["WAYLAND_DISPLAY"]
    sock = f"{runtime}/{sock}"
    ptr = Pointer(VINPUT, sock, 1100, 720, procs)
    env = dict(l.split("=", 1) for l in rig_cmd("env", rig).splitlines() if "=" in l)
    env.update({"PATH": os.environ["PATH"], "WAYLAND_DISPLAY": sock, "COSMIC_DISABLE_DIRECT_SCANOUT": "1",
                "LISTASTIC_NOW": "2027-03-10T09:41", "LISTASTIC_DATA_DIR": f"{work}/data/lists",
                "TZ": "America/New_York"})
    procs.append(subprocess.Popen([BIN], env=env, stdout=open(f"{work}/app.log", "w"), stderr=subprocess.STDOUT))
    return ptr


def main():
    ptr = start()
    check("the quick lists are there first", lambda: "first list read" in app_log(), secs=5)
    time.sleep(1)
    ptr.move(*FIRST_CIRCLE)
    shot("loading")
    check("the long list arrives, in its first read", lambda: "tasks: 1400 from" in app_log(), secs=100)
    check("then every list has answered", lambda: "all lists answered" in app_log())
    text = app_log()
    check("no list is said to be unreadable meanwhile", lambda: "could not be read" not in text)
    check("nor to have answered", lambda: text.index("all lists answered") > text.index("tasks: 1400 from"))
    check("every reminder is there once", lambda: "eds: the lists changed, 1405 tasks" in app_log())
    with open(f"{far}/delay", "w") as f:
        f.write("0")
    time.sleep(1)
    shot("arrived")
    # Eight reminders of the long list are due before the one under the pointer.
    ptr.send("down")
    time.sleep(0.06)
    ptr.send("up")
    check("the reminder under the pointer is still under it", dishes_done)

    copy = f"{rig}/cache/io.github.prestonbrown.cosmic_ext_listastic/shown.json"
    check("a copy is written", lambda: os.path.exists(copy) and "far" in open(copy).read())
    kept = {l["uid"]: l["todos"] for l in json.load(open(copy))["lists"]}
    want = [f"long{i:04}" for i in range(200)]
    check("the copy holds every open reminder of the long list once", lambda: sorted(t["uid"] for t in kept["far"]) == want)

    ptr.click(*COMPLETED)
    ptr.move(600, 400)
    ptr.send("scroll 30")
    time.sleep(0.5)
    shot("completed-middle")
    for _ in range(40):
        ptr.send("scroll 50")
    time.sleep(1)
    shot("completed-end")
    # The first day of February is the oldest, and 1372 the last reminder completed on it.
    ptr.click(*OLDEST_CIRCLE)
    check("the oldest completed reminder is at the end, and its circle works", lambda: "NEEDS-ACTION" in stored("long1372"))
    changed = [i for i in range(1400) if ("NEEDS-ACTION" in stored(f"long{i:04}")) != (i < 200)]
    check("no other reminder changed", lambda: changed == [1372])
    for _ in range(45):
        ptr.send("scroll -50")
    time.sleep(1)
    shot("completed-top")
    check("the window stays up", lambda: procs[-1].poll() is None)


if __name__ == "__main__":
    try:
        main()
    finally:
        for p in procs:
            p.kill()
            p.wait()
        vdesk("stop")
        if rig:
            subprocess.run([f"{EDS_TOOLS}/test-eds.sh", "stop", rig], capture_output=True)
        shutil.rmtree(work, ignore_errors=True)
    print(f"long-list-check: {passed} checks passed", file=sys.stderr)
