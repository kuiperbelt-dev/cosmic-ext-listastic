#!/usr/bin/env python3
"""Clicks against the real window with a private Evolution Data Server (vendor/cosmic-ext-eds/tools/test-eds.sh) in a
virtual desktop (vdesk). Checks what the window shows and what ends up stored in EDS.

usage: tools/eds-check.py [SHOTS_DIR]        needs a release build of this app and of the examples:
       cargo build --release --manifest-path vendor/cosmic-ext-eds/Cargo.toml -p eds-calendar --examples --target-dir target
env:   VINPUT = path of vinput.py; THEME=dark|light (default dark)

Nothing here touches the live desktop, session bus, accounts or data folder.
"""
import signal, os, re, shutil, subprocess, sys, tempfile, time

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


def wait_until(fn, secs=20.0):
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
    if not wait_until(lambda: "all lists answered" in app_log(), 60):
        sys.exit("the window did not read its lists: " + app_log()[-2000:])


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


def tools_dir():
    """An empty PATH: no program of the live session, its accounts tool among them, is ever started."""
    d = f"{work}/tools"
    os.makedirs(d, exist_ok=True)
    return d


def steps(ptr, sock):
    shot("start")
    # Sidebar rows by their position are read from the first screenshot; see the constants below.
    ptr.click(*SIDEBAR["Chores"])
    shot("chores")
    ptr.settle()
    # Check circle of "Do the dishes". Another program renames it right before; the window may not have heard.
    rename("Do the dishes", "Do all the dishes")
    ptr.click(*ROW["dishes-circle"])
    shot("dishes-checked")
    check(wait_until(lambda: "STATUS:COMPLETED" in re.search(r"UID:dishes\n(.*?)END:VTODO", stored("dishes"), re.S).group(1)
                     if re.search(r"UID:dishes\n(.*?)END:VTODO", stored("dishes"), re.S) else False),
          "the check circle completes the task in EDS")
    check(tasks("Chores")["dishes"][0] == "Do all the dishes", "and keeps the title another program just gave it")
    # The first row left, once the checked one is out of view (a second): Delete, right after another program renamed it.
    time.sleep(1.5)
    ptr.settle()
    ptr.key("down")
    shot("before-delete")
    rename("Pay the water bill", "Pay all bills")
    ptr.key("delete")
    check(wait_until(lambda: "a store write failed: changed" in app_log()), "the window says the Delete was refused")
    shot("not-deleted")
    check(tasks("Chores").get("bill", [""])[0] == "Pay all bills", "Delete leaves a task that another program just changed")
    # Another program adds a task: the window shows it without any action.
    ptr.settle()
    log_before = app_log()
    t0 = time.time()
    in_rig(f"{REPO}/target/release/examples/add_task", "Chores", "Added by another program")
    seen = wait_until(lambda: "the lists changed" in app_log()[len(log_before):], 10)
    latency = time.time() - t0
    check(seen, f"a task added by another program reaches the window ({latency * 1000:.0f} ms)")
    ptr.settle()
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
    ptr.key("esc")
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


def command_line():
    """The command line, as Sextant calls it."""
    r = run_cli("--add", "call dentist tomorrow 9am !!! #errands")
    check(r.returncode == 0 and r.stdout.startswith("call dentist\tErrands\t2027-03-06T09:00\thigh"),
          f"--add saves ({r.stdout!r} {r.stderr!r})")
    check(any(v[0] == "call dentist" for v in tasks("Errands").values()), "--add put it in the typed list in EDS")
    r = run_cli("--add", "water the plants today 9pm #errands")
    check(r.returncode == 0, f"--add saves one for today ({r.stderr!r})")
    r = run_cli("--today")
    uid = next((l.split("\t")[0] for l in r.stdout.splitlines() if "\twater the plants\t" in l), None)
    check(r.returncode == 0 and uid, f"--today lists today's reminders ({r.stdout!r})")
    if not uid:
        return
    r = run_cli("--done", uid)
    stored_all = lambda: "".join(stored(uid, d) for d in os.listdir(f"{rig}/data/evolution/tasks"))
    check(r.returncode == 0 and "STATUS:COMPLETED" in stored_all(), f"--done completes it in EDS ({r.stderr!r})")


def run_cli(*args):
    env = rig_env()
    env.update({"PATH": tools_dir(), "LISTASTIC_NOW": "2027-03-05T08:00", "LISTASTIC_DATA_DIR": f"{work}/data/lists",
                "TZ": "America/New_York"})
    return subprocess.run([BIN, *args], env=env, capture_output=True, text=True, timeout=60)


SIDEBAR = {"Chores": (80, 456), "add-list": (80, 639)}
ROW = {"dishes-circle": (336, 198)}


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
    start_app(sock, tools_dir())
    steps(ptr, sock)
    command_line()


# A hung window ends the run through the cleanup below.
signal.signal(signal.SIGALRM, lambda *_: sys.exit("timed out"))
signal.alarm(300)

if __name__ == "__main__":
    try:
        main()
    finally:
        cleanup()
    if failures:
        print(f"{len(failures)} check(s) failed", file=sys.stderr)
        sys.exit(1)
    print("eds-check: ok", file=sys.stderr)
