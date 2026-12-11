#!/usr/bin/env python3
"""A desktop notification server for a session without a desktop: it owns
org.freedesktop.Notifications, writes every notification it is sent to
standard output as one JSON line, and can press a notification's button:

    notifications.py serve            # run the server
    notifications.py press <id> <key> # as if the user clicked that button

NOTIFY_DELAY=<ms> makes the server answer Notify that much later, as a busy
desktop shell does.
"""
import json
import os
import sys

from gi.repository import Gio, GLib

NAME = "org.freedesktop.Notifications"
PATH = "/org/freedesktop/Notifications"
XML = """
<node><interface name="org.freedesktop.Notifications">
  <method name="Notify">
    <arg type="s" direction="in"/><arg type="u" direction="in"/><arg type="s" direction="in"/>
    <arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="as" direction="in"/>
    <arg type="a{sv}" direction="in"/><arg type="i" direction="in"/><arg type="u" direction="out"/>
  </method>
  <method name="CloseNotification"><arg type="u" direction="in"/></method>
  <method name="GetCapabilities"><arg type="as" direction="out"/></method>
  <method name="GetServerInformation">
    <arg type="s" direction="out"/><arg type="s" direction="out"/><arg type="s" direction="out"/><arg type="s" direction="out"/>
  </method>
  <method name="Press"><arg type="u" direction="in"/><arg type="s" direction="in"/></method>
  <signal name="ActionInvoked"><arg type="u"/><arg type="s"/></signal>
  <signal name="NotificationClosed"><arg type="u"/><arg type="u"/></signal>
</interface></node>
"""


def serve():
    counter = [0]

    def call(connection, sender, path, interface, method, params, invocation):
        if method == "Notify":
            app, replaces, _icon, summary, body, actions, _hints, _timeout = params.unpack()
            counter[0] += 1
            number = replaces or counter[0]
            buttons = dict(zip(actions[::2], actions[1::2]))
            print(json.dumps({"id": number, "app": app, "summary": summary, "body": body, "actions": buttons}), flush=True)
            reply = GLib.Variant("(u)", (number,))
            delay = int(os.environ.get("NOTIFY_DELAY", "0"))
            if delay:
                GLib.timeout_add(delay, lambda: invocation.return_value(reply) and False)
            else:
                invocation.return_value(reply)
        elif method == "CloseNotification":
            print(json.dumps({"closed": params.unpack()[0]}), flush=True)
            invocation.return_value(None)
        elif method == "GetCapabilities":
            invocation.return_value(GLib.Variant("(as)", (["actions", "body"],)))
        elif method == "GetServerInformation":
            invocation.return_value(GLib.Variant("(ssss)", ("test", "miniphant", "1", "1.2")))
        elif method == "Press":
            number, key = params.unpack()
            connection.emit_signal(None, PATH, NAME, "ActionInvoked", GLib.Variant("(us)", (number, key)))
            invocation.return_value(None)

    def acquired(connection, _name):
        info = Gio.DBusNodeInfo.new_for_xml(XML)
        connection.register_object(PATH, info.interfaces[0], call, None, None)

    Gio.bus_own_name(Gio.BusType.SESSION, NAME, Gio.BusNameOwnerFlags.NONE, acquired, None, None)
    GLib.MainLoop().run()


def press(number, key):
    bus = Gio.bus_get_sync(Gio.BusType.SESSION)
    bus.call_sync(NAME, PATH, NAME, "Press", GLib.Variant("(us)", (int(number), key)), None, 0, -1)


if sys.argv[1] == "serve":
    serve()
else:
    press(*sys.argv[2:])
