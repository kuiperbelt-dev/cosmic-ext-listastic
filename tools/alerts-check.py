#!/usr/bin/env python3
"""Alerts from end to end, in a virtual desktop (vdesk) with a private Evolution Data Server: the real window
starts the real alert service, a typed reminder raises a card on a stand-in notification daemon, a click on the
card opens the Due window, and Snooze and Done act there.

usage: tools/alerts-check.py [SHOTS_DIR]     takes a few minutes: it waits for real alarms
env:   VINPUT = path of vinput.py (with comma and semicolon); THEME=dark|light
       needs release builds of this app and of the alerts service:
       cargo build --release --manifest-path vendor/cosmic-ext-eds/Cargo.toml -p cosmic-ext-alerts --target-dir target

Nothing here touches the live desktop, session bus, accounts, settings or autostart folder.
"""
import signal, datetime, json, os, queue, re, shutil, subprocess, sys, tempfile, threading, time

from pointer import Pointer

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
EDS = os.path.join(REPO, "vendor", "cosmic-ext-eds")
RIG_SCRIPT = f"{EDS}/tools/test-eds.sh"
BIN = f"{REPO}/target/release/cosmic-ext-listastic"
ALERTS = os.environ.get("ALERTS") or f"{REPO}/target/release/cosmic-ext-alerts"
VINPUT = os.environ.get("VINPUT") or os.path.join(os.path.dirname(os.path.abspath(__file__)), "vinput.py")
for need, what in ((VINPUT, "set VINPUT to the path of vinput.py"), (BIN, "build this app"), (ALERTS, "build cosmic-ext-alerts")):
    if not os.path.isfile(need):
        sys.exit(f"{what} ({need!r} is missing)")
SHOTS = sys.argv[1] if len(sys.argv) > 1 else None
THEME = os.environ.get("THEME", "dark")
W, H = 1100, 720
SERVICE = "dev.kuiperbelt.Alerts"
os.environ["VDESK_NAME"] = os.environ.get("VDESK_NAME", "listastic-alerts")
for v in ("WAYLAND_DISPLAY", "DISPLAY", "DBUS_SESSION_BUS_ADDRESS"):
    os.environ.pop(v, None)

procs, failures = [], []
rig = work = sock = None


def log(msg):
    print(time.strftime("%H:%M:%S"), msg, file=sys.stderr, flush=True)


def check(cond, what):
    log(("ok   " if cond else "FAIL ") + what)
    if not cond:
        failures.append(what)


def vdesk(*a):
    return subprocess.run(["vdesk", *a], capture_output=True, text=True)


def shot(label):
    if SHOTS:
        os.makedirs(SHOTS, exist_ok=True)
        time.sleep(0.6)
        vdesk("shot", f"{SHOTS}/{label}-{THEME}.png")


def wait_until(fn, secs=30.0):
    end = time.time() + secs
    while time.time() < end:
        if fn():
            return True
        time.sleep(0.2)
    return bool(fn())


def read(path):
    return open(path).read() if os.path.exists(path) else ""


def rig_env():
    out = subprocess.run([RIG_SCRIPT, "env", rig], capture_output=True, text=True, check=True).stdout
    return dict(l.split("=", 1) for l in out.splitlines() if "=" in l)


def script(path, body):
    open(path, "w").write("#!/bin/sh\n" + body)
    os.chmod(path, 0o755)


def install_service():
    """Makes the alert service startable on the private bus, as its package does on a desktop. The service's
    PATH holds a `cosmic-ext-listastic` that opens this build on the virtual desktop."""
    stubs = f"{rig}/stubs"
    os.makedirs(stubs, exist_ok=True)
    script(f"{stubs}/cosmic-ext-listastic",
           f'echo "$@" >> {work}/opened\n'
           f'KUIPERBELT_LOG=stderr WAYLAND_DISPLAY={sock} COSMIC_DISABLE_DIRECT_SCANOUT=1 LISTASTIC_DATA_DIR={work}/data/lists '
           f'exec {BIN} "$@" >> {work}/due.log 2>&1\n')
    script(f"{rig}/bin/run-alerts",
           f"echo $$ > {rig}/pids/alerts\n"
           f"export XDG_CURRENT_DESKTOP=COSMIC GSETTINGS_BACKEND=keyfile KUIPERBELT_LOG=stderr PATH={stubs}:/usr/bin:/bin\n"
           f"export LISTASTIC_DATA_DIR={work}/data/lists\n"
           f"exec {ALERTS} >> {work}/alerts.log 2>&1\n")
    open(f"{rig}/services/{SERVICE}.service", "w").write(f"[D-BUS Service]\nName={SERVICE}\nExec={rig}/bin/run-alerts\n")
    subprocess.run([RIG_SCRIPT, "ctl", rig, "exec", "busctl", "--user", "call", "org.freedesktop.DBus",
                    "/org/freedesktop/DBus", "org.freedesktop.DBus", "ReloadConfig"], check=True, capture_output=True)


class Desk:
    """One scratch EDS, its bus, and the processes on it."""

    def __init__(self):
        global rig, work
        work = tempfile.mkdtemp(prefix="listastic-alerts.")
        os.makedirs(f"{work}/data")
        os.makedirs(f"{work}/no-tools")
        out = subprocess.run([RIG_SCRIPT, "start"], capture_output=True, text=True)
        if out.returncode != 0:
            sys.exit("the rig did not start: " + out.stderr)
        rig = out.stdout.strip().splitlines()[-1]
        theme = f"{rig}/config/cosmic/com.system76.CosmicTheme.Mode/v1"
        os.makedirs(theme)
        open(f"{theme}/is_dark", "w").write("true" if THEME == "dark" else "false")
        open(f"{theme}/auto_switch", "w").write("false")
        install_service()
        self.cards = queue.Queue()
        env = rig_env()
        self.daemon = subprocess.Popen([sys.executable, f"{HERE}/fake-notifications.py"], env=env,
                                       stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        procs.append(self.daemon)
        threading.Thread(target=lambda: [self.cards.put(json.loads(l)) for l in self.daemon.stdout], daemon=True).start()
        check(self.cards.get(timeout=10).get("ready"), "the stand-in notification daemon is up")
        self.app = None

    def env(self):
        env = rig_env()
        env.update({"PATH": f"{work}/no-tools", "WAYLAND_DISPLAY": sock, "COSMIC_DISABLE_DIRECT_SCANOUT": "1",
                    "LISTASTIC_DATA_DIR": f"{work}/data/lists", "LANG": "en_US.UTF-8",
                    "XDG_CURRENT_DESKTOP": "COSMIC"})
        return env

    def start_app(self):
        self.app = subprocess.Popen([BIN], env=self.env(), stdout=open(f"{work}/app.log", "w"),
                                    stderr=subprocess.STDOUT)
        procs.append(self.app)
        check(wait_until(lambda: "all lists answered" in read(f"{work}/app.log"), 60), "the window starts")
        ptr.settle()

    def setting(self, key):
        lines = read(f"{rig}/config/glib-2.0/settings/keyfile").splitlines()
        return next((l for l in lines if l.startswith(key + "=")), "")

    def tasks_text(self):
        d = f"{rig}/data/evolution/tasks"
        return "".join(read(f"{d}/{l}/tasks.ics") for l in os.listdir(d)).replace("\r\n", "\n")

    def task(self, title):
        for block in re.findall(r"BEGIN:VTODO\n(.*?)END:VTODO", self.tasks_text(), re.S):
            if f"SUMMARY:{title}\n" in block:
                return block
        return ""

    def close(self):
        for p in procs:
            p.kill()
            p.wait()
        procs.clear()
        pointer_start()
        subprocess.run([RIG_SCRIPT, "stop", rig], capture_output=True)
        shutil.rmtree(work, ignore_errors=True)


ptr = None


def pointer_start():
    global ptr
    ptr = Pointer(VINPUT, sock, W, H, procs)


def quick_add(title, when):
    ptr.chord("ctrl+n")
    ptr.text(f"{title} today {when:%H}")
    ptr.chord("shift+semicolon")
    ptr.text(f"{when:%M}")
    ptr.key("enter")
    ptr.key("esc")


def next_minute():
    """A whole minute between 20 and 80 seconds away."""
    return (datetime.datetime.now() + datetime.timedelta(seconds=80)).replace(second=0, microsecond=0)


def card(desk, secs):
    try:
        return desk.cards.get(timeout=secs)
    except queue.Empty:
        return None


def click(desk, c):
    before = read(f"{work}/due.log").count("due window:")
    desk.daemon.stdin.write(f"click {c['id']}\n")
    desk.daemon.stdin.flush()
    check(wait_until(lambda: read(f"{work}/due.log").count("due window:") > before, 15),
          "a click on the card opens the Due window")
    ptr.settle()


def due_windows():
    return subprocess.run(["pgrep", "-f", f"^{BIN} --show-due"], capture_output=True, text=True).stdout.split()


def end_to_end():
    desk = Desk()
    try:
        desk.start_app()
        check(wait_until(lambda: "watcher on" in read(f"{work}/alerts.log")), "the window starts the alert service")
        shot("window")
        title = "water the ferns"
        when = next_minute()
        quick_add(title, when)
        check(wait_until(lambda: "BEGIN:VALARM" in desk.task(title)), "a typed time is saved with an alert at the due time")
        shot("quick-added")
        c = card(desk, 100)
        check(c is not None and c["summary"] == title and c["app"] == "Listastic", f"the card arrives ({c})")
        if c is None:
            return
        check(datetime.datetime.now() >= when, "not before the due time")
        click(desk, c)
        shot("due")
        check(" --show-due " in f" {read(f'{work}/opened')}", "the card's click runs cosmic-ext-listastic --show-due")
        # Pick a time, one or two minutes on: the card has to come back then.
        ptr.key("m")
        shot("due-snooze-choices")
        back = next_minute()
        # The choices open with the focus on "1 hour"; "Pick a time" is last, after "This evening" while 6 PM is
        # still ahead.
        evening = ("tab",) if datetime.datetime.now().hour < 18 else ()
        for k in (*evening, "tab", "tab", "enter"):
            ptr.key(k)
        ptr.text(f"{back:%H}"); ptr.chord("shift+semicolon"); ptr.text(f"{back:%M}")
        shot("due-pick")
        ptr.key("enter")
        check(wait_until(lambda: title in desk.setting("reminders-snoozed")), "Snooze from the window reaches the service")
        check(wait_until(lambda: not due_windows()), "and the window closes")
        c = card(desk, 100)
        check(c is not None and c["summary"] == title, f"the snoozed reminder returns ({c})")
        if c is None:
            return
        check(datetime.datetime.now() >= back, "not before the picked time")
        click(desk, c)
        shot("due-again")
        ptr.key("enter")
        check(wait_until(lambda: "STATUS:COMPLETED" in desk.task(title)), "Enter marks it done")
        check(wait_until(lambda: title not in desk.setting("reminders-past")
                         and title not in desk.setting("reminders-snoozed")), "Done dismisses the alert")
        check(wait_until(lambda: not due_windows()), "and the window closes")
        check(card(desk, 5) is None, "no further card")
    finally:
        if failures:
            log(read(f"{work}/due.log")[-1500:])
            log(read(f"{work}/app.log")[-1500:])
        desk.close()


def main():
    global sock
    if vdesk("start", f"{W}x{H}").returncode != 0:
        sys.exit("vdesk did not start")
    envf = f"{os.environ['XDG_RUNTIME_DIR']}/vdesk-{os.environ['VDESK_NAME']}/env"
    wl = dict(l.split("=", 1) for l in open(envf).read().splitlines() if "=" in l)["WAYLAND_DISPLAY"]
    sock = f"{os.environ['XDG_RUNTIME_DIR']}/{wl}"
    try:
        pointer_start()
        end_to_end()
    finally:
        for p in procs:
            p.kill()
        vdesk("stop")


# A hung window ends the run through the cleanup below.
signal.signal(signal.SIGALRM, lambda *_: sys.exit("timed out"))
signal.alarm(300)

if __name__ == "__main__":
    main()
    if failures:
        print(f"{len(failures)} check(s) failed", file=sys.stderr)
        sys.exit(1)
    print("alerts-check: ok", file=sys.stderr)
