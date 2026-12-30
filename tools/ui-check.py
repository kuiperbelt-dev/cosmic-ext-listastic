#!/usr/bin/env python3
"""Clicks, drags and keys against the real window in a virtual desktop (vdesk), then checks the saved files.

usage: tools/ui-check.py [SHOTS_DIR]     needs a release build; SHOTS_DIR keeps a screenshot after each step
env:   VINPUT = path of vinput.py (a virtual pointer and keyboard for the vdesk instance)

Everything runs inside a private vdesk instance with an empty HOME and a scratch data folder.
Nothing touches the live desktop or the real data folder.
"""
import signal, os, re, shutil, subprocess, sys, tempfile, time, glob

from pointer import Pointer

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
BIN = os.environ.get("BIN", f"{REPO}/target/release/cosmic-ext-listastic")
VINPUT = os.environ.get("VINPUT") or os.path.join(os.path.dirname(os.path.abspath(__file__)), "vinput.py")
if not os.path.isfile(VINPUT):
    sys.exit("set VINPUT to the path of vinput.py (a virtual pointer and keyboard for a vdesk instance)")
SHOTS = sys.argv[1] if len(sys.argv) > 1 else None
W, H = int(os.environ.get("W", 1100)), int(os.environ.get("H", 720))
NAME = os.environ.get("VDESK_NAME", "listastic-ui")
os.environ["VDESK_NAME"] = NAME
for v in ("WAYLAND_DISPLAY", "DISPLAY", "DBUS_SESSION_BUS_ADDRESS"):
    os.environ.pop(v, None)

work = tempfile.mkdtemp(prefix="listastic-ui.")
procs = []
failures = []
step_no = 0


def log(msg):
    print(time.strftime("%H:%M:%S"), msg, file=sys.stderr, flush=True)


def wait_until(fn, secs=10.0):
    end = time.time() + secs
    while True:
        try:
            got = fn()
        except (OSError, IndexError, KeyError, TypeError, ValueError):
            got = False
        if got or time.time() > end:
            return got
        time.sleep(0.1)


def check(cond, what):
    """`cond` is asked until it holds, as a busy computer writes late."""
    ok = wait_until(cond)
    log(("ok   " if ok else "FAIL ") + what)
    if not ok:
        failures.append(what)


def vdesk(*a):
    return subprocess.run(["vdesk", *a], capture_output=True, text=True)


def cleanup():
    if failures:
        print(open(f"{work}/app.log").read()[-3000:], file=sys.stderr)
    for p in procs:
        try:
            p.kill()
        except Exception:
            pass
    vdesk("stop")
    shutil.rmtree(work, ignore_errors=True)


def ics(uid, title, order=None, parent=None, section=None, extra=""):
    lines = ["BEGIN:VCALENDAR", "VERSION:2.0", "BEGIN:VTODO", f"UID:{uid}", f"SUMMARY:{title}",
             "CREATED:20261220T100000Z"]
    if order is not None:
        lines.append(f"X-APPLE-SORT-ORDER:{order}")
    if parent:
        lines.append(f"RELATED-TO:{parent}")
    if section:
        lines.append(f"X-COSMIC-LISTASTIC-SECTION:{section}")
    lines += [extra] if extra else []
    lines += ["END:VTODO", "END:VCALENDAR"]
    return "\r\n".join(lines) + "\r\n"


def seed(data):
    for lid, name, tasks in (
        ("errands", "Errands", [("a", "Alpha", 0), ("b", "Bravo", 1), ("c", "Charlie", 2), ("d", "Delta", 3)]),
        ("zoo", "Zoo", [("z", "Zebra", 0)]),
    ):
        os.makedirs(f"{data}/{lid}")
        open(f"{data}/{lid}/list.meta", "w").write(f"name={name}\ncolor=#4fc9d8\n")
        for uid, title, order in tasks:
            open(f"{data}/{lid}/{uid}.ics", "w").write(ics(uid, title, order))


def task_file(list_id, uid):
    path = f"{work}/data/{list_id}/{uid}.ics"
    return open(path).read().replace("\r\n", "\n") if os.path.exists(path) else None


def prop(text, name):
    m = re.search(rf"^{name}[:;][^\n]*", text or "", re.M)
    return m.group(0).split(":", 1)[1] if m else None


APP = None


def shot(label):
    global step_no
    step_no += 1
    if SHOTS:
        os.makedirs(SHOTS, exist_ok=True)
        vdesk("shot", f"{SHOTS}/{step_no:02d}-{label}.png")




def order_in(text):
    return prop(text, "X-APPLE-SORT-ORDER")


def order_of(uid, lid="errands"):
    return prop(task_file(lid, uid), "X-APPLE-SORT-ORDER")


ROW_Y = [198, 253, 308, 363]
CIRCLE_X, TITLE_X = 336, 400


def steps(ptr, restart):
    shot("start")
    ptr.click(80, 388)  # Errands
    shot("errands")

    # Drag Charlie (third row) up onto Alpha.
    ptr.drag(TITLE_X + 120, ROW_Y[2], TITLE_X + 120, ROW_Y[0])
    shot("dragged")
    check(lambda: [order_of(u) for u in "cabd"] == ["0", "1", "2", "3"], "drag: Charlie goes first")
    restart()
    ptr.click(80, 388)
    shot("after-restart")

    # Select Bravo, Alt+Up moves it above Alpha.
    ptr.click(TITLE_X + 120, ROW_Y[2])
    ptr.chord("alt+up")
    shot("alt-up")
    check(lambda: [order_of(u) for u in "cbad"] == ["0", "1", "2", "3"],
          "the dragged order is still there after a restart, and Alt+Up moves a row within it")

    # Space completes the selected row.
    ptr.key("space")
    shot("space")
    check(lambda: prop(task_file("errands", "b"), "STATUS") == "COMPLETED", "space completes the selected row")

    # Check circle of the first row (Escape closes the detail pane, which reflows the list).
    ptr.key("esc")
    ptr.settle()
    ptr.click(CIRCLE_X, ROW_Y[0])
    check(lambda: prop(task_file("errands", "c"), "STATUS") == "COMPLETED", "clicking the check circle completes the row")
    time.sleep(1.2)  # a checked row stays in view for a second
    ptr.settle()
    shot("circle")

    # Enter on a selected row edits its title in place; Enter again starts a new row below, Tab nests it, Shift+Tab undoes it.
    ptr.click(TITLE_X, ROW_Y[1]); ptr.key("enter")  # Delta
    ptr.key("end")
    ptr.text("x")
    shot("editing")
    ptr.key("enter")
    ptr.text("echo")
    ptr.chord("tab")
    shot("indented")
    ptr.key("enter")
    ptr.text("fox")
    ptr.chord("shift+tab")
    shot("outdented")
    ptr.key("esc")
    def titled():
        out = {}
        for f in glob.glob(f"{work}/data/errands/*.ics"):
            text = open(f).read().replace("\r\n", "\n")
            out[prop(text, "SUMMARY")] = text
        return out

    check(lambda: "Deltax" in titled(), "inline edit saved the new title")
    check(lambda: prop(titled()["echo"], "RELATED-TO") == "d", "Tab made the new row a subtask of Delta")
    check(lambda: prop(titled()["fox"], "RELATED-TO") is None, "Shift+Tab made it top level again")
    check(lambda: int(order_in(titled()["fox"])) == int(order_in(titled()["Deltax"])) + 1,
          "the new row sits right after Delta")
    shot("after-edit")

    # Quick add: a pasted list is one reminder per line.
    ptr.chord("ctrl+n")
    ptr.text("one tomorrow")
    ptr.chord("shift+enter")
    ptr.text("two")
    shot("quick-two-lines")
    ptr.key("enter")
    ptr.key("esc")
    check(lambda: {"one", "two"} <= set(titled()), "two lines make two reminders")
    check(lambda: prop(titled()["one"], "DUE").startswith("20261222"), "the first line's date is read")
    ptr.key("esc")
    steps_lists(ptr)


def meta(lid):
    path = f"{work}/data/{lid}/list.meta"
    return open(path).read() if os.path.exists(path) else None


def lists_with_name(name):
    out = []
    for f in glob.glob(f"{work}/data/*/list.meta"):
        if f"name={name}\n" in open(f).read():
            out.append(os.path.basename(os.path.dirname(f)))
    return out


def steps_lists(ptr):
    """New list, rename, recolor, delete and undo through the list drawer; a drag onto a sidebar list; then
    Ctrl+Q straight after typing."""
    ptr.click(80, 639)  # Add list
    ptr.text("garden")
    ptr.key("enter")
    check(lambda: "name=garden\n" in meta("garden"), "Add list creates a list with the typed name")
    ptr.click(1010, 87)  # edit icon beside the count
    ptr.chord("ctrl+a")
    ptr.text("yard")
    ptr.click(885, 267)  # a color swatch (6th, Basil)
    shot("renamed")
    check(lambda: "name=yard\n" in meta("garden") and "color=#0b8043\n" in meta("garden"),
          "rename and recolor are saved as they are made")
    lid = lists_with_name("yard")[0]
    # Earlier toasts must be gone: the one for the deletion is then alone, where Undo is clicked.
    time.sleep(11)
    ptr.settle()
    ptr.click(730, 441)  # Delete list
    shot("deleted")
    check(lambda: not os.path.exists(f"{work}/data/{lid}"), "Delete list removes the list folder")
    ptr.click(595, 681)  # Undo in the toast
    shot("undone")
    check(lambda: len(lists_with_name("yard")) == 1, "Undo puts the list back")

    # Drag the first row onto the new list, second in the sidebar.
    ptr.click(80, 388)  # Errands
    moved = "a"  # Alpha, the top row
    ptr.drag(TITLE_X + 120, ROW_Y[0], *SECOND_LIST_ROW)
    yard = lists_with_name("yard")[0]
    shot("dropped-on-list")
    check(lambda: task_file("errands", moved) is None and task_file(yard, moved) is not None,
          "dragging onto a sidebar list moves the reminder there")

    ptr.click(TITLE_X + 120, ROW_Y[0])
    ptr.click(*NOTES)
    ptr.text("first")
    ptr.key("enter")
    ptr.text("second")
    shot("notes")
    ptr.send("chord ctrl+q")
    ends_cleanly("Ctrl+Q")
    check(lambda: any("DESCRIPTION:first\\nsecond" in open(f).read() for f in glob.glob(f"{work}/data/errands/*.ics")),
          "the notes typed just before quitting are stored")


# Positions at the default window size.
SECOND_LIST_ROW = (80, 428)
NOTES = (880, 130)


def ends_cleanly(what, limit=20.0):
    try:
        code = APP.wait(limit)
    except subprocess.TimeoutExpired:
        code = None
    check(lambda: code == 0, f"{what} ends the process with status 0 (got {code})")


def click_undo(ptr, undone):
    """Clicks along the toast's line until `undone` says the change is back."""
    for x in range(520, 760, 30):
        ptr.click(x, 681)
        if wait_until(undone, 0.5):
            return True
    return False


def steps_undo(ptr):
    """Undo after a deletion and after a repeating reminder moved on; quitting with a row still empty."""
    ptr.click(80, 388)  # Errands
    ptr.click(TITLE_X, ROW_Y[0]); ptr.key("enter")  # Alpha
    ptr.chord("ctrl+a")
    ptr.key("backspace")
    ptr.key("esc")
    shot("reminder-deleted")
    check(lambda: task_file("errands", "a") is None, "emptying a title deletes the reminder")
    click_undo(ptr, lambda: task_file("errands", "a"))
    shot("reminder-undone")
    check(lambda: prop(task_file("errands", "a"), "SUMMARY") == "Alpha", "Undo brings it back with its title")

    ptr.chord("ctrl+n")
    ptr.text("water every day")
    ptr.key("enter")
    ptr.key("esc")
    ptr.key("esc")
    water = lambda: [f for f in glob.glob(f"{work}/data/errands/*.ics") if "SUMMARY:water" in open(f).read()]
    wait_until(water)
    path = water()[0]
    due = lambda: prop(open(path).read().replace("\r\n", "\n"), "DUE")
    before = due()
    ptr.click(CIRCLE_X, ROW_Y[3] + 55)  # the fifth row
    shot("repeat-moved")
    check(lambda: before == "20261221" and due() == "20261222", "checking off a daily reminder moves it a day")
    click_undo(ptr, lambda: due() == before)
    check(lambda: due() == before, f"Undo takes the repeat back ({due()})")

    count = len(glob.glob(f"{work}/data/errands/*.ics"))
    ptr.key("esc")
    ptr.click(TITLE_X, ROW_Y[0]); ptr.key("enter")
    ptr.key("enter")
    shot("blank-row")
    ptr.send("chord ctrl+q")
    ends_cleanly("Ctrl+Q in an empty new row")
    left = glob.glob(f"{work}/data/errands/*.ics")
    check(lambda: len(left) == count and all("SUMMARY:\r" not in open(f, newline="").read() for f in left),
          f"no empty reminder is left behind ({count}, {len(left)})")


def start_app(env, ptr):
    global APP
    logf = open(f"{work}/app.log", "a")
    want = open(f"{work}/app.log").read().count("started with") + 1
    APP = subprocess.Popen([BIN, "--files"], env=env, stdout=logf, stderr=subprocess.STDOUT)
    procs.append(APP)
    if not wait_until(lambda: open(f"{work}/app.log").read().count("started with") >= want, 30):
        sys.exit(f"{BIN} did not start")
    time.sleep(1.0)
    ptr.settle()


def main():
    data = f"{work}/data"
    seed(data)
    os.makedirs(f"{work}/home/.config/cosmic/com.system76.CosmicTheme.Mode/v1")
    open(f"{work}/home/.config/cosmic/com.system76.CosmicTheme.Mode/v1/is_dark", "w").write("true")
    open(f"{work}/home/.config/cosmic/com.system76.CosmicTheme.Mode/v1/auto_switch", "w").write("false")
    if vdesk("start", f"{W}x{H}").returncode != 0:
        sys.exit("vdesk did not start")
    envf = f"{os.environ['XDG_RUNTIME_DIR']}/vdesk-{NAME}/env"
    env = dict(l.split("=", 1) for l in open(envf).read().splitlines() if "=" in l)
    sock = f"{os.environ['XDG_RUNTIME_DIR']}/{env['WAYLAND_DISPLAY']}"
    ptr = Pointer(VINPUT, sock, W, H, procs)
    app_env = {"PATH": os.environ["PATH"], "HOME": f"{work}/home", "XDG_CONFIG_HOME": f"{work}/home/.config",
               "XDG_RUNTIME_DIR": os.environ["XDG_RUNTIME_DIR"], "WAYLAND_DISPLAY": sock,
               "DBUS_SESSION_BUS_ADDRESS": env["DBUS_SESSION_BUS_ADDRESS"], "COSMIC_DISABLE_DIRECT_SCANOUT": "1",
               "LISTASTIC_DATA_DIR": data, "LISTASTIC_NOW": "2026-12-21T08:00", "LANG": "en_US.UTF-8",
               "KUIPERBELT_LOG": "stderr"}
    open(f"{work}/app.log", "w").close()
    start_app(app_env, ptr)

    def restart():
        APP.kill()
        APP.wait()
        start_app(app_env, ptr)

    steps(ptr, restart)
    shutil.rmtree(data)
    seed(data)
    start_app(app_env, ptr)
    steps_undo(ptr)


# A hung window ends the run through the cleanup below.
signal.signal(signal.SIGALRM, lambda *_: sys.exit("timed out"))
signal.alarm(400)

if __name__ == "__main__":
    try:
        main()
    finally:
        cleanup()
    if failures:
        print(f"{len(failures)} check(s) failed", file=sys.stderr)
        sys.exit(1)
    print("ui-check: ok", file=sys.stderr)
