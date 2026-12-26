#!/usr/bin/env python3
"""Clicks against the real window with a private Evolution Data Server (vendor/cosmic-ext-eds/tools/test-eds.sh) in a
virtual desktop (vdesk). Checks what the window shows and what ends up stored in EDS.

usage: tools/eds-check.py [SHOTS_DIR]        needs a release build of this app and of the examples:
       cargo build --release --manifest-path vendor/cosmic-ext-eds/Cargo.toml -p eds-calendar --examples --target-dir target
env:   VINPUT = path of vinput.py; THEME=dark|light (default dark); EXPLORE=1 only takes a first screenshot

Nothing here touches the live desktop, session bus, accounts or data folder.
"""
import os, re, shutil, subprocess, sys, tempfile, time

from pointer import Pointer

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
EDS = os.path.join(REPO, "vendor", "cosmic-ext-eds")
RIG_SCRIPT = f"{EDS}/tools/test-eds.sh"
BIN = os.environ.get("BIN", f"{REPO}/target/release/cosmic-ext-listastic")
VINPUT = os.environ.get("VINPUT") or os.path.join(os.path.dirname(os.path.abspath(__file__)), "vinput.py")
if not os.path.isfile(VINPUT):
    sys.exit("set VINPUT to the path of vinput.py (a virtual pointer and keyboard for a vdesk instance)")
for need in ("cosmic-ext-listastic", "examples/add_task", "examples/dump_tasks", "examples/rename"):
    if not os.path.isfile(f"{REPO}/target/release/{need}"):
        sys.exit(f"target/release/{need} is missing; build it first:\n"
                 "  cargo build --release\n"
                 "  cargo build --release --manifest-path vendor/cosmic-ext-eds/Cargo.toml -p eds-calendar --examples --target-dir target")
SHOTS = sys.argv[1] if len(sys.argv) > 1 else None
THEME = os.environ.get("THEME", "dark")
W, H = int(os.environ.get("W", 1100)), int(os.environ.get("H", 720))
os.environ["VDESK_NAME"] = os.environ.get("VDESK_NAME", "listastic-eds")
for v in ("WAYLAND_DISPLAY", "DISPLAY", "DBUS_SESSION_BUS_ADDRESS"):
    os.environ.pop(v, None)

work = tempfile.mkdtemp(prefix="listastic-eds.")
procs, failures = [], []
rig = None
app = None
step_no = 0


def log(msg):
    print(time.strftime("%H:%M:%S"), msg, file=sys.stderr, flush=True)


def check(cond, what):
    log(("ok   " if cond else "FAIL ") + what)
    if not cond:
        failures.append(what)


def vdesk(*a):
    return subprocess.run(["vdesk", *a], capture_output=True, text=True)


def shot(label):
    global step_no
    step_no += 1
    if SHOTS:
        os.makedirs(SHOTS, exist_ok=True)
        vdesk("shot", f"{SHOTS}/{step_no:02d}-{label}-{THEME}.png")


def rig_env():
    out = subprocess.run([RIG_SCRIPT, "env", rig], capture_output=True, text=True, check=True).stdout
    return dict(l.split("=", 1) for l in out.splitlines() if "=" in l)


def in_rig(*cmd):
    return subprocess.run([RIG_SCRIPT, "ctl", rig, "exec", *cmd], capture_output=True, text=True)


def tasks(list_name):
    r = in_rig(f"{REPO}/target/release/examples/dump_tasks", list_name)
    return {l.split("|")[0]: l.split("|")[1:] for l in r.stdout.splitlines() if "|" in l}


def rename(title, new):
    r = in_rig(f"{REPO}/target/release/examples/rename", "Chores", title, new)
    if r.returncode != 0:
        sys.exit("the task could not be renamed: " + r.stderr)


def stored(uid, list_dir="rig-chores"):
    path = f"{rig}/data/evolution/tasks/{list_dir}/tasks.ics"
    return open(path).read().replace("\r\n", "\n") if os.path.exists(path) else ""


def wait_until(fn, secs=8.0):
    end = time.time() + secs
    while time.time() < end:
        if fn():
            return True
        time.sleep(0.1)
    return fn()


def app_log():
    return open(f"{work}/app.log").read()


def start_app(sock, tools_dir):
    global app
    env = rig_env()
    env.update({"PATH": tools_dir, "WAYLAND_DISPLAY": sock, "COSMIC_DISABLE_DIRECT_SCANOUT": "1",
                "LISTASTIC_NOW": "2027-03-05T08:00", "LISTASTIC_DATA_DIR": f"{work}/data/lists", "TZ": "America/New_York"})
    logf = open(f"{work}/app.log", "w")
    app = subprocess.Popen([BIN], env=env, stdout=logf, stderr=subprocess.STDOUT)
    procs.append(app)
    wait_until(lambda: "started" in app_log(), 15)
    time.sleep(1.5)


def stop_app():
    global app
    if app:
        app.kill()
        app.wait()
        app = None


def cleanup():
    if failures:
        print(app_log()[-3000:] if os.path.exists(f"{work}/app.log") else "", file=sys.stderr)
    for p in procs:
        try:
            p.kill()
        except Exception:
            pass
    vdesk("stop")
    if rig:
        subprocess.run([RIG_SCRIPT, "stop", rig], capture_output=True)
    shutil.rmtree(work, ignore_errors=True)


def tools_dir(with_accounts):
    """A PATH holding only a stand-in for the accounts tool, or nothing: the real tool is never started."""
    d = f"{work}/tools-{'with' if with_accounts else 'without'}"
    os.makedirs(d, exist_ok=True)
    if with_accounts:
        p = f"{d}/gnome-online-accounts-gtk"
        open(p, "w").write(f"#!/bin/sh\necho started >> {work}/accounts.log\n")
        os.chmod(p, 0o755)
    return d


def steps(ptr, sock):
    shot("start")
    # Sidebar rows by their position are read from the first screenshot; see the constants below.
    ptr.click(*SIDEBAR["Chores"])
    shot("chores")
    # Check circle of "Do the dishes". Another program renames it right before; the window may not have heard.
    rename("Do the dishes", "Do all the dishes")
    ptr.click(*ROW["dishes-circle"])
    shot("dishes-checked")
    check(wait_until(lambda: "STATUS:COMPLETED" in re.search(r"UID:dishes\n(.*?)END:VTODO", stored("dishes"), re.S).group(1)
                     if re.search(r"UID:dishes\n(.*?)END:VTODO", stored("dishes"), re.S) else False),
          "the check circle completes the task in EDS")
    check(tasks("Chores")["dishes"][0] == "Do all the dishes", "and keeps the title another program just gave it")
    # The first row left: Delete, right after another program renamed it.
    time.sleep(1.0)
    ptr.key("down")
    shot("before-delete")
    rename("Pay the water bill", "Pay all bills")
    ptr.key("delete")
    time.sleep(1.5)
    shot("not-deleted")
    check(tasks("Chores").get("bill", [""])[0] == "Pay all bills", "Delete leaves a task that another program just changed")
    check("a store write failed: changed" in app_log(), "and the window says so")
    # Another program adds a task: the window shows it without any action.
    time.sleep(2.0)
    log_before = app_log()
    t0 = time.time()
    in_rig(f"{REPO}/target/release/examples/add_task", "Chores", "Added by another program")
    seen = wait_until(lambda: "the lists changed" in app_log()[len(log_before):], 10)
    latency = time.time() - t0
    check(seen, f"a task added by another program reaches the window ({latency * 1000:.0f} ms)")
    time.sleep(0.5)
    shot("live-add")
    # Quick add into this list with a flag and a high priority.
    ptr.chord("ctrl+n")
    ptr.text("take out the bins tomorrow 9am ")
    for _ in range(3):
        ptr.chord("shift+1")
    ptr.text(" ")
    ptr.chord("shift+8")
    shot("quick-add")
    ptr.key("enter")
    ok = wait_until(lambda: any("take out the bins" in v[0] for v in tasks("Chores").values()))
    check(ok, "quick add saves a task in the open list")
    if ok:
        uid = [u for u, v in tasks("Chores").items() if "take out the bins" in v[0]][0]
        text = "".join(stored(uid, d) for d in os.listdir(f"{rig}/data/evolution/tasks"))
        check("X-PINNED:true" in text and "PRIORITY:1" in text and "DUE:20270306T090000" in text,
              f"the flag, the priority and the due time are stored in EDS ({text[-300:]!r})")
    # A new list is a new task list source in EDS.
    ptr.click(*SIDEBAR["add-list"])
    ptr.text("garage")
    ptr.key("enter")
    shot("list-created")
    check(wait_until(lambda: "DisplayName=garage" in "".join(
        open(f"{rig}/config/evolution/sources/{f}").read() for f in os.listdir(f"{rig}/config/evolution/sources"))),
        "Add list creates a task list in EDS")
    # The Accounts entry starts the accounts tool.
    stop_app()
    start_app(sock, tools_dir(True))
    ptr.click(30, 24)
    shot("file-menu")
    ptr.click(*MENU["accounts"])
    check(wait_until(lambda: os.path.exists(f"{work}/accounts.log")), "Accounts… starts the accounts tool")
    check(app and app.poll() is None, "the app is still up after the menu entry")
    stop_app()
    # Without the tool the window says how to install it.
    start_app(sock, tools_dir(False))
    ptr.click(30, 24)
    ptr.click(*MENU["accounts"])
    shot("accounts-missing")
    check(wait_until(lambda: "online accounts could not be started: NotFound" in app_log()),
          "without the tool the app reports it is not found and shows the install dialog")
    ptr.click(*DIALOG["copy"])
    ptr.click(*DIALOG["close"])
    shot("accounts-closed")
    check(app and app.poll() is None, "closing the install dialog leaves the app running")
    stop_app()
    due_window(ptr, sock)


def due_window(ptr, sock):
    """--show-due against EDS: Enter completes the task, found by its source and UID."""
    env = rig_env()
    env.update({"PATH": tools_dir(False), "WAYLAND_DISPLAY": sock, "COSMIC_DISABLE_DIRECT_SCANOUT": "1",
                "LISTASTIC_NOW": "2027-03-05T08:00", "LISTASTIC_DATA_DIR": f"{work}/data/lists", "TZ": "America/New_York"})
    logf = open(f"{work}/due.log", "w")
    due = subprocess.Popen([BIN, "--show-due", "rig-chores", "trip"], env=env, stdout=logf, stderr=subprocess.STDOUT)
    procs.append(due)
    wait_until(lambda: "due window:" in open(f"{work}/due.log").read(), 15)
    time.sleep(1.5)
    shot("due")
    ptr.key("enter")
    done = lambda: "STATUS:COMPLETED" in (re.search(r"UID:trip\n(.*?)END:VTODO", stored("trip"), re.S) or [""])[0]
    check(wait_until(done), "Enter in the Due window completes the task in EDS")
    check(wait_until(lambda: due.poll() is not None), "and the window closes")


def ics(uid, title, order=None, parent=None, section=None):
    lines = ["BEGIN:VCALENDAR", "VERSION:2.0", "BEGIN:VTODO", f"UID:{uid}", f"SUMMARY:{title}", "CREATED:20261220T100000Z"]
    if order is not None:
        lines.append(f"X-APPLE-SORT-ORDER:{order}")
    if parent:
        lines.append(f"RELATED-TO:{parent}")
    if section:
        lines.append(f"X-COSMIC-LISTASTIC-SECTION:{section}")
    return "\r\n".join(lines + ["END:VTODO", "END:VCALENDAR"]) + "\r\n"


def seed_old_files(root):
    """The old file store: two lists, one with a section and a subtask."""
    for lid, name, extra, items in (
        ("garden", "Garden", "section=Shed\n", [("g1", "Rake the leaves", 0, None, "Shed"), ("g2", "Bag them", 1, "g1", "Shed")]),
        ("pantry", "Pantry", "", [("p1", "Count the cans", 0, None, None)]),
    ):
        os.makedirs(f"{root}/{lid}")
        open(f"{root}/{lid}/list.meta", "w").write(f"name={name}\ncolor=#4fc9d8\n{extra}")
        for uid, title, order, parent, section in items:
            open(f"{root}/{lid}/{uid}.ics", "w").write(ics(uid, title, order, parent, section))


def eds_list_names():
    out = ""
    d = f"{rig}/config/evolution/sources"
    for f in os.listdir(d):
        out += open(f"{d}/{f}").read()
    return out


def tree_digest(root):
    out = {}
    for d, _, files in os.walk(root):
        for f in files:
            if not f.startswith("."):
                out[os.path.join(d, f)] = open(os.path.join(d, f), "rb").read()
    return out


def run_cli(sock, *args):
    env = rig_env()
    env.update({"PATH": tools_dir(False), "LISTASTIC_NOW": "2027-03-05T08:00", "LISTASTIC_DATA_DIR": f"{work}/data/lists",
                "TZ": "America/New_York"})
    return subprocess.run([BIN, *args], env=env, capture_output=True, text=True, timeout=60)


def steps_migrate(ptr, sock):
    """The one-time offer to move the old file lists into EDS, the default list, and the command line."""
    old = f"{work}/data/lists"
    progress = f"{old}/.eds-move.txt"
    before = tree_digest(old)
    shot("offer")
    check("offering to move 2 old lists with 3 reminders" in app_log(), "the offer is shown for 2 lists and 3 reminders")
    # Not now: nothing is written, the offer comes back at the next start.
    ptr.click(*OFFER["later"])
    time.sleep(0.5)
    check(not os.path.exists(progress) and "Garden" not in eds_list_names(), "Not now changes nothing")
    stop_app(); start_app(sock, tools_dir(False))
    check("offering to move" in app_log(), "the offer comes back at the next start")
    # Don't ask again: remembered.
    ptr.click(*OFFER["never"])
    time.sleep(0.5)
    check("declined=true" in open(progress).read() and "Garden" not in eds_list_names(), "Don't ask again is remembered, nothing moved")
    stop_app(); start_app(sock, tools_dir(False))
    check("offering to move" not in app_log(), "the offer does not come back after Don't ask again")
    stop_app()
    os.remove(progress)
    start_app(sock, tools_dir(False))
    # Move.
    ptr.click(*OFFER["move"])
    check(wait_until(lambda: os.path.exists(progress) and "complete=true" in open(progress).read(), 20), "the move completes")
    shot("moved")
    names = eds_list_names()
    check("DisplayName=Garden" in names and "DisplayName=Pantry" in names, "both lists exist in EDS")
    g = tasks("Garden")
    check(sorted(v[0] for v in g.values()) == ["Bag them", "Rake the leaves"], f"the Garden reminders are in EDS ({g})")
    check(sorted(v[0] for v in tasks("Pantry").values()) == ["Count the cans"], "the Pantry reminder is in EDS")
    garden_dir = [d for d in os.listdir(f"{rig}/data/evolution/tasks") if "RELATED-TO:g1" in stored("", d)]
    check(bool(garden_dir), "the subtask keeps its parent in EDS")
    check(tree_digest(old).keys() >= before.keys() and all(tree_digest(old)[k] == v for k, v in before.items()),
          "the old files are all still there, unchanged")
    stop_app(); start_app(sock, tools_dir(False))
    check("offering to move" not in app_log(), "no offer after a completed move")
    shot("after-move")
    if os.environ.get("EXPLORE"):
        return
    # The default list: chosen in the list drawer, used by quick add and the command line.
    ptr.click(*SIDEBAR2["Pantry"])
    ptr.click(1010, 87)
    shot("drawer-default")
    ptr.click(*DRAWER["default"])
    shot("drawer-default-on")
    ptr.click(*DRAWER["save"])
    settings = f"{work}/data/settings.txt"
    check(wait_until(lambda: os.path.exists(settings) and "default_list=" in open(settings).read()
                     and open(settings).read().strip() != "default_list="), "the default list is saved in the settings")
    ptr.click(70, 90)  # Today, a smart list
    ptr.chord("ctrl+n")
    ptr.text("water the ferns")
    shot("quick-default")
    ptr.key("enter")
    check(wait_until(lambda: any(v[0] == "water the ferns" for v in tasks("Pantry").values())),
          "quick add in a smart list saves into the default list (Pantry, not the first list)")
    # The command line, as Sextant calls it.
    r = run_cli(sock, "--preview", "call dentist tomorrow 9am !!! #pantry")
    check(r.returncode == 0 and r.stdout == "call dentist\tPantry\t2027-03-06T09:00\thigh\t0\n", f"--preview prints the parse ({r.stdout!r} {r.stderr!r})")
    check(not any(v[0] == "call dentist" for v in tasks("Pantry").values()), "--preview saves nothing")
    r = run_cli(sock, "--add", "call dentist tomorrow 9am !!! #pantry")
    check(r.returncode == 0 and r.stdout.startswith("call dentist\tPantry\t2027-03-06T09:00\thigh"), f"--add saves ({r.stdout!r} {r.stderr!r})")
    check(any(v[0] == "call dentist" for v in tasks("Pantry").values()), "--add put it in the typed list in EDS")
    r = run_cli(sock, "--add", "pay the water bill friday")
    check(r.returncode == 0 and "\tPantry\t" in r.stdout, f"--add with no list uses the default list ({r.stdout!r})")
    r = run_cli(sock, "--add", "lost #nowhere")
    check(r.returncode == 1 and r.stdout == "", f"--add with an unknown list fails and prints nothing ({r.stderr!r})")
    r = run_cli(sock, "--today")
    lines = [l.split("\t") for l in r.stdout.splitlines()]
    check(r.returncode == 0 and any(l[1] == "Do the dishes" for l in lines), f"--today lists today's reminders ({r.stdout!r})")
    uid = [l[0] for l in lines if l[1] == "Do the dishes"][0]
    r = run_cli(sock, "--done", uid)
    check(r.returncode == 0 and "STATUS:COMPLETED" in stored(uid), f"--done completes it in EDS ({r.stderr!r})")
    # The window shows what the command line added.
    ptr.click(*SIDEBAR2["Pantry"])
    time.sleep(1.0)
    shot("pantry-after-cli")


OFFER = {"move": (784, 400), "later": (698, 400), "never": (362, 400)}
SIDEBAR2 = {"Garden": (80, 391), "Pantry": (80, 435)}
DRAWER = {"default": (1036, 397), "save": (675, 441)}


SIDEBAR = {"Chores": (80, 476), "add-list": (80, 685)}
ROW = {"dishes-circle": (336, 198)}
MENU = {"accounts": (60, 92)}
DIALOG = {"copy": (780, 426), "close": (708, 426)}


def main():
    global rig
    os.makedirs(f"{work}/data", exist_ok=True)
    out = subprocess.run([RIG_SCRIPT, "start"], capture_output=True, text=True)
    if out.returncode != 0:
        sys.exit("the rig did not start: " + out.stderr)
    rig = out.stdout.strip().splitlines()[-1]
    theme = f"{rig}/config/cosmic/com.system76.CosmicTheme.Mode/v1"
    os.makedirs(theme, exist_ok=True)
    open(f"{theme}/is_dark", "w").write("true" if THEME == "dark" else "false")
    open(f"{theme}/auto_switch", "w").write("false")
    if vdesk("start", f"{W}x{H}").returncode != 0:
        sys.exit("vdesk did not start")
    envf = f"{os.environ['XDG_RUNTIME_DIR']}/vdesk-{os.environ['VDESK_NAME']}/env"
    wl = dict(l.split("=", 1) for l in open(envf).read().splitlines() if "=" in l)["WAYLAND_DISPLAY"]
    sock = f"{os.environ['XDG_RUNTIME_DIR']}/{wl}"
    ptr = Pointer(VINPUT, sock, W, H, procs)
    if os.environ.get("MIGRATE"):
        seed_old_files(f"{work}/data/lists")
    start_app(sock, tools_dir(False))
    if os.environ.get("EXPLORE") and not os.environ.get("MIGRATE"):
        shot("explore")
        return
    (steps_migrate if os.environ.get("MIGRATE") else steps)(ptr, sock)


if __name__ == "__main__":
    try:
        main()
    finally:
        cleanup()
    if failures:
        print(f"{len(failures)} check(s) failed", file=sys.stderr)
        sys.exit(1)
    print("eds-check: ok", file=sys.stderr)
