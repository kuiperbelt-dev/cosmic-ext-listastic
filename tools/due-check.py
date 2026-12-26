#!/usr/bin/env python3
"""Keys and clicks against the Due window in a virtual desktop (vdesk), with a stand-in alert service on the
instance's private bus. Checks the saved files and the calls the service received.

usage: tools/due-check.py [SHOTS_DIR]     needs a release build
env:   VINPUT = path of vinput.py; THEME=dark|light (default dark)

Nothing here touches the live desktop, session bus or data folder.
"""
import json, os, shutil, subprocess, sys, tempfile, time

from pointer import Pointer

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
BIN = os.environ.get("BIN", f"{REPO}/target/release/cosmic-ext-listastic")
VINPUT = os.environ.get("VINPUT") or os.path.join(os.path.dirname(os.path.abspath(__file__)), "vinput.py")
if not os.path.isfile(VINPUT):
    sys.exit("set VINPUT to the path of vinput.py (a virtual pointer and keyboard for a vdesk instance)")
SHOTS = sys.argv[1] if len(sys.argv) > 1 else None
THEME = os.environ.get("THEME", "dark")
W, H = 460, 400
os.environ["VDESK_NAME"] = os.environ.get("VDESK_NAME", "listastic-due")
for v in ("WAYLAND_DISPLAY", "DISPLAY", "DBUS_SESSION_BUS_ADDRESS"):
    os.environ.pop(v, None)

work = tempfile.mkdtemp(prefix="listastic-due.")
procs, failures = [], []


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
        vdesk("shot", f"{SHOTS}/due-{label}-{THEME}.png")


def cleanup():
    if failures and os.path.exists(f"{work}/app.log"):
        print(open(f"{work}/app.log").read()[-3000:], file=sys.stderr)
    for p in procs:
        p.kill()
    vdesk("stop")
    shutil.rmtree(work, ignore_errors=True)


def ics(uid, title, due, notes=""):
    lines = ["BEGIN:VCALENDAR", "VERSION:2.0", "BEGIN:VTODO", f"UID:{uid}", f"SUMMARY:{title}", f"DUE:{due}"]
    lines += [f"DESCRIPTION:{notes}"] if notes else []
    return "\r\n".join(lines + ["END:VTODO", "END:VCALENDAR"]) + "\r\n"


def seed():
    d = f"{work}/data/home"
    shutil.rmtree(f"{work}/data", ignore_errors=True)
    os.makedirs(d)
    open(f"{d}/list.meta", "w").write("name=Home\ncolor=#f0a050\n")
    open(f"{d}/a.ics", "w").write(ics("a", "Take the bread out", "20261221T075500", "Timer on the stove is off by five minutes"))
    open(f"{d}/b.ics", "w").write(ics("b", "Call the plumber about the slow drain under the kitchen sink", "20261221T080000"))


def stored(uid):
    return open(f"{work}/data/home/{uid}.ics").read()


def calls():
    out = open(f"{work}/alerts.log").read().splitlines() if os.path.exists(f"{work}/alerts.log") else []
    return [json.loads(l) for l in out if l.startswith("[")]


def wait_until(fn, secs=8.0):
    end = time.time() + secs
    while time.time() < end:
        if fn():
            return True
        time.sleep(0.1)
    return fn()


def open_due(env, *uids):
    args = [x for u in uids for x in ("home", u)]
    logf = open(f"{work}/app.log", "a")
    app = subprocess.Popen([BIN, "--files", "--show-due", *args], env=env, stdout=logf, stderr=subprocess.STDOUT)
    procs.append(app)
    time.sleep(2.0)
    return app


def ended(app):
    """The window has gone, with status 0."""
    return wait_until(lambda: app.poll() is not None) and app.returncode == 0


def start_alerts(env):
    out = open(f"{work}/alerts.log", "w")
    p = subprocess.Popen([sys.executable, f"{HERE}/fake-alerts.py"], env=env, stdout=out)
    procs.append(p)
    wait_until(lambda: "ready" in open(f"{work}/alerts.log").read())
    return p


def steps(ptr, env):
    # No alert service: snooze says so and the window stays.
    seed()
    app = open_due(env, "a")
    shot("one")
    ptr.key("s")
    time.sleep(1.0)
    shot("snooze-failed")
    check(app.poll() is None, "without the alert service the window stays open after S")
    ptr.key("esc")
    check(ended(app), "Esc closes the window")
    check("STATUS:COMPLETED" not in stored("a"), "Esc changes nothing")

    fake = start_alerts(env)

    app = open_due(env, "a")
    t0 = time.time()
    ptr.key("s")
    check(ended(app), "S snoozes and the window closes")
    got = calls()
    check(len(got) == 1 and got[0][0] == "Snooze" and got[0][1] == [["home", "a"]] and abs(got[0][2] - (t0 + 600)) < 5,
          f"S asks the service to snooze for 10 minutes ({got})")

    app = open_due(env, "a")
    ptr.key("enter")
    check(ended(app), "Enter marks done and the window closes")
    check("STATUS:COMPLETED" in stored("a"), "Enter completes the reminder")
    check(calls()[-1] == ["Dismiss", [["home", "a"]]], f"and dismisses the alert ({calls()[-1]})")

    app = open_due(env, "a")
    shot("gone")
    ptr.key("esc")
    check(ended(app), "a finished reminder shows the empty state, which Esc closes")

    # Two at once: Down picks the second, Enter completes only that one.
    seed()
    app = open_due(env, "a", "b")
    shot("two")
    ptr.key("down")
    ptr.key("enter")
    check(wait_until(lambda: "STATUS:COMPLETED" in stored("b")), "Down then Enter completes the second")
    time.sleep(0.8)
    check(app.poll() is None and "STATUS:COMPLETED" not in stored("a"), "the first is still waiting")
    ptr.key("m")
    shot("more")
    for k in ("tab", "tab", "tab", "enter"):  # "Pick a time"
        ptr.key(k)
    ptr.text("soonish")
    shot("pick-unreadable")
    ptr.key("enter")
    time.sleep(0.6)
    check(app.poll() is None, "Enter on a time it cannot read snoozes nothing")
    ptr.key("esc")
    ptr.key("m")
    ptr.key("enter")
    check(ended(app), "a choice from the Snooze menu closes the window")
    got = calls()[-1]
    check(got[0] == "Snooze" and got[1] == [["home", "a"]], f"the menu choice snoozes the remaining one ({got})")
    fake.kill()


def main():
    cfg = f"{work}/home/.config/cosmic/com.system76.CosmicTheme.Mode/v1"
    os.makedirs(cfg)
    open(f"{cfg}/is_dark", "w").write("true" if THEME == "dark" else "false")
    open(f"{cfg}/auto_switch", "w").write("false")
    if vdesk("start", f"{W}x{H}").returncode != 0:
        sys.exit("vdesk did not start")
    envf = f"{os.environ['XDG_RUNTIME_DIR']}/vdesk-{os.environ['VDESK_NAME']}/env"
    venv = dict(l.split("=", 1) for l in open(envf).read().splitlines() if "=" in l)
    sock = f"{os.environ['XDG_RUNTIME_DIR']}/{venv['WAYLAND_DISPLAY']}"
    ptr = Pointer(VINPUT, sock, W, H, procs)
    env = {"PATH": os.environ["PATH"], "HOME": f"{work}/home", "XDG_CONFIG_HOME": f"{work}/home/.config",
           "XDG_RUNTIME_DIR": os.environ["XDG_RUNTIME_DIR"], "WAYLAND_DISPLAY": sock,
           "DBUS_SESSION_BUS_ADDRESS": venv["DBUS_SESSION_BUS_ADDRESS"], "COSMIC_DISABLE_DIRECT_SCANOUT": "1",
           "LISTASTIC_DATA_DIR": f"{work}/data", "LISTASTIC_NOW": "2026-12-21T08:00",
           "LANG": "en_US.UTF-8"}
    steps(ptr, env)


if __name__ == "__main__":
    try:
        main()
    finally:
        cleanup()
    if failures:
        print(f"{len(failures)} check(s) failed", file=sys.stderr)
        sys.exit(1)
    print("due-check: ok", file=sys.stderr)
