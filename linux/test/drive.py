#!/usr/bin/env python3
"""Drives the running app through the accessibility tree (AT-SPI), as a
screen reader would: `drive.py click <name> [role]` presses the first
control with that accessible name, `drive.py type <text>` types into the
focused field, `drive.py tree` prints what the app exposes."""
import sys
import time

import pyatspi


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


def actionable(node):
    """The node, or the nearest one above it that can be pressed: a menu
    item's name is often only on the label inside it."""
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


def main():
    command, *args = sys.argv[1:]
    if command == "tree":
        for node, depth in walk(app()):
            print("  " * depth + f"{node.getRoleName()} {node.name!r}")
    elif command == "click":
        node = find(*args)
        action = node.queryAction()
        names = [action.getName(i) for i in range(action.nActions)]
        action.doAction(names.index("click") if "click" in names else 0)
    else:
        sys.exit(f"unknown command {command}")


main()
