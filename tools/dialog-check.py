#!/usr/bin/env python3
"""Keys, focus and layout of the dialogs, the date rows and the list drawer, against the real window in vdesk.

usage: tools/dialog-check.py [SHOTS_DIR]     needs a release build; VINPUT as for ui-check.py; needs ImageMagick

Everything runs inside a private vdesk instance with an empty HOME and a scratch data folder.
"""
import glob, importlib.util, os, subprocess, sys, time

os.environ.setdefault("VDESK_NAME", "listastic-dialogs")
_spec = importlib.util.spec_from_file_location("ui", os.path.join(os.path.dirname(os.path.abspath(__file__)), "ui-check.py"))
ui = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(ui)
check, prop, work = ui.check, ui.prop, ui.work

ERRANDS, ALPHA = (80, 391), (520, 198)
DATE, TIME, CALENDAR = (820, 262), (820, 344), (984, 262)
CLEAR_DATE = (1024, 262)
# The part of the detail pane under the date, time, notify and repeat rows, and the window under the header.
BELOW = "350x200+712+490"
WINDOW = "1100x660+0+50"
EDIT_LIST, ADD_LIST, ACCOUNTS = (1010, 87), (80, 685), (199, 684)
TOAST_UNDO = (588, 681)


def shot(name):
    path = f"{ui.SHOTS or work}/{name}.png"
    os.makedirs(os.path.dirname(path), exist_ok=True)
    time.sleep(0.4)
    ui.vdesk("shot", path)
    return path


def same(a, b, crop):
    """Whether the two screenshots match in `crop`. A few pixels may differ where an edge is redrawn; anything
    that moved differs in thousands."""
    for i, p in enumerate((a, b)):
        subprocess.run(["magick", p, "-crop", crop, "+repage", f"{work}/crop{i}.png"], check=True)
    r = subprocess.run(["compare", "-metric", "AE", f"{work}/crop0.png", f"{work}/crop1.png", "null:"],
                       capture_output=True, text=True)
    return float(r.stderr.split()[0]) <= 100


def task(uid, lid="errands"):
    return ui.task_file(lid, uid) or ""


def due(uid="a"):
    return prop(task(uid), "DUE")


def retype(ptr, field, text):
    ptr.click(*field)
    ptr.chord("ctrl+a")
    ptr.text(text)


def steps_dates(ptr):
    ptr.click(*ERRANDS)
    ptr.click(*ALPHA)
    base = shot("detail")
    start = due()
    check(start == "20261226T100000", f"the seeded reminder is due Saturday at 10 ({start})")

    retype(ptr, DATE, "foo")
    time.sleep(1.0)
    bad = shot("bad-date")
    check(same(base, bad, BELOW), "an unreadable date moves nothing below it")
    check(not same(base, bad, "340x30+715+212"), "an unreadable date is said beside the label")
    check(due() == start, f"an unreadable date changes nothing ({due()})")
    ptr.key("tab")
    left = shot("bad-date-left")
    check(same(base, left, "200x20+735+253"), "leaving the field puts the old date back in it")

    ptr.click(*CLEAR_DATE)
    cleared = shot("cleared")
    check(due() is None, f"the clear mark takes the date away ({due()})")
    check(same(base, cleared, BELOW), "clearing the date moves nothing below it")

    retype(ptr, DATE, "friday")
    time.sleep(1.2)
    check(due() == "20261225", f"a typed date is read after a pause ({due()})")
    retype(ptr, TIME, "25")
    ptr.send("text .")
    time.sleep(1.0)
    shot("bad-time")
    check(due() == "20261225", f"an unreadable time changes nothing ({due()})")
    retype(ptr, TIME, "9pm")
    time.sleep(1.2)
    check(due() == "20261225T210000", f"a typed time is read after a pause ({due()})")

    ptr.click(*CALENDAR)
    opened = shot("picker")
    ptr.key("right")
    ptr.key("esc")
    closed = shot("picker-closed")
    check(not same(opened, closed, WINDOW) and due() == "20261225T210000", "Escape closes the picker alone and changes nothing")
    check(same(cleared, closed, "340x20+715+55"), "the detail pane is still open after Escape")
    ptr.key("enter")  # the calendar button has the focus again
    ptr.key("right")
    ptr.key("enter")
    check(due() == "20261226T210000", f"Enter on the button, Right, Enter picks the next day ({due()})")


def steps_tab(ptr):
    ptr.click(*TIME)
    ptr.key("tab")  # clear mark
    ptr.key("tab")  # Notify
    ptr.key("down")
    time.sleep(0.6)
    check("TRIGGER;RELATED=END:-PT5M" in task("a") or "-PT5M" in task("a"), "Tab reaches Notify and Down changes it")
    ptr.key("tab")  # Repeat
    ptr.key("down")
    time.sleep(0.6)
    check(prop(task("a"), "RRULE") == "FREQ=DAILY", f"Tab reaches Repeat and Down changes it ({prop(task('a'), 'RRULE')})")


def steps_delete(ptr):
    ptr.key("esc")
    ptr.click(*ERRANDS)
    ptr.key("down")
    ptr.key("delete")
    time.sleep(0.6)
    gone = [u for u in "ab" if not task(u)]
    check(len(gone) == 1, f"Delete removes the selected reminder ({gone})")
    ui.click_undo(ptr, lambda: all(task(u) for u in "ab"))
    check(all(task(u) for u in "ab"), "Undo brings it back")


def steps_drawer(ptr):
    ptr.key("esc")
    ptr.click(*ERRANDS)
    ptr.click(*EDIT_LIST)
    time.sleep(0.6)
    ptr.text("x")
    ptr.key("esc")
    time.sleep(0.8)
    check("name=Errandsx\n" in (ui.meta("errands") or ""), f"closing the drawer keeps the new name ({ui.meta('errands')!r})")

    ptr.click(*ADD_LIST)
    time.sleep(0.6)
    ptr.text("later")
    ptr.key("esc")
    time.sleep(0.8)
    shot("list-not-added")
    check(not ui.lists_with_name("later"), "a new list closed before Add is not created")
    ptr.click(*TOAST_UNDO)
    time.sleep(0.8)
    ptr.key("enter")
    time.sleep(1.0)
    check(len(ui.lists_with_name("later")) == 1, "Undo reopens it with its name, and Enter adds it")


def stop():
    ui.APP.kill()
    ui.APP.wait()


def clipboard():
    r = subprocess.run(["vdesk", "sh", "wl-paste", "-n"], capture_output=True, text=True, timeout=10)
    return r.stdout


def steps_accounts(ptr, env):
    ui.start_app({**env, "PATH": "/nonexistent"}, [])
    ptr.click(*ERRANDS)
    ptr.move(*ERRANDS)
    before = shot("accounts-before")
    ptr.click(*ACCOUNTS)
    up = shot("accounts")
    check(not same(before, up, WINDOW), "with no accounts tool a dialog says so")
    ptr.chord("ctrl+n")
    ptr.key("enter")
    time.sleep(0.5)
    check("gnome-online-accounts-gtk" in clipboard(), f"Enter presses Copy ({clipboard()!r})")
    ptr.key("esc")
    ptr.move(*ERRANDS)
    deadline = time.monotonic() + 5
    while not (closed := same(before, shot("accounts-closed"), WINDOW)) and time.monotonic() < deadline:
        time.sleep(0.4)
    check(closed, "Escape closes it, and Ctrl+N did nothing behind it")
    stop()


def steps_migrate(ptr, env, start_demo):
    record = f"{work}/data/.eds-move.txt"
    start_demo(env)
    shot("migrate")
    ptr.key("esc")
    closed = shot("migrate-closed")
    check(not os.path.exists(record), "Escape on the move dialog moves nothing")
    stop()
    start_demo(env)
    ptr.key("enter")
    time.sleep(1.5)
    moved = shot("migrate-moved")
    check(os.path.exists(record), "Enter presses Move")
    check(same(closed, moved, "1100x400+0+50") is False, "what moved shows in the window")
    stop()


def main():
    ui.seed(f"{work}/data")
    path = f"{work}/data/errands/a.ics"
    text = open(path).read().replace("END:VTODO", "DUE:20261226T100000\r\nEND:VTODO")
    open(path, "w").write(text)
    mode = f"{work}/home/.config/cosmic/com.system76.CosmicTheme.Mode/v1"
    os.makedirs(mode)
    open(f"{mode}/is_dark", "w").write("true")
    open(f"{mode}/auto_switch", "w").write("false")
    if ui.vdesk("start", f"{ui.W}x{ui.H}").returncode != 0:
        sys.exit("vdesk did not start")
    envf = f"{os.environ['XDG_RUNTIME_DIR']}/vdesk-{ui.NAME}/env"
    venv = dict(l.split("=", 1) for l in open(envf).read().splitlines() if "=" in l)
    sock = f"{os.environ['XDG_RUNTIME_DIR']}/{venv['WAYLAND_DISPLAY']}"
    ptr = ui.Pointer(ui.VINPUT, sock, ui.W, ui.H, ui.procs)
    env = {"PATH": os.environ["PATH"], "HOME": f"{work}/home", "XDG_CONFIG_HOME": f"{work}/home/.config",
           "XDG_RUNTIME_DIR": os.environ["XDG_RUNTIME_DIR"], "WAYLAND_DISPLAY": sock,
           "DBUS_SESSION_BUS_ADDRESS": venv["DBUS_SESSION_BUS_ADDRESS"], "COSMIC_DISABLE_DIRECT_SCANOUT": "1",
           "LISTASTIC_DATA_DIR": f"{work}/data", "LISTASTIC_NOW": "2026-12-21T08:00", "LANG": "en_US.UTF-8"}
    open(f"{work}/app.log", "w").close()

    def start_demo(env):
        log = open(f"{work}/app.log", "a")
        ui.APP = subprocess.Popen([ui.BIN, "--demo"], env={**env, "LISTASTIC_SCENE": "migrate"}, stdout=log,
                                  stderr=subprocess.STDOUT)
        ui.procs.append(ui.APP)
        time.sleep(2.5)

    ui.start_app(env, [])
    steps_dates(ptr)
    steps_tab(ptr)
    steps_delete(ptr)
    steps_drawer(ptr)
    stop()
    steps_accounts(ptr, env)
    steps_migrate(ptr, env, start_demo)


if __name__ == "__main__":
    try:
        main()
    finally:
        ui.cleanup()
    if ui.failures:
        print(f"{len(ui.failures)} check(s) failed", file=sys.stderr)
        sys.exit(1)
    print("dialog-check: ok", file=sys.stderr)
