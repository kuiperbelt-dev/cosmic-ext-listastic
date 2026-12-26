#!/usr/bin/env python3
"""A signed-out account in the window, against a private EDS and a fake Online Accounts
(vendor/cosmic-ext-eds/tools/test-eds.sh) in a virtual desktop. The account is signed out and in while the window runs.

usage: tools/account-check.py [SHOTS_DIR]    needs a release build of this app
env:   VINPUT = path of vinput.py. The fake needs python3-gi.

A word typed into quick add while the bar appears must be saved whole, and a scrolled list must stay where it was.

Coordinates are for a 1100x720 window, and 420x760 for the compact one. Nothing here touches the live desktop,
session bus, accounts or data folder.
"""
import glob, os, shutil, subprocess, sys, tempfile, time

from pointer import Pointer

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
RIG_SCRIPT = os.path.join(REPO, "vendor", "cosmic-ext-eds", "tools", "test-eds.sh")
BIN = os.environ.get("BIN", f"{REPO}/target/release/cosmic-ext-listastic")
VINPUT = os.environ.get("VINPUT") or os.path.join(os.path.dirname(os.path.abspath(__file__)), "vinput.py")
if not os.path.isfile(VINPUT):
    sys.exit("set VINPUT to the path of vinput.py (a virtual pointer and keyboard for a vdesk instance)")
SHOTS = sys.argv[1] if len(sys.argv) > 1 else None
os.environ["VDESK_NAME"] = os.environ.get("VDESK_NAME", "listastic-account")
for v in ("WAYLAND_DISPLAY", "DISPLAY", "DBUS_SESSION_BUS_ADDRESS"):
    os.environ.pop(v, None)

# Positions in the window: the bar's buttons, the account's heading in the sidebar and what is under it.
BAR_SIGN_IN = (int(os.environ.get("BAR_X", 925)), int(os.environ.get("BAR_Y", 105)))
BAR_CLOSE = (int(os.environ.get("CLOSE_X", 1014)), BAR_SIGN_IN[1])
LINK = (int(os.environ.get("LINK_X", 60)), int(os.environ.get("LINK_Y", 467)))
MARK = (int(os.environ.get("MARK_X", 258)), int(os.environ.get("MARK_Y", 440)))
# The row that opens quick add, at the bottom of the list.
QUICK = (int(os.environ.get("QUICK_X", 365)), int(os.environ.get("QUICK_Y", 678)))
# The list Chores in the sidebar, and a check circle in the middle of its scrolled rows once the bar is there.
CHORES = (80, 477)
SCROLLED_CIRCLE = (336, 313)

work = tempfile.mkdtemp(prefix="listastic-account.")
procs, rig, passed = [], None, 0


def log(msg):
    print(time.strftime("%H:%M:%S"), msg, file=sys.stderr, flush=True)


def app_log():
    return open(f"{work}/app.log").read()


def opened():
    path = f"{work}/accounts.log"
    return len(open(path).readlines()) if os.path.exists(path) else 0


def check(what, cond, secs=20.0):
    global passed
    end = time.time() + secs
    while not cond():
        if time.time() > end:
            print(app_log()[-3000:], file=sys.stderr)
            raise SystemExit(f"FAIL {what}")
        time.sleep(0.1)
    passed += 1
    log("ok   " + what)


def vdesk(*a):
    return subprocess.run(["vdesk", *a], capture_output=True, text=True)


def shot(label):
    if SHOTS:
        os.makedirs(SHOTS, exist_ok=True)
        vdesk("shot", f"{SHOTS}/account-{label}.png")


def rig_cmd(*a):
    r = subprocess.run([RIG_SCRIPT, *a], capture_output=True, text=True)
    if r.returncode != 0:
        raise SystemExit("the rig failed: " + r.stderr)
    return r.stdout


def attention(needed):
    rig_cmd("ctl", rig, "attention", "true" if needed else "false")


def saved(title):
    """A task of this title, in an account's list or in one on this computer."""
    files = glob.glob(f"{rig}/data/evolution/tasks/*/tasks.ics") + glob.glob(f"{work}/data/**/*.ics", recursive=True)
    return any(f"SUMMARY:{title}" in open(f).read().splitlines() for f in files)


def typing_through_a_bar():
    """A word typed half before and half after the bar appears above the quick add field arrives whole."""
    ptr = start("dark", (1100, 720), missing=False)
    ptr.click(*QUICK)
    time.sleep(0.5)
    ptr.text("sun")
    attention(True)
    check("the sign-out is noticed while typing", lambda: "accounts: 1, 1 not working" in app_log())
    time.sleep(1.5)
    ptr.text("flower")
    shot("typed-through-bar")
    ptr.key("enter")
    check("the whole word typed around the bar's arrival is saved", lambda: saved("sunflower"), secs=8.0)


def done():
    """The titles of the completed tasks in the list Chores."""
    text = open(f"{rig}/data/evolution/tasks/rig-chores/tasks.ics").read()
    return {line[len("SUMMARY:"):] for todo in text.split("BEGIN:VTODO") if "STATUS:COMPLETED" in todo
            for line in todo.splitlines() if line.startswith("SUMMARY:")}


def scrolled_through_a_bar():
    """A scrolled list stays where it was when the bar appears: the circle under the bar is still row 10's."""
    ptr = start("dark", (1100, 720), missing=False, extra=30)
    ptr.click(*CHORES)
    ptr.move(600, 450)
    ptr.send("scroll 8")
    time.sleep(1.0)
    attention(True)
    check("the sign-out is noticed with the list scrolled", lambda: "accounts: 1, 1 not working" in app_log())
    time.sleep(1.5)
    shot("scrolled-through-bar")
    ptr.click(*SCROLLED_CIRCLE)
    check("the list is still scrolled: row 10 is the one checked off", lambda: "Row 10" in done(), secs=8.0)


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


def start(theme, size, missing=True, extra=0):
    """A fresh rig, desktop and window. `missing` leaves the account's task lists empty, as Google's are while
    its sign-in is gone. `extra` adds rows "Row 01" and on to the list Chores."""
    global rig
    stop()
    rig = rig_cmd("start", "--account").strip().splitlines()[-1]
    if missing:
        for f in glob.glob(f"{rig}/data/evolution/tasks/rig-*/tasks.ics"):
            os.remove(f)
    if extra:
        path = f"{rig}/data/evolution/tasks/rig-chores/tasks.ics"
        rows = "".join(f"BEGIN:VTODO\r\nUID:row{i:02d}\r\nDTSTAMP:20270301T080000Z\r\nSUMMARY:Row {i:02d}\r\n"
                       f"X-APPLE-SORT-ORDER:{i}\r\nSTATUS:NEEDS-ACTION\r\nEND:VTODO\r\n" for i in range(1, extra + 1))
        text = open(path, newline="").read()
        open(path, "w", newline="").write(text.replace("END:VCALENDAR", rows + "END:VCALENDAR"))
    mode = f"{rig}/config/cosmic/com.system76.CosmicTheme.Mode/v1"
    os.makedirs(mode, exist_ok=True)
    open(f"{mode}/is_dark", "w").write("true" if theme == "dark" else "false")
    open(f"{mode}/auto_switch", "w").write("false")
    w, h = size
    if vdesk("start", f"{w}x{h}").returncode != 0:
        raise SystemExit("vdesk did not start")
    runtime = os.environ["XDG_RUNTIME_DIR"]
    env_file = f"{runtime}/vdesk-{os.environ['VDESK_NAME']}/env"
    sock = dict(l.split("=", 1) for l in open(env_file).read().splitlines() if "=" in l)["WAYLAND_DISPLAY"]
    sock = f"{runtime}/{sock}"
    ptr = Pointer(VINPUT, sock, w, h, procs)
    # A PATH holding only a stand-in for the accounts tool: the real one is never started.
    tools = f"{work}/tools"
    os.makedirs(tools, exist_ok=True)
    tool = f"{tools}/gnome-online-accounts-gtk"
    open(tool, "w").write(f"#!/bin/sh\necho started >> {work}/accounts.log\n")
    os.chmod(tool, 0o755)
    if os.path.exists(f"{work}/accounts.log"):
        os.remove(f"{work}/accounts.log")
    env = dict(l.split("=", 1) for l in rig_cmd("env", rig).splitlines() if "=" in l)
    env.update({"PATH": tools, "WAYLAND_DISPLAY": sock, "COSMIC_DISABLE_DIRECT_SCANOUT": "1",
                "LISTASTIC_NOW": "2027-03-05T08:00", "LISTASTIC_DATA_DIR": f"{work}/data/lists", "TZ": "America/New_York"})
    procs.append(subprocess.Popen([BIN], env=env, stdout=open(f"{work}/app.log", "w"), stderr=subprocess.STDOUT))
    check(f"the window starts and the account works ({theme})", lambda: "accounts: 1, 0 not working" in app_log())
    time.sleep(1.5)
    return ptr


def main():
    for theme in ("dark", "light"):
        ptr = start(theme, (1100, 720))
        shot(f"fine-{theme}")
        attention(True)
        check(f"the sign-out is noticed while running ({theme})", lambda: "accounts: 1, 1 not working" in app_log())
        time.sleep(1.5)
        shot(f"signed-out-{theme}")
        ptr.click(*BAR_SIGN_IN)
        check(f"Sign in… on the bar opens Online Accounts ({theme})", lambda: opened() == 1)
        ptr.move(*MARK)
        time.sleep(1.5)
        shot(f"reason-{theme}")
        ptr.click(*BAR_CLOSE)
        time.sleep(0.5)
        shot(f"bar-closed-{theme}")
        ptr.click(*LINK)
        check(f"with the bar closed, Sign in… under the account opens Online Accounts ({theme})", lambda: opened() == 2)
        attention(False)
        check(f"signing in again is noticed ({theme})", lambda: "an account works again" in app_log())
        time.sleep(2.0)
        shot(f"back-{theme}")
        check(f"the window stays up ({theme})", lambda: procs[-1].poll() is None)
    typing_through_a_bar()
    scrolled_through_a_bar()
    ptr = start("dark", (420, 760), missing=False)
    ptr_log = len(app_log())
    attention(True)
    check("the compact window notices the sign-out", lambda: "accounts: 1, 1 not working" in app_log()[ptr_log:])
    time.sleep(1.5)
    shot("compact-dark")


if __name__ == "__main__":
    try:
        main()
    finally:
        stop()
        shutil.rmtree(work, ignore_errors=True)
    print(f"account-check: {passed} checks passed", file=sys.stderr)
