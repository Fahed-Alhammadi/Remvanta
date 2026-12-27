#!/usr/bin/env python3
"""Stands in for the tray of a Linux desktop: icons register here, and their names go to a file, one on each line."""
import sys

from gi.repository import Gio, GLib

XML = """<node><interface name="org.kde.StatusNotifierWatcher">
<method name="RegisterStatusNotifierItem"><arg type="s" direction="in"/></method></interface></node>"""


def called(_bus, _sender, _path, _interface, _method, parameters, call):
    with open(sys.argv[1], "a", encoding="utf-8") as file:
        file.write(parameters[0] + "\n")
    call.return_value(None)


def on_the_bus(bus, _name):
    bus.register_object("/StatusNotifierWatcher", Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0], called, None, None)


Gio.bus_own_name(Gio.BusType.SESSION, "org.kde.StatusNotifierWatcher", Gio.BusNameOwnerFlags.NONE, on_the_bus, None, None)
GLib.MainLoop().run()
