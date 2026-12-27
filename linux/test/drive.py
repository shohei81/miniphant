#!/usr/bin/env python3
"""Drives the running app through the accessibility tree (AT-SPI), as a
screen reader would: `drive.py click <name> [role]` presses the first
control with that accessible name, `drive.py has <text>` succeeds once
something on show has the text in its name, `drive.py named <name>` once
that is the whole of it, `drive.py spot <name> [role]` where the pointer is on
it, `drive.py focus` prints the name of what has the
keyboard, `drive.py place` what the status line says and how many windows have
a head, `drive.py written` what stands in the fields, and `drive.py tree` what
the app exposes. `drive.py listen <file>` writes down what the app has a screen
reader say, a line for each, until it is ended; `drive.py read [role]` prints
what is on show as one is read it, or what has a role: the role, the name, the
description, the states that count and the text, between tabs,
`drive.py caret` the line of the text with the keyboard its caret is on, and
`drive.py field` the field with the keyboard and what is chosen in its list."""
import os
import sys
import time

import pyatspi
from gi.repository import GLib

# What GTK counts as one point is so many of the screen's.
SCALE = int(os.environ.get("GDK_SCALE", 1))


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


def spot(name, role=None):
    """The middle of the first thing on show that has that name, or else has it
    in its name; in the screen's points."""
    for _ in range(25):
        named = [node for node in on_show() if name in node.name and role in (None, node.getRoleName())]
        for node in [node for node in named if node.name == name] + named:
            area = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
            if area.width > 0 and area.height > 0:
                window = node
                while window.parent.getRoleName() != "application":
                    window = window.parent
                # GTK counts from inside of the shadow it draws at the edges, on
                # both sides of it, and leaves out what the boxes around a widget
                # have as padding, which is up to 14: with half of that a click
                # meets the smallest button.
                edge = window.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
                middle = (area.x + area.width // 2 - 2 * edge.x, area.y + area.height // 2 - 2 * edge.y)
                return (middle[0] + 7) * SCALE, (middle[1] + 7) * SCALE
        time.sleep(0.2)
    sys.exit(f"nothing named {name!r} on show")


def text_of(node):
    try:
        text = node.queryText()
    except NotImplementedError:
        return ""
    return text.getText(0, -1)


def described(node):
    """What there is to know of a node, in one line."""
    states = node.getState()
    counts = [name for name in ("selected", "expanded", "checked", "focused")
              if states.contains(getattr(pyatspi, f"STATE_{name.upper()}"))]
    parts = [node.getRoleName(), node.name, node.description, ",".join(counts), text_of(node)]
    return "\t".join(part.replace("\n", "⏎") for part in parts)


def listen(path):
    def heard(event):
        with open(path, "a") as file:
            file.write(str(event.any_data).replace("\n", "⏎") + "\n")
    pyatspi.Registry.registerEventListener(heard, "object:announcement")
    pyatspi.Registry.start()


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
        at = max((i for i, name in enumerate(said) if name in modes), default=len(said))
        heads = sum(node.getRoleName() == "tool bar" for node in nodes)
        print(" ".join(name for name in said[at:] if name), f"in {heads}")
    elif command == "listen":
        listen(*args)
    elif command == "read":
        print("\n".join(described(node) for node in on_show() if not args or node.getRoleName() in args))
    elif command == "caret":
        node = next(node for node, _ in walk(app()) if node.getState().contains(pyatspi.STATE_FOCUSED))
        text = node.queryText()
        print(text.getStringAtOffset(text.caretOffset, pyatspi.TEXT_GRANULARITY_LINE)[0].rstrip("\n"))
    elif command == "field":
        node = next(node for node, _ in walk(app()) if node.getState().contains(pyatspi.STATE_FOCUSED))
        lists = [relation.getTarget(i) for relation in node.getRelationSet()
                 if relation.getRelationType() == pyatspi.RELATION_CONTROLLER_FOR
                 for i in range(relation.getNTargets())]
        rows = [row for rows in lists for row in rows if row.getState().contains(pyatspi.STATE_SELECTED)]
        print("\n".join(described(node) for node in [node, *rows]))
    elif command == "has":
        sys.exit(not has(*args))
    elif command == "named":
        sys.exit(not has(*args, whole=True))
    elif command == "focus":
        for node, _ in walk(app()):
            if node.getState().contains(pyatspi.STATE_FOCUSED):
                print(node.name)
    elif command == "spot":
        print(*spot(*args))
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
