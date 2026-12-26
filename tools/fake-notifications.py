#!/usr/bin/env python3
"""A stand-in notification daemon for a private session bus. Prints each card as one JSON line; a line
`click ID` on stdin is a click on that card: its first action, then the card closes.

usage: DBUS_SESSION_BUS_ADDRESS=... tools/fake-notifications.py
"""
import json
import sys

import gi

gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib

NAME = "org.freedesktop.Notifications"
PATH = "/org/freedesktop/Notifications"
XML = """<node><interface name="org.freedesktop.Notifications">
<method name="Notify"><arg type="s" direction="in"/><arg type="u" direction="in"/><arg type="s" direction="in"/>
<arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="as" direction="in"/>
<arg type="a{sv}" direction="in"/><arg type="i" direction="in"/><arg type="u" direction="out"/></method>
<method name="CloseNotification"><arg type="u" direction="in"/></method>
<signal name="ActionInvoked"><arg type="u"/><arg type="s"/></signal>
<signal name="NotificationClosed"><arg type="u"/><arg type="u"/></signal>
</interface></node>"""

bus = None
next_id = 1


def called(_conn, _sender, _path, _iface, method, params, invocation):
    global next_id
    if method != "Notify":
        invocation.return_value(None)
        return
    args = params.unpack()
    card = args[1] or next_id
    next_id += 0 if args[1] else 1
    print(json.dumps({"id": card, "app": args[0], "summary": args[3], "body": args[4], "actions": args[5]}), flush=True)
    invocation.return_value(GLib.Variant("(u)", (card,)))


def command(source, _condition):
    line = source.readline().split()
    if not line:
        loop.quit()
        return False
    if line[0] == "click":
        card = int(line[1])
        bus.emit_signal(None, PATH, NAME, "ActionInvoked", GLib.Variant("(us)", (card, "default")))
        bus.emit_signal(None, PATH, NAME, "NotificationClosed", GLib.Variant("(uu)", (card, 2)))
    return True


def acquired(conn, _name):
    global bus
    bus = conn
    conn.register_object(PATH, Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0], called, None, None)
    print(json.dumps({"ready": True}), flush=True)


loop = GLib.MainLoop()
Gio.bus_own_name(Gio.BusType.SESSION, NAME, Gio.BusNameOwnerFlags.NONE, acquired, None, None)
GLib.io_add_watch(sys.stdin, GLib.IO_IN | GLib.IO_HUP, command)
loop.run()
