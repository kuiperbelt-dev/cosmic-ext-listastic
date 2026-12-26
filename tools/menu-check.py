#!/usr/bin/env python3
"""The menu bar with pointer and keys: every menu that is asked for stays up, and every way to close one works.

usage: tools/menu-check.py [SHOTS_DIR]     needs a release build; VINPUT as for ui-check.py; needs ImageMagick
env:   N = how many menus to open for each check (60)
       NESTED=1 runs in cosmic-comp (COMP, /usr/bin/cosmic-comp) nested in vdesk, where the window does not fill the
       screen. Only there can a click land outside the window.

Whether a menu is up is read from the app's Wayland log: its popup was created and not destroyed since.
"""
import importlib.util, os, re, subprocess, sys, time

os.environ.setdefault("VDESK_NAME", "listastic-menus")
_spec = importlib.util.spec_from_file_location("ui", os.path.join(os.path.dirname(os.path.abspath(__file__)), "ui-check.py"))
ui = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(ui)
check, work = ui.check, ui.work

N = int(os.environ.get("N", 60))
NESTED = bool(os.environ.get("NESTED"))
FILE, VIEW, ABOUT = (30, 24), ui.VIEW_MENU, ui.VIEW_ABOUT
INSIDE, OUTSIDE = (600, 400), (800, 600)
# Where the nested compositor puts the window's corner, and the window's size there.
AT, SIZE = ((184, 90), (732, 480)) if NESTED else ((0, 0), (ui.W, ui.H))


class Window:
    """The virtual pointer in the window's own coordinates."""

    def __init__(self, ptr):
        self.ptr = ptr

    def move(self, at):
        self.ptr.move(at[0] + AT[0], at[1] + AT[1])

    def click(self, at):
        # A compositor can send the first motion after a popup with the old position.
        self.move((at[0] + 1, at[1]))
        self.ptr.click(at[0] + AT[0], at[1] + AT[1])

    def escape(self):
        self.ptr.key("esc")


def popups():
    return re.findall(r"get_popup\(new id xdg_popup|-> xdg_popup[#@]\d+\.destroy|xdg_popup[#@]\d+\.popup_done",
                      open(f"{work}/app.log", errors="replace").read())


def menu_up():
    time.sleep(0.2)
    events = popups()
    return bool(events) and events[-1].startswith("get_popup")


def content(name):
    """A picture of the window below its header."""
    path = f"{ui.SHOTS or work}/{name}.png"
    os.makedirs(os.path.dirname(path), exist_ok=True)
    time.sleep(0.4)
    ui.vdesk("shot", path)
    crop = f"{SIZE[0] - 20}x{SIZE[1] - 80}+{AT[0] + 10}+{AT[1] + 60}"
    subprocess.run(["magick", path, "-crop", crop, "+repage", f"{path}.crop.png"], check=True)
    return f"{path}.crop.png"


def differ(a, b):
    out = subprocess.run(["compare", "-fuzz", "3%", "-metric", "AE", a, b, "null:"], capture_output=True, text=True).stderr
    return float(out.split()[0]) > 2000


def slide(w):
    w.click(FILE)
    missed = 0
    for i in range(N):
        w.move(FILE if i % 2 else VIEW)
        missed += not menu_up()
    check(missed == 0, f"sliding along the open menu bar shows each menu ({missed} of {N} missing)")
    w.click(INSIDE)
    check(not menu_up(), "a click in the window closes the menu")


def choose(w):
    missed = 0
    for _ in range(N):
        w.click(VIEW)
        if menu_up():
            w.click(ABOUT)
            time.sleep(0.3)
        else:
            missed += 1
        w.escape()
        w.escape()
    check(missed == 0, f"a menu opens after an entry was chosen ({missed} of {N} missing)")


def double(w):
    """Two clicks on an entry: the second can reach the menu while it closes."""
    for i in range(N):
        w.click(VIEW)
        w.move(ABOUT)
        # Both clicks in one go, or the second comes too late to find the menu.
        for step in ("down", "up", "down", "up"):
            w.ptr.send(step)
        time.sleep(0.3)
        if not ui.app_alive():
            break
        w.escape()
        w.escape()
    check(ui.app_alive(), f"the app survives a double click on an entry ({i + 1} of {N} tried)")


def escape(w):
    missed = left = 0
    for i in range(N):
        w.click(FILE if i % 2 else VIEW)
        missed += not menu_up()
        w.escape()
        left += menu_up()
    check(missed == 0, f"a menu opens after Escape closed one ({missed} of {N} missing)")
    check(left == 0, f"Escape closes the menu ({left} of {N} left open)")
    w.click(VIEW)
    w.click(ABOUT)
    w.move(INSIDE)
    drawer = content("drawer")
    w.click(FILE)
    w.escape()
    w.move(INSIDE)
    after = content("drawer-after-menu")
    check(not menu_up() and not differ(drawer, after), "Escape with a menu open leaves the drawer behind it open")
    w.escape()
    check(differ(after, content("drawer-closed")), "the next Escape closes the drawer")


def outside(w):
    unasked = missed = done = 0
    for i in range(N):
        w.click(FILE if i % 2 else VIEW)
        missed += not menu_up()
        before = popups().count("get_popup(new id xdg_popup")
        w.click(OUTSIDE)
        done += "popup_done" in popups()[-2:][0] or "popup_done" in popups()[-1]
        w.move(VIEW)
        w.move(FILE)
        time.sleep(0.2)
        unasked += popups().count("get_popup(new id xdg_popup") != before
    check(done == N, f"the compositor closes the menu for a click outside the window ({done} of {N})")
    check(missed == 0, f"a menu opens after such a click ({missed} of {N} missing)")
    check(unasked == 0, f"no menu opens by itself under the pointer after such a click ({unasked} of {N})")


def nested(base, outer):
    """Starts cosmic-comp inside vdesk with folders of its own; returns the app's environment for it."""
    for d in ("run", "state", "cache", "share"):
        os.makedirs(f"{work}/{d}")
    os.chmod(f"{work}/run", 0o700)
    env = {**base, "XDG_RUNTIME_DIR": f"{work}/run", "XDG_STATE_HOME": f"{work}/state", "XDG_CACHE_HOME": f"{work}/cache",
           "XDG_DATA_HOME": f"{work}/share", "DBUS_SYSTEM_BUS_ADDRESS": f"unix:path={work}/none"}
    comp = subprocess.Popen([os.environ.get("COMP", "/usr/bin/cosmic-comp")], stdout=open(f"{work}/comp.log", "w"),
                            env={**env, "WAYLAND_DISPLAY": outer, "COSMIC_BACKEND": "winit"}, stderr=subprocess.STDOUT)
    ui.procs.append(comp)
    for _ in range(100):
        names = [f for f in os.listdir(f"{work}/run") if re.fullmatch(r"wayland-\d+", f)]
        if names:
            time.sleep(2)
            return {**env, "WAYLAND_DISPLAY": names[0], "XDG_CURRENT_DESKTOP": "COSMIC"}
        time.sleep(0.1)
    sys.exit("cosmic-comp did not start: " + open(f"{work}/comp.log").read()[-500:])


def main():
    ui.seed(f"{work}/data")
    mode = f"{work}/home/.config/cosmic/com.system76.CosmicTheme.Mode/v1"
    os.makedirs(mode)
    open(f"{mode}/is_dark", "w").write("true")
    if ui.vdesk("start", f"{ui.W}x{ui.H}").returncode != 0:
        sys.exit("vdesk did not start")
    run = os.environ["XDG_RUNTIME_DIR"]
    venv = dict(l.split("=", 1) for l in open(f"{run}/vdesk-{ui.NAME}/env").read().splitlines() if "=" in l)
    outer = f"{run}/{venv['WAYLAND_DISPLAY']}"
    ptr = ui.Pointer(ui.VINPUT, outer, ui.W, ui.H, ui.procs)
    env = {"PATH": os.environ["PATH"], "HOME": f"{work}/home", "XDG_CONFIG_HOME": f"{work}/home/.config",
           "XDG_RUNTIME_DIR": run, "WAYLAND_DISPLAY": outer, "LANG": "en_US.UTF-8",
           "DBUS_SESSION_BUS_ADDRESS": venv["DBUS_SESSION_BUS_ADDRESS"]}
    if NESTED:
        env = nested(env, outer)
    open(f"{work}/app.log", "w").close()
    ui.start_app({**env, "WAYLAND_DEBUG": "1", "LISTASTIC_DATA_DIR": f"{work}/data", "LISTASTIC_NOW": "2026-12-21T08:00"}, [])
    w = Window(ptr)
    slide(w)
    choose(w)
    double(w)
    if not ui.app_alive():
        return
    escape(w)
    if NESTED:
        outside(w)
    check(ui.app_alive(), "the app is still up")


if __name__ == "__main__":
    try:
        main()
    finally:
        ui.cleanup()
    if ui.failures:
        print(f"{len(ui.failures)} check(s) failed", file=sys.stderr)
        sys.exit(1)
    print("menu-check: ok", file=sys.stderr)
