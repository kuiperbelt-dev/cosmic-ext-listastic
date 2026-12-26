#!/usr/bin/env python3
"""A stand-in for the alert service's Snooze and Dismiss on a private session bus: prints each call as one line.

usage: DBUS_SESSION_BUS_ADDRESS=... tools/fake-alerts.py
"""
import json
import gi

gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib

NAME = "io.github.prestonbrown.cosmic_ext_alerts"
PATH = "/io/github/prestonbrown/cosmic_ext_alerts"
XML = """<node><interface name="io.github.prestonbrown.CosmicExtAlerts1">
<method name="Snooze"><arg type="a(ss)" direction="in"/><arg type="x" direction="in"/><arg type="u" direction="out"/></method>
<method name="Dismiss"><arg type="a(ss)" direction="in"/><arg type="u" direction="out"/></method>
</interface></node>"""


def called(_conn, _sender, _path, _iface, method, params, invocation):
    args = params.unpack()
    print(json.dumps([method, *args]), flush=True)
    invocation.return_value(GLib.Variant("(u)", (len(args[0]),)))


def acquired(conn, _name):
    conn.register_object(PATH, Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0], called, None, None)
    print("ready", flush=True)


Gio.bus_own_name(Gio.BusType.SESSION, NAME, Gio.BusNameOwnerFlags.NONE, acquired, None, None)
GLib.MainLoop().run()
