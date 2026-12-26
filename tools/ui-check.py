#!/usr/bin/env python3
"""Clicks, drags and keys against the real window in a virtual desktop (vdesk), then checks the saved files.

usage: tools/ui-check.py [SHOTS_DIR]     needs a release build; SHOTS_DIR keeps a screenshot after each step
env:   VINPUT = path of vinput.py (a virtual pointer and keyboard for the vdesk instance)
       SECTIONS=1, UNDO=1, LONG=1, SLOW=1, FAIL=1 or NARROW=1 (with W=760) runs those steps instead

Everything runs inside a private vdesk instance with an empty HOME and a scratch data folder.
Nothing touches the live desktop or the real data folder.
"""
import os, re, shutil, subprocess, sys, tempfile, time, glob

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


def check(cond, what):
    log(("ok   " if cond else "FAIL ") + what)
    if not cond:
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


def seed_long(data):
    """Thirty more reminders in Errands, the last twelve in a section, every fourth with notes."""
    open(f"{data}/errands/list.meta", "a").write("section=Shed\n")
    for i in range(30):
        extra = "DESCRIPTION:Made-up note" if i % 4 == 0 else ""
        open(f"{data}/errands/n{i:02}.ics", "w").write(
            ics(f"n{i:02}", f"Item {i:02}", 4 + i, section="Shed" if i >= 18 else None, extra=extra))


def task_file(list_id, uid):
    path = f"{work}/data/{list_id}/{uid}.ics"
    return open(path).read().replace("\r\n", "\n") if os.path.exists(path) else None


def prop(text, name):
    m = re.search(rf"^{name}[:;][^\n]*", text or "", re.M)
    return m.group(0).split(":", 1)[1] if m else None


APP = None


def app_alive():
    return APP is not None and APP.poll() is None


def shot(label):
    global step_no
    step_no += 1
    if SHOTS:
        os.makedirs(SHOTS, exist_ok=True)
        vdesk("shot", f"{SHOTS}/{step_no:02d}-{label}.png")




def order_of(uid, lid="errands"):
    return prop(task_file(lid, uid), "X-APPLE-SORT-ORDER")


ROW_Y = [198, 253, 308, 363]
CIRCLE_X, TITLE_X = 336, 400


def steps(ptr, restart):
    if os.environ.get("EXPERIMENT"):
        ptr.click(80, 391)
        ptr.drag(TITLE_X + 120, ROW_Y[2], TITLE_X + 120, ROW_Y[0])
        return
    shot("start")
    ptr.click(80, 391)  # Errands
    shot("errands")

    # Drag Charlie (third row) up onto Alpha.
    ptr.drag(TITLE_X + 120, ROW_Y[2], TITLE_X + 120, ROW_Y[0])
    shot("dragged")
    got = [order_of(u) for u in "cabd"]
    check(got == ["0", "1", "2", "3"], f"drag: Charlie, Alpha, Bravo, Delta get orders 0 to 3 (got {got})")

    # Select Bravo, Alt+Up moves it above Alpha.
    ptr.click(TITLE_X + 120, ROW_Y[2])
    ptr.chord("alt+up")
    shot("alt-up")
    got = [order_of(u) for u in "cbad"]
    check(got == ["0", "1", "2", "3"], f"alt+up: Charlie, Bravo, Alpha, Delta get orders 0 to 3 (got {got})")

    # Space completes the selected row.
    ptr.key("space")
    shot("space")
    check(prop(task_file("errands", "b"), "STATUS") == "COMPLETED", "space completes the selected row")

    # Check circle of the first row (Escape closes the detail pane, which reflows the list).
    ptr.key("esc")
    ptr.click(CIRCLE_X, ROW_Y[0])
    check(prop(task_file("errands", "c"), "STATUS") == "COMPLETED", "clicking the check circle completes the row")
    shot("circle")

    # Two clicks on a row edit its title in place; Enter starts a new row below, Tab nests it, Shift+Tab undoes it.
    ptr.double_click(TITLE_X, ROW_Y[1])  # Delta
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
    by_title = {}
    for f in glob.glob(f"{work}/data/errands/*.ics"):
        text = open(f).read().replace("\r\n", "\n")
        by_title[prop(text, "SUMMARY")] = text
    check("Deltax" in by_title, f"inline edit saved the new title (titles {sorted(by_title)})")
    check(prop(by_title.get("echo"), "RELATED-TO") == "d", "Tab made the new row a subtask of Delta")
    check(by_title.get("fox") is not None and prop(by_title["fox"], "RELATED-TO") is None, "Shift+Tab made it top level again")
    orders = {t: prop(by_title.get(t), "X-APPLE-SORT-ORDER") for t in ("Alpha", "Deltax", "fox")}
    check(orders["Deltax"] is not None and orders["fox"] is not None and int(orders["fox"]) == int(orders["Deltax"]) + 1,
          f"the new row sits right after Delta (orders {orders})")
    shot("after-edit")

    # Quick add: a pasted list is one reminder per line.
    ptr.chord("ctrl+n")
    ptr.text("one tomorrow")
    ptr.chord("shift+enter")
    ptr.text("two")
    shot("quick-two-lines")
    ptr.key("enter")
    titles = {}
    for f in glob.glob(f"{work}/data/errands/*.ics"):
        text = open(f).read().replace("\r\n", "\n")
        titles[prop(text, "SUMMARY")] = text
    check("one" in titles and "two" in titles, f"two lines make two reminders (titles {sorted(titles)})")
    check(prop(titles.get("one"), "DUE") == "20261222" or (prop(titles.get("one"), "DUE") or "").startswith("20261222"),
          "the first line's date is read")
    ptr.key("esc")
    steps_lists(ptr)
    steps_menu(ptr, restart)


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
    """New list, rename, recolor, delete and undo through the list drawer."""
    ptr.click(80, 685)  # Add list
    shot("drawer-new")
    ptr.text("garden")
    ptr.key("enter")
    shot("list-created")
    check(meta("garden") is not None and "name=garden\n" in meta("garden"), "Add list creates a list with the typed name")
    ptr.click(1010, 87)  # edit icon beside the count
    shot("drawer-edit")
    ptr.chord("ctrl+a")
    ptr.text("yard")
    ptr.click(858, 267)  # a color swatch (6th, Basil)
    ptr.click(675, 441)  # Save
    shot("renamed")
    m = meta("garden") or ""
    check("name=yard\n" in m and "color=#0b8043\n" in m, f"rename and recolor are saved ({m!r})")
    lid = lists_with_name("yard")[0]
    ptr.click(1010, 87)
    ptr.click(692, 489)  # Delete list
    shot("deleted")
    check(not os.path.exists(f"{work}/data/{lid}"), "Delete list removes the list folder")
    ptr.click(595, 681)  # Undo in the toast
    shot("undone")
    check(len(lists_with_name("yard")) == 1, "Undo puts the list back")

    # A section is added from the list header and kept in the list's metadata.
    ptr.click(80, 391)  # Errands
    shot("errands-again")
    ptr.click(600, 133)  # + Section
    ptr.text("garage")
    shot("section-typed")
    ptr.key("enter")
    shot("section-added")
    check("section=garage\n" in (meta("errands") or ""), f"a new section is saved ({meta('errands')!r})")

    # Arrow keys move the selection; Space completes the selected row.
    ptr.key("down")
    ptr.key("down")
    ptr.key("space")
    shot("arrows")
    check(prop(task_file("errands", "d"), "STATUS") == "COMPLETED", "Down, Down, Space completes the second row")


# Positions in the sections check, at the default window size.
SHED_HEADING = (500, 426)
SHED_FOLD = (325, 316)
SHED_EDIT = (1028, 317)
ZOO_ROW = (80, 436)
SECTION_DELETE = (645, 321)
VIEW_MENU = (131, 24)
CLOSE_BUTTON = (1076, 24)
VIEW_ABOUT = (170, 201)
NOTES = (880, 130)


def steps_menu(ptr, restart):
    """Choosing a menu entry closes its popup, which must not end the app."""
    ptr.click(30, 24)  # File
    shot("menu-open")
    ptr.click(60, 56)  # New reminder
    shot("menu-chosen")
    ptr.text("menu ok")
    ptr.key("enter")
    found = [f for f in glob.glob(f"{work}/data/*/*.ics") if "SUMMARY:menu ok" in open(f).read()]
    check(len(found) == 1 and app_alive(), "the app is still up after a menu entry and saves what is typed")
    steps_view(ptr)
    steps_quit(ptr)
    restart()
    ptr.click(*CLOSE_BUTTON)
    ends_cleanly("the close button")
    restart()
    ptr.click(*VIEW_MENU)
    ptr.send("chord ctrl+w")
    ends_cleanly("Ctrl+W with a menu open")


def steps_view(ptr):
    """Ctrl+Shift+/ opens the shortcuts drawer, Escape closes it, and the View menu ends with About."""
    ptr.key("esc")
    ptr.key("esc")
    time.sleep(0.5)
    before = png(f"{work}/a.png")
    vdesk("sh", "wtype", "-M", "ctrl", "-M", "shift", "-k", "slash", "-m", "shift", "-m", "ctrl")
    time.sleep(1.0)
    shot("shortcuts")
    png(f"{work}/b.png")
    check(drawer_apart(f"{work}/a.png", f"{work}/b.png"), "Ctrl+Shift+/ opens the shortcuts")
    ptr.key("esc")
    time.sleep(0.8)
    shot("shortcuts-closed")
    png(f"{work}/a.png")
    ptr.click(*VIEW_MENU)
    time.sleep(0.5)
    shot("view-menu")
    ptr.click(*VIEW_ABOUT)
    time.sleep(0.8)
    shot("about")
    png(f"{work}/b.png")
    check(drawer_apart(f"{work}/a.png", f"{work}/b.png"), "About opens from the View menu")
    ptr.key("esc")
    for _ in range(4):
        ptr.key("tab")
    shot("focus")
    check(app_alive(), "the app is still up after the View menu")


def ends_cleanly(what, limit=10.0):
    try:
        code = APP.wait(limit)
    except subprocess.TimeoutExpired:
        code = None
    check(code == 0, f"{what} ends the process with status 0 (got {code})")


def steps_quit(ptr):
    """Ctrl+Q straight after typing: the text is stored before the process ends."""
    ptr.key("esc")
    ptr.key("esc")
    ptr.click(80, 391)  # Errands
    ptr.click(TITLE_X + 120, ROW_Y[0])
    ptr.click(*NOTES)
    ptr.text("first")
    ptr.key("enter")
    ptr.text("second")
    shot("notes")
    ptr.send("chord ctrl+q")
    ends_cleanly("Ctrl+Q")
    stored = [open(f).read() for f in glob.glob(f"{work}/data/errands/*.ics")]
    check(any("DESCRIPTION:first\\nsecond" in t for t in stored), "the notes typed just before quitting are stored")


def png(path):
    vdesk("shot", path)
    return open(path, "rb").read()


def drawer_apart(a, b):
    """Whether two screenshots differ by as much as an open drawer: a tenth of the window or more."""
    out = subprocess.run(["compare", "-metric", "AE", a, b, "null:"], capture_output=True, text=True).stderr
    return float(out.split()[0]) > W * H / 10


def changes_within(ptr, key, limit=3.0):
    """Seconds from sending `key` until the window shows something different (polled screenshots), or None."""
    before = png(f"{work}/a.png")
    t0 = time.time()
    ptr.send(f"key {key}")
    while time.time() - t0 < limit:
        if png(f"{work}/b.png") != before:
            return time.time() - t0
    return None


def steps_slow(ptr):
    """Every store write takes 5 s (--slow-store 5000): the window must keep answering."""
    ptr.click(80, 391)  # Errands
    shot("slow-start")
    before = png(f"{work}/a.png")
    t0 = time.time()
    ptr.click(CIRCLE_X, ROW_Y[0])  # the click includes 0.4 s of waiting
    after = png(f"{work}/b.png")
    check(after != before, "the row shows as done at once, with the write still pending")
    check(prop(task_file("errands", "a"), "STATUS") != "COMPLETED", "the write has not landed yet")
    check(png(f"{work}/a.png") == png(f"{work}/b.png"), "control: two screenshots with no input are identical")
    lat = []
    for k in ("down", "down", "down", "up", "up"):
        d = changes_within(ptr, k)
        lat.append(d)
    shot("slow-keys")
    log(f"key to screen, seconds: {[None if d is None else round(d, 2) for d in lat]}")
    check(all(d is not None and d < 1.0 for d in lat), f"keys are answered within 1 s while a 5 s write runs ({lat})")
    deadline = t0 + 7
    while time.time() < deadline and prop(task_file("errands", "a"), "STATUS") != "COMPLETED":
        time.sleep(0.2)
    waited = time.time() - t0
    check(prop(task_file("errands", "a"), "STATUS") == "COMPLETED", f"the write lands after its delay ({waited:.1f} s)")
    # Quitting with a write pending waits for it.
    ptr.click(CIRCLE_X, ROW_Y[1])
    ptr.send("chord ctrl+q")
    ends_cleanly("Ctrl+Q during a slow write", 15.0)
    done = [u for u in "abcd" if prop(task_file("errands", u), "STATUS") == "COMPLETED"]
    check(len(done) == 2, f"the pending write landed before the process ended ({done})")


def steps_fail(ptr):
    """Every store write fails (--fail-store): the row changes at once, then goes back and a toast says why."""
    ptr.click(80, 391)  # Errands
    before = png(f"{work}/a.png")
    ptr.click(CIRCLE_X, ROW_Y[0])
    during = png(f"{work}/b.png")
    check(during != before, "the row shows as done before the store answers")
    time.sleep(1.6)
    shot("fail-toast")
    after = png(f"{work}/c.png")
    check(after != during, "the toast appears and the window changed again after the failed write")
    shot("fail-after")
    check(prop(task_file("errands", "a"), "STATUS") != "COMPLETED", "nothing was stored")
    ptr.click(CIRCLE_X, ROW_Y[0])
    time.sleep(0.8)
    check(app_alive(), "the app is still up after repeated failures")




def click_undo(ptr, undone):
    """Clicks along the toast's line until `undone` says the change is back."""
    for x in range(520, 760, 30):
        ptr.click(x, 681)
        if undone():
            return True
    return False


def steps_undo(ptr):
    """Undo after a deletion and after a repeating reminder moved on; quitting with a row still empty."""
    ptr.click(80, 391)  # Errands
    ptr.double_click(TITLE_X, ROW_Y[0])  # Alpha
    ptr.chord("ctrl+a")
    ptr.key("backspace")
    ptr.key("esc")
    shot("reminder-deleted")
    check(task_file("errands", "a") is None, "emptying a title deletes the reminder")
    click_undo(ptr, lambda: task_file("errands", "a"))
    shot("reminder-undone")
    check(prop(task_file("errands", "a"), "SUMMARY") == "Alpha", "Undo brings it back with its title")

    ptr.chord("ctrl+n")
    ptr.text("water every day")
    ptr.key("enter")
    ptr.key("esc")
    ptr.key("esc")
    path = [f for f in glob.glob(f"{work}/data/errands/*.ics") if "SUMMARY:water" in open(f).read()][0]
    due = lambda: prop(open(path).read().replace("\r\n", "\n"), "DUE")
    before = due()
    ptr.click(CIRCLE_X, ROW_Y[3] + 55)  # the fifth row
    shot("repeat-moved")
    check(before == "20261221" and due() == "20261222", f"checking off a daily reminder moves it a day ({before} to {due()})")
    click_undo(ptr, lambda: due() == before)
    check(due() == before, f"Undo takes the repeat back ({due()})")

    count = len(glob.glob(f"{work}/data/errands/*.ics"))
    ptr.key("esc")
    ptr.double_click(TITLE_X, ROW_Y[0])
    ptr.key("enter")
    shot("blank-row")
    ptr.send("chord ctrl+q")
    ends_cleanly("Ctrl+Q in an empty new row")
    left = glob.glob(f"{work}/data/errands/*.ics")
    check(len(left) == count and all("SUMMARY:\r" not in open(f, newline="").read() for f in left),
          f"no empty reminder is left behind ({count}, {len(left)})")


def steps_narrow(ptr):
    """In a narrow window the detail pane replaces the list; Back returns to it."""
    ptr.click(80, 391)  # Errands
    shot("narrow-list")
    ptr.click(420, 198)  # Alpha
    shot("narrow-detail")
    ptr.click(40, 66)  # Back, top left of the detail pane
    shot("narrow-back")
    ptr.click(336, 198)  # check circle: only reachable when the list is on screen again
    check(prop(task_file("errands", "a"), "STATUS") == "COMPLETED", "Back brings the list back in a narrow window")


# The list's view from top to bottom, and an x where only the fill of a row shows.
VIEW, FILL_X = (165, 645), 600


def chosen():
    """Top and bottom of the chosen row's fill as far as it is in view, or None."""
    png(f"{work}/a.png")
    column = f"1x{VIEW[1] - VIEW[0]}+{FILL_X}+{VIEW[0]}"
    out = subprocess.run(["convert", f"{work}/a.png", "-crop", column, "-depth", "8", "txt:"],
                         capture_output=True, text=True, check=True).stdout
    rgb = [tuple(int(h[i:i + 2], 16) for i in (0, 2, 4)) for h in re.findall(r"#([0-9A-F]{6})", out)]
    # The fill is the background tinted with the accent; lines and background are gray.
    ys = [VIEW[0] + i for i, (r, _, b) in enumerate(rgb) if b - r > 12]
    return (ys[0], ys[-1] + 1) if ys else None


def whole(band):
    """Rows are 54 high; one cut off by an edge of the view reaches that edge."""
    return band is not None and band[1] - band[0] >= 52


def hold(ptr, key, secs=3.0):
    ptr.send(f"press {key}")
    time.sleep(secs)
    ptr.send(f"release {key}")
    time.sleep(0.4)


def steps_long(ptr):
    """In a list longer than its view a key scrolls to the row it chose or moved, and a click does not scroll."""
    ptr.click(80, 391)  # Errands
    ptr.click(FILL_X, ROW_Y[1])  # the panel opens
    ptr.click(FILL_X, 632)  # Item 04, the ninth row, cut off at the bottom
    shot("clicked")
    band = chosen()
    check(band is not None and abs(band[0] - (ROW_Y[0] + 8 * 55 - 26)) <= 2, f"clicking a row that is cut off does not scroll ({band})")

    ptr.key("down")
    shot("down-once")
    band = chosen()
    check(whole(band) and 15 <= VIEW[1] - band[1] <= 30, f"Down shows the next row whole, with a little of the one below ({band})")
    ptr.key("up")
    ptr.key("up")
    up = chosen()
    check(whole(up) and band is not None and band[0] - up[0] == 2 * 55, f"Up to rows that show whole does not scroll ({up})")

    hold(ptr, "down")
    shot("held-down")
    band = chosen()
    check(whole(band), f"holding Down ends on a row that shows whole ({band})")
    ptr.click(CIRCLE_X, sum(band or (0, 0)) // 2)
    check(prop(task_file("errands", "n29"), "STATUS") == "COMPLETED", "it is the last reminder")
    ptr.key("esc")
    ptr.key("up")
    for _ in range(10):
        ptr.key("up")
    shot("section-top")
    band = chosen()
    check(whole(band) and band[0] - VIEW[0] >= 60, f"Up to the first reminder of a section shows its heading ({band})")
    hold(ptr, "up")
    shot("held-up")
    band = chosen()
    check(whole(band) and band[0] < ROW_Y[0] < band[1], f"holding Up ends at the top ({band})")

    for _ in range(12):
        ptr.chord("alt+down")
    shot("moved")
    band = chosen()
    check(whole(band) and order_of("a") == "12", f"Alt+Down moves the reminder on and it stays in view ({band}, {order_of('a')})")
    for _ in range(2):
        ptr.send("scroll -50")
    time.sleep(0.4)
    check(chosen() is None, "the wheel scrolls away from it")
    ptr.key("enter")
    shot("title")
    check(whole(chosen()), "Enter brings it back to edit its title")
    for i in range(6):
        ptr.key("enter")
        ptr.text(f"new {i}")
    shot("new-rows")
    check(whole(chosen()), "a row added below by Enter shows whole")
    ptr.chord("tab")
    shot("nested")
    check(whole(chosen()), "and so when Tab nests it")
    ptr.key("esc")
    ptr.key("esc")
    hold(ptr, "up")
    ptr.chord("ctrl+n")
    ptr.text("last")
    ptr.key("enter")
    shot("quick-added")
    check(whole(chosen()), "a reminder added with Ctrl+N shows whole")


def start_app(env, args):
    global APP
    logf = open(f"{work}/app.log", "a")
    APP = subprocess.Popen([BIN, "--files", *args], env=env, stdout=logf, stderr=subprocess.STDOUT)
    procs.append(APP)
    try:
        code = APP.wait(timeout=1)
    except subprocess.TimeoutExpired:
        pass
    else:
        sys.exit(f"{BIN} ended at the start with code {code}")
    want = open(f"{work}/app.log").read().count("started with") + 1
    for _ in range(100):
        if open(f"{work}/app.log").read().count("started with") >= want:
            break
        time.sleep(0.1)
    time.sleep(1.5)


def steps_sections(ptr, restart):
    """Sections: fold kept across a restart, drop into an empty one, drop on a sidebar list, rename, delete."""
    ptr.click(80, 391)  # Errands
    shot("sections")
    if os.environ.get("EXPLORE"):
        return
    # Drag Delta onto the heading of the empty section.
    ptr.drag(TITLE_X + 120, ROW_Y[3], *SHED_HEADING)
    shot("dropped-in-section")
    check(prop(task_file("errands", "d"), "X-COSMIC-LISTASTIC-SECTION") == "Shed", "dragging onto an empty section files the reminder there")

    # Drag Bravo onto the Zoo list in the sidebar.
    ptr.drag(TITLE_X + 120, ROW_Y[1], *ZOO_ROW)
    shot("dropped-on-list")
    check(task_file("errands", "b") is None and prop(task_file("zoo", "b"), "SUMMARY") == "Bravo",
          "dragging onto a sidebar list moves the reminder there")

    ptr.click(*SHED_FOLD)
    shot("folded")
    restart()
    ptr.click(80, 391)
    shot("folded-after-restart")
    check("folded=errands\tShed" in open(f"{work}/settings.txt").read(), "the folded section is saved")
    ptr.click(*SHED_FOLD)
    check("folded=" not in open(f"{work}/settings.txt").read(), "after a restart the section is still folded, so one click opens it")

    ptr.click(*SHED_EDIT)
    shot("section-editing")
    ptr.chord("ctrl+a")
    ptr.text("barn")
    ptr.key("enter")
    shot("section-renamed")
    check(prop(task_file("errands", "d"), "X-COSMIC-LISTASTIC-SECTION") == "barn" and "section=barn\n" in meta("errands")
          and "Shed" not in meta("errands"), f"renaming a section renames it on its reminders ({meta('errands')!r})")

    ptr.click(*SHED_EDIT)
    ptr.click(*SECTION_DELETE)
    shot("section-deleted")
    check(task_file("errands", "d") is not None and prop(task_file("errands", "d"), "X-COSMIC-LISTASTIC-SECTION") is None
          and "section=" not in meta("errands"), "deleting a section keeps its reminders")


def main():
    data = f"{work}/data"
    seed(data)
    if os.environ.get("SECTIONS"):
        open(f"{data}/errands/list.meta", "a").write("section=Shed\n")
    if os.environ.get("LONG"):
        seed_long(data)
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
               "LISTASTIC_DATA_DIR": data, "LISTASTIC_NOW": "2026-12-21T08:00", "LANG": "en_US.UTF-8"}
    extra = ["--slow-store", "5000"] if os.environ.get("SLOW") else ["--slow-store", "1500", "--fail-store"] if os.environ.get("FAIL") else []
    open(f"{work}/app.log", "w").close()
    start_app(app_env, extra)

    def restart():
        APP.kill()
        APP.wait()
        start_app(app_env, extra)

    if os.environ.get("SECTIONS"):
        steps_sections(ptr, restart)
        return
    if os.environ.get("UNDO"):
        steps_undo(ptr)
    elif os.environ.get("LONG"):
        steps_long(ptr)
    elif os.environ.get("SLOW"):
        steps_slow(ptr)
    elif os.environ.get("FAIL"):
        steps_fail(ptr)
    elif os.environ.get("NARROW"):
        steps_narrow(ptr)
    else:
        steps(ptr, restart)


if __name__ == "__main__":
    try:
        main()
    finally:
        cleanup()
    if failures:
        print(f"{len(failures)} check(s) failed", file=sys.stderr)
        sys.exit(1)
    print("ui-check: ok", file=sys.stderr)
