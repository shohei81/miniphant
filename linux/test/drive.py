#!/usr/bin/env python3
"""Drives the running app through the accessibility tree (AT-SPI), as a
screen reader would: `drive.py click <name> [role]` presses the first
control with that accessible name, `drive.py has <text>` succeeds once
something on show has the text in its name, `drive.py named <name>` once
that is the whole of it, `drive.py focus` prints the name of what has the
keyboard, `drive.py place` what the status line says and how many windows have
a head, `drive.py written` what stands in the fields, and `drive.py tree` what
the app exposes."""
import sys
import time

import pyatspi
from gi.repository import GLib


def app():
    desktop = pyatspi.Registry.getDesktop(0)
    for _ in range(50):
        for found in desktop:
            if found is not None and found.name in ("miniphant", "Miniphant"):
                return found
        time.sleep(0.2)
    sys.exit("the app is not on the accessibility bus")


def walk(node, depth=0):
    yield node, depth
    for child in node:
        if child is not None:
            yield from walk(child, depth + 1)


def on_show():
    return (node for node, _ in walk(app()) if node.getState().contains(pyatspi.STATE_SHOWING))


def actionable(node):
    """The node, or the nearest one above it that can be pressed, for a
    name that is only on a label inside a control."""
    while node is not None:
        try:
            if node.queryAction().nActions > 0:
                return node
        except NotImplementedError:
            pass
        node = node.parent
    return None


def find(name, role=None):
    for _ in range(25):
        for node, _ in walk(app()):
            if node.name == name and (role is None or node.getRoleName() == role):
                found = actionable(node)
                if found is not None:
                    return found
        time.sleep(0.2)
    sys.exit(f"nothing named {name!r} to press")


def has(text, whole=False):
    for _ in range(25):
        if any(text == node.name if whole else text in node.name for node in on_show()):
            return True
        time.sleep(0.2)
    return False


def main():
    command, *args = sys.argv[1:]
    if command == "tree":
        print("\n".join("  " * depth + f"{node.getRoleName()} {node.name!r}" for node, depth in walk(app())))
    elif command == "written":
        fields = [node for node in on_show() if node.getRoleName() in ("text", "entry")]
        print("\n".join(node.queryText().getText(0, -1) for node in fields))
    elif command == "place":
        # Of what has several names the outermost says all.
        nodes = list(on_show())
        said = [node.name for node in nodes]
        modes = ("NORMAL", "INSERT", "VISUAL", "VISUAL LINE", "PROGRAM", "PICK", "COMMAND", "SEARCH")
        at = max(i for i, name in enumerate(said) if name in modes)
        heads = sum(node.getRoleName() == "tool bar" for node in nodes)
        print(" ".join(name for name in said[at:] if name), f"in {heads}")
    elif command == "has":
        sys.exit(not has(*args))
    elif command == "named":
        sys.exit(not has(*args, whole=True))
    elif command == "focus":
        for node, _ in walk(app()):
            if node.getState().contains(pyatspi.STATE_FOCUSED):
                print(node.name)
    elif command == "click":
        node = find(*args)
        action = node.queryAction()
        names = [action.getName(i) for i in range(action.nActions)]
        action.doAction(names.index("click") if "click" in names else 0)
    else:
        sys.exit(f"unknown command {command}")


for _ in range(10):
    try:
        main()
        break
    except GLib.GError:
        # Something went while it was looked at.
        time.sleep(0.1)
else:
    sys.exit("the app does not hold still")
