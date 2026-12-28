#!/usr/bin/env python3
"""A task Google repeats, followed by the window: a private EDS and a CalDAV server whose task list the app takes
for one that stores no repeat (LISTASTIC_DATE_ONLY), in a virtual desktop. Only the finished copy of December 20
is on the server. Repeat is set on it, the entry is checked off and undone, and the next copy is finished on the
"server". The extras file and the server are read at each step.

usage: tools/repeat-check.py [SHOTS_DIR]    needs a release build of this app
env:   VINPUT = path of vinput.py

Coordinates are for a 1100x720 window. Nothing here touches the live desktop, session bus or data.
"""
import signal, os, shutil, subprocess, sys, tempfile, time

from pointer import Pointer

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
EDS = os.path.join(REPO, "vendor", "cosmic-ext-eds", "tools")
RIG_SCRIPT = os.path.join(EDS, "test-eds.sh")
BIN = os.environ.get("BIN", f"{REPO}/target/release/cosmic-ext-listastic")
VINPUT = os.environ.get("VINPUT") or os.path.join(HERE, "vinput.py")
if not os.path.isfile(VINPUT):
    sys.exit("set VINPUT to the path of vinput.py (a virtual pointer and keyboard for a vdesk instance)")
SHOTS = os.path.abspath(sys.argv[1]) if len(sys.argv) > 1 else None
os.environ["VDESK_NAME"] = os.environ.get("VDESK_NAME", "listastic-repeat")
for v in ("WAYLAND_DISPLAY", "DISPLAY", "DBUS_SESSION_BUS_ADDRESS"):
    os.environ.pop(v, None)

# The sidebar: the Completed tile and the list "Far". The finished copy under Completed, the first row of the list.
COMPLETED = (147, 280)
FAR = (65, 391)
FINISHED = (450, 217)
CIRCLE = (336, 198)
# The Repeat dropdown of a reminder and its choice Weekly, and Undo in the toast.
REPEAT = (1001, 444)
WEEKLY = (1030, 295)
UNDO = (612, 680)

work = tempfile.mkdtemp(prefix="listastic-repeat.")
procs, rig = [], None


def log(msg):
    print(time.strftime("%H:%M:%S"), msg, file=sys.stderr, flush=True)


def app_log():
    return open(f"{work}/app.log").read()


def check(what, cond, secs=30.0):
    end = time.time() + secs
    while not cond():
        if time.time() > end:
            print(app_log()[-3000:], file=sys.stderr)
            print(kept(), file=sys.stderr)
            shot("failed")
            raise SystemExit(f"FAIL {what}")
        time.sleep(0.1)
    log("ok   " + what)


def vdesk(*a):
    return subprocess.run(["vdesk", *a], capture_output=True, text=True)


def shot(label):
    if SHOTS:
        os.makedirs(SHOTS, exist_ok=True)
        vdesk("shot", f"{SHOTS}/repeat-{label}.png")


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
    for p in procs:
        p.kill()
        p.wait()
    vdesk("stop")
    if rig:
        subprocess.run([RIG_SCRIPT, "stop", rig], capture_output=True)


def start():
    """A rig and server with the finished copy of the 20th, and the window on it."""
    global rig
    os.makedirs(f"{work}/far")
    server_task("copy20", "20261220", True)
    server_task("soil", None, False)
    rig = rig_cmd("start").strip().splitlines()[-1]
    server = subprocess.Popen(["python3", "-I", f"{EDS}/fake-caldav.py", "--tasks", f"{work}/far"])
    procs.append(server)
    check("the server listens", lambda: os.path.exists(f"{work}/far/port"))
    port = open(f"{work}/far/port").read().strip()
    with open(f"{rig}/config/evolution/sources/far.source", "w") as f:
        f.write("[Data Source]\nDisplayName=Far\nEnabled=true\n\n[Task List]\nBackendName=caldav\nColor=#9141ac\n\n"
                f"[WebDAV Backend]\nResourcePath=/cal/\n\n[Authentication]\nHost=127.0.0.1\nPort={port}\n"
                "Method=none\n\n[Security]\nMethod=none\n\n[Offline]\nStaySynchronized=true\n")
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
    ptr.settle()
    return ptr


def run():
    ptr = start()
    ptr.click(*COMPLETED)
    ptr.click(*FINISHED)
    shot("1-finished-copy")
    ptr.click(*REPEAT)
    ptr.click(*WEEKLY)
    check("a series is kept, next on the 27th", lambda: series_due() == "2026-12-27")
    ptr.click(*FAR)
    shot("2-entry-on-the-27th")
    ptr.click(*CIRCLE)
    check("checking the entry off moves it to January 3", lambda: series_due() == "2027-01-03")
    ptr.click(*UNDO)
    check("undo brings back the 27th", lambda: series_due() == "2026-12-27")
    shot("3-undone")
    server_task("copy27", "20261227", True)
    sync()
    check("the copy finished on the server moves it to January 3, once", lambda: series_due() == "2027-01-03")
    shot("4-finished-on-the-server")
    held = server_holds()
    check("no entry or repeat ever reached the server", lambda: "followed-series" not in held and "RRULE" not in held)


# A hung window ends the run through the cleanup below.
signal.signal(signal.SIGALRM, lambda *_: sys.exit("timed out"))
signal.alarm(240)

try:
    run()
finally:
    stop()
    shutil.rmtree(work, ignore_errors=True)
