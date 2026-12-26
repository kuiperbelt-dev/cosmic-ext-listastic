#!/usr/bin/env python3
"""A task Google repeats, followed by the window: a private EDS and a CalDAV server whose task list the app takes
for one that stores no repeat (LISTASTIC_DATE_ONLY), in a virtual desktop. Only the finished copy of December 20
is on the server. Repeat is set on it, the entry is checked off and undone, the next copy is finished and a later
one arrives on the "server", and Repeat is set back to Never. The extras file and the server are read at each step.

usage: tools/repeat-check.py [SHOTS_DIR]    needs a release build of this app
env:   VINPUT = path of vinput.py. THEMES (default "dark light"). HOLD=1 leaves the first window up.

Coordinates are for a 1100x720 window. Nothing here touches the live desktop, session bus or data.
"""
import os, shutil, subprocess, sys, tempfile, time

from pointer import Pointer

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
EDS = os.path.join(REPO, "vendor", "cosmic-ext-eds", "tools")
RIG_SCRIPT = os.path.join(EDS, "test-eds.sh")
BIN = os.environ.get("BIN", f"{REPO}/target/release/cosmic-ext-listastic")
VINPUT = os.environ.get("VINPUT") or os.path.join(os.path.dirname(os.path.abspath(__file__)), "vinput.py")
if not os.path.isfile(VINPUT):
    sys.exit("set VINPUT to the path of vinput.py (a virtual pointer and keyboard for a vdesk instance)")
SHOTS = os.path.abspath(sys.argv[1]) if len(sys.argv) > 1 else None
os.environ["VDESK_NAME"] = os.environ.get("VDESK_NAME", "listastic-repeat")
for v in ("WAYLAND_DISPLAY", "DISPLAY", "DBUS_SESSION_BUS_ADDRESS"):
    os.environ.pop(v, None)


def at(name, x, y):
    return (int(os.environ.get(f"{name}_X", x)), int(os.environ.get(f"{name}_Y", y)))


# The sidebar: the Completed tile and the list "Far". The finished copy under Completed, the first row of the list.
COMPLETED = at("COMPLETED", 147, 280)
FAR = at("FAR", 65, 391)
FINISHED = at("FINISHED", 450, 217)
CIRCLE = at("CIRCLE", 336, 198)
ROW = at("ROW", 450, 198)
# The Repeat dropdown of a real reminder and its choice Weekly, then, opened on Weekly, its choice Never.
REPEAT = at("REPEAT", 1001, 444)
WEEKLY = at("WEEKLY", 1030, 295)
NEVER = at("NEVER", 993, 224)
REPEAT_TIMED, NEVER_TIMED = REPEAT, NEVER
NOTIFY = at("NOTIFY", 1001, 394)
NOTIFY_NONE = at("NOTIFY_NONE", 910, 139)
UNDO = at("UNDO", 612, 680)

work = tempfile.mkdtemp(prefix="listastic-repeat.")
procs, rig, passed = [], None, 0


def log(msg):
    print(time.strftime("%H:%M:%S"), msg, file=sys.stderr, flush=True)


def app_log():
    return open(f"{work}/app.log").read()


def check(what, cond, secs=20.0):
    global passed
    end = time.time() + secs
    while not cond():
        if time.time() > end:
            print(app_log()[-3000:], file=sys.stderr)
            print(kept(), file=sys.stderr)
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
        vdesk("shot", f"{SHOTS}/repeat-{theme}-{label}.png")


def rig_cmd(*a):
    r = subprocess.run([RIG_SCRIPT, *a], capture_output=True, text=True)
    if r.returncode != 0:
        raise SystemExit("the rig failed: " + r.stderr)
    return r.stdout


def kept():
    path = f"{work}/data/listastic/eds-extras.txt"
    return open(path).read() if os.path.exists(path) else ""


def series_due():
    """The next date of the one followed series, as YYYY-MM-DD; None without a series."""
    for block in kept().split("\n\n"):
        if "followed-series" in block:
            for line in block.splitlines():
                if line.startswith("due="):
                    return f"{line[4:8]}-{line[8:10]}-{line[10:12]}"
    return None


def series_lines():
    return next((b.splitlines() for b in kept().split("\n\n") if "followed-series" in b), [])


def remind_at_nine():
    """Another program gives the series 9:00 and a notify 15 minutes before."""
    path = f"{work}/data/listastic/eds-extras.txt"
    lines = []
    for line in kept().splitlines():
        if line.startswith("due=") and "due=20270103T000000" in line:
            lines += ["due=20270103T090000", "notify=15"]
        else:
            lines.append(line)
            if line.startswith("section=Water"):
                lines.append("collapsed=1")
    with open(path + ".new", "w") as f:
        f.write("\n".join(lines) + "\n")
    os.replace(path + ".new", path)


def server_task(uid, due, done):
    """Puts a task on the server, as another program or Google would."""
    status = "STATUS:COMPLETED\r\nCOMPLETED:20261224T120000Z\r\n" if done else "STATUS:NEEDS-ACTION\r\n"
    title = "Water the plants" if uid != "soil" else "Buy soil"
    date = f"DUE;VALUE=DATE:{due}\r\n" if due else ""
    text = ("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//rig//EN\r\nBEGIN:VTODO\r\n"
            f"UID:{uid}\r\nDTSTAMP:20261224T120000Z\r\nCREATED:20261201T080000Z\r\nSUMMARY:{title}\r\n{date}{status}"
            "END:VTODO\r\nEND:VCALENDAR\r\n")
    with open(f"{work}/far/{uid}.ics", "w", newline="") as f:
        f.write(text)


def server_holds():
    """Every text the server has been given or holds."""
    out = ""
    for folder in (f"{work}/far", f"{work}/far/puts"):
        for name in os.listdir(folder):
            if name.endswith(".ics"):
                out += open(f"{folder}/{name}").read()
    return out + open(f"{work}/far/requests").read()


def sync():
    """Has EDS ask the server for what changed, as it does on its own from time to time."""
    opened = rig_cmd("ctl", rig, "exec", "busctl", "--user", "call", "org.gnome.evolution.dataserver.Calendar8",
                     "/org/gnome/evolution/dataserver/CalendarFactory",
                     "org.gnome.evolution.dataserver.CalendarFactory", "OpenTaskList", "s", "far")
    _, path, name = opened.split()
    for method in ("Open", "Refresh"):
        rig_cmd("ctl", rig, "exec", "busctl", "--user", "call", name.strip('"'), path.strip('"'),
                "org.gnome.evolution.dataserver.Calendar", method)


def stop():
    global rig
    for p in procs:
        p.kill()
        p.wait()
    procs.clear()
    vdesk("stop")
    if rig:
        subprocess.run([RIG_SCRIPT, "stop", rig], capture_output=True)
        rig = None


def start():
    """A fresh rig and server with the finished copy of the 20th, and the window on it."""
    global rig
    stop()
    shutil.rmtree(f"{work}/far", ignore_errors=True)
    shutil.rmtree(f"{work}/data", ignore_errors=True)
    os.makedirs(f"{work}/far")
    server_task("copy20", "20261220", True)
    server_task("soil", None, False)
    rig = rig_cmd("start").strip().splitlines()[-1]
    server = subprocess.Popen(["python3", "-I", f"{EDS}/fake-caldav.py", "--tasks", f"{work}/far"])
    procs.append(server)
    check("the server listens", lambda: os.path.exists(f"{work}/far/port"), 5)
    port = open(f"{work}/far/port").read().strip()
    with open(f"{rig}/config/evolution/sources/far.source", "w") as f:
        f.write("[Data Source]\nDisplayName=Far\nEnabled=true\n\n[Task List]\nBackendName=caldav\nColor=#9141ac\n\n"
                f"[WebDAV Backend]\nResourcePath=/cal/\n\n[Authentication]\nHost=127.0.0.1\nPort={port}\n"
                "Method=none\n\n[Security]\nMethod=none\n\n[Offline]\nStaySynchronized=true\n")
    mode = f"{rig}/config/cosmic/com.system76.CosmicTheme.Mode/v1"
    os.makedirs(mode, exist_ok=True)
    open(f"{mode}/is_dark", "w").write("true" if theme == "dark" else "false")
    time.sleep(3)  # the registry lists it
    if vdesk("start", "1100x720").returncode != 0:
        raise SystemExit("vdesk did not start")
    venv = dict(line.split("=", 1) for line in
                open(f"{os.environ['XDG_RUNTIME_DIR']}/vdesk-{os.environ['VDESK_NAME']}/env").read().splitlines()
                if "=" in line)
    env = dict(line.split("=", 1) for line in rig_cmd("env", rig).splitlines())
    env.update(PATH=os.environ["PATH"], TZ="America/New_York", LISTASTIC_NOW="2026-12-24T09:00",
               LISTASTIC_DATE_ONLY="far", LISTASTIC_DATA_DIR=f"{work}/data/listastic/lists",
               COSMIC_DISABLE_DIRECT_SCANOUT="1",
               WAYLAND_DISPLAY=f"{os.environ['XDG_RUNTIME_DIR']}/{venv['WAYLAND_DISPLAY']}")
    ptr = Pointer(VINPUT, env["WAYLAND_DISPLAY"], 1100, 720, procs)
    procs.append(subprocess.Popen([BIN], env=env, stdout=open(f"{work}/app.log", "w"), stderr=subprocess.STDOUT))
    check("the window has read every list", lambda: "all lists answered" in app_log(), 60)
    time.sleep(1.5)
    return ptr


def run():
    ptr = start()
    if os.environ.get("HOLD"):
        ptr.click(*FAR)
        print(f"work={work} rig={rig} env={os.environ['VDESK_NAME']}", flush=True)
        time.sleep(3600)

    def click(pos, secs=1.0):
        ptr.click(*pos)
        time.sleep(secs)

    click(COMPLETED)
    click(FINISHED)
    shot("1-finished-copy")
    click(REPEAT)
    shot("2-choices")
    click(WEEKLY)
    check("a series is kept, next on the 27th", lambda: series_due() == "2026-12-27")
    click(FAR, 1.5)
    shot("3-entry-on-the-27th")
    click(CIRCLE, 1.5)
    check("checking the entry off moves it to January 3", lambda: series_due() == "2027-01-03")
    shot("4-checked-off")
    click(UNDO, 1.5)
    check("undo brings back the 27th", lambda: series_due() == "2026-12-27")
    shot("5-undone")
    check("nothing but the two tasks reached the server", lambda: "followed-series" not in server_holds()
          and "RRULE" not in server_holds())
    server_task("copy27", "20261227", True)
    sync()
    check("the copy finished on the server moves it to January 3", lambda: series_due() == "2027-01-03", 30)
    time.sleep(2.0)
    shot("6-finished-on-the-server")
    remind_at_nine()
    check("the series has a time and a notify", lambda: "notify=15" in series_lines())
    time.sleep(1.5)
    server_task("copy03", "20270103", False)
    sync()
    check("the open copy arrives", lambda: "SUMMARY:Water the plants" in open(f"{rig}/cache/io.github.prestonbrown"
          ".cosmic_ext_listastic/shown.json").read().replace("\\r\\n", "\n") and "copy03" in open(
          f"{rig}/cache/io.github.prestonbrown.cosmic_ext_listastic/shown.json").read(), 30)
    time.sleep(2.0)
    shot("7-open-copy")
    click(ROW)
    shot("8-open-copy-details")
    check("the copy keeps neither as its own, and the server has no alarm", lambda: "task=copy03" not in kept()
          and "VALARM" not in server_holds())
    click(NOTIFY)
    shot("9-notify-choices")
    click(NOTIFY_NONE, 2.0)
    check("notify turned off on the copy is off for the series", lambda: series_lines() and "notify=15" not in
          series_lines() and "due=20270103T090000" in series_lines())
    shot("10-notify-off")
    click(REPEAT_TIMED)
    shot("11-choices-on-the-copy")
    click(NEVER_TIMED, 1.5)
    check("Never ends the series", lambda: series_due() is None)
    shot("12-never")
    held = server_holds()
    check("no entry or repeat ever reached the server", lambda: "followed-series" not in held and "RRULE" not in held)


try:
    for theme in os.environ.get("THEMES", "dark light").split():
        run()
    log(f"{passed} checks passed")
finally:
    stop()
    shutil.rmtree(work, ignore_errors=True)
