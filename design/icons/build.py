#!/usr/bin/env python3
"""Writes the icons of all four apps from the SVG files beside this script.

    python3 design/icons/build.py            writes what differs, removes what is gone
    python3 design/icons/build.py --check    changes nothing; fails when something differs

`*.svg` are icons: outlines on a grid of 24, stroked 1.75 wide with round caps
and joins. Filled are `miniphant.svg`, our own mark, `key-space.svg`, the open
box for Space in a key cap, and the marks of agents, `agents/*.svg`. An icon `file-text` and a mark `agents/claude.svg` become

    macOS     macos/Resources/icons/file-text.svg, agent-claude.svg (black, for template images)
    iOS       ios/Miniphant/Assets.xcassets/Icons/file-text.imageset, agent-claude.imageset
    Android   android/app/src/main/res/drawable/ic_file_text.xml, ic_agent_claude.xml
    Linux     linux/data/icons/file-text.path, agent-claude.path (path data for gsk::Path::parse;
              the app strokes the icons and fills `miniphant`, `key-space` and `agent-*`, by the
              nonzero rule)
    README    docs/images/agents/claude.svg, the marks alone, in a grey that shows on light and dark
"""
import json
import math
import pathlib
import re
import sys
import xml.etree.ElementTree as ElementTree

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent.parent
STROKE = 1.75
MARK = "<!-- Written by design/icons/build.py -->"

MACOS = ROOT / "macos/Resources/icons"
IOS = ROOT / "ios/Miniphant/Assets.xcassets"
ANDROID = ROOT / "android/app/src/main/res/drawable"
LINUX = ROOT / "linux/data/icons"
README = ROOT / "docs/images/agents"

# How many numbers each path command takes.
TAKES = {"M": 2, "L": 2, "H": 1, "V": 1, "C": 6, "S": 4, "Q": 4, "T": 2, "A": 7, "Z": 0}
NUMBER = re.compile(r"[+-]?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?")


def commands(data):
    """Splits path data into (letter, numbers), with every repeated command written out."""
    found, letter, at = [], None, 0
    separators = re.compile(r"[\s,]*")
    while True:
        at = separators.match(data, at).end()
        if at == len(data):
            return found
        if data[at].isalpha():
            letter = data[at]
            at += 1
            if letter in "zZ":
                found.append((letter, []))
                continue
        numbers = []
        while len(numbers) < TAKES[letter.upper()]:
            at = separators.match(data, at).end()
            # The two flags of an arc may stand together without a space: `a1 1 0 01.5 2`.
            if letter in "aA" and len(numbers) in (3, 4):
                numbers.append(float(data[at]))
                at += 1
                continue
            number = NUMBER.match(data, at)
            if number is None:
                raise ValueError(f"no number at {at} in {data!r}")
            numbers.append(float(number.group()))
            at = number.end()
        found.append((letter, numbers))
        letter = {"m": "l", "M": "L"}.get(letter, letter)


def absolute(data):
    """The same path in absolute M, L, C, Q, A and Z alone: what every app's parser reads alike."""
    path, x, y, start, control = [], 0.0, 0.0, (0.0, 0.0), None
    for letter, n in commands(data):
        kind, dx, dy = letter.upper(), 0.0, 0.0
        if letter.islower():
            dx, dy = x, y
        if kind == "Z":
            path.append(("Z", []))
            (x, y), control = start, None
            continue
        if kind == "H":
            kind, n = "L", [n[0] + dx, y]
        elif kind == "V":
            kind, n = "L", [x, n[0] + dy]
        elif kind == "A":
            n = n[:5] + [n[5] + dx, n[6] + dy]
        else:
            n = [value + (dy if i % 2 else dx) for i, value in enumerate(n)]
        if kind in "ST":
            curve = "C" if kind == "S" else "Q"
            last = control[1] if control and control[0] == curve else (x, y)
            kind, n = curve, [2 * x - last[0], 2 * y - last[1]] + n
        control = (kind, (n[-4], n[-3])) if kind in "CQ" else None
        x, y = n[-2:]
        if kind == "M":
            start = (x, y)
        path.append((kind, n))
    return path


def written(path):
    def number(value):
        text = f"{value:.3f}".rstrip("0").rstrip(".")
        return "0" if text == "-0" else text

    return " ".join(" ".join([kind, *map(number, n)]) for kind, n in path)


def outline(shape):
    """Path data of one SVG shape."""
    tag = shape.tag.rsplit("}", 1)[-1]

    def of(name, default=0.0):
        return float(shape.get(name, default))

    if tag == "path":
        return shape.get("d")
    if tag == "line":
        return f"M{of('x1')} {of('y1')}L{of('x2')} {of('y2')}"
    if tag in ("polyline", "polygon"):
        return f"M{shape.get('points')}{'Z' if tag == 'polygon' else ''}"
    if tag in ("circle", "ellipse"):
        x, y = of("cx"), of("cy")
        rx, ry = of("rx", of("r")), of("ry", of("r"))
        return f"M{x - rx} {y}a{rx} {ry} 0 1 0 {2 * rx} 0a{rx} {ry} 0 1 0 {-2 * rx} 0z"
    if tag == "rect":
        x, y, w, h = of("x"), of("y"), of("width"), of("height")
        rx = of("rx", of("ry"))
        ry = of("ry", rx)
        if not rx:
            return f"M{x} {y}h{w}v{h}h{-w}z"
        corner = f"a{rx} {ry} 0 0 1"
        return (
            f"M{x + rx} {y}h{w - 2 * rx}{corner} {rx} {ry}v{h - 2 * ry}{corner} {-rx} {ry}"
            f"h{2 * rx - w}{corner} {-rx} {-ry}v{2 * ry - h}{corner} {rx} {-ry}z"
        )
    raise ValueError(f"<{tag}> is not a shape this script knows")


def read(file):
    """The whole drawing of a source file as one path, and whether it is filled rather than stroked."""
    root = ElementTree.parse(file).getroot()
    if root.get("viewBox") != "0 0 24 24":
        raise ValueError(f"{file.name}: the grid must be 0 0 24 24")
    path = [step for shape in root for step in absolute(outline(shape))]
    for kind, n in path:
        ends = n[-2:]
        if any(math.isnan(v) or v < -0.01 or v > 24.01 for v in ends):
            raise ValueError(f"{file.name}: {kind} {ends} leaves the grid")
    return written(path), root.get("fill") != "none"


def icons():
    """Every icon: name, path data, and whether it is filled."""
    for file in sorted(HERE.glob("*.svg")):
        yield (file.stem, *read(file))
    for file in sorted((HERE / "agents").glob("*.svg")):
        yield (f"agent-{file.stem}", *read(file))


def svg(data, filled, ink="#000"):
    paint = (
        f'fill="{ink}"'
        if filled
        else f'fill="none" stroke="{ink}" stroke-width="{STROKE}" stroke-linecap="round" stroke-linejoin="round"'
    )
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">'
        f'<path {paint} d="{data}"/></svg>\n'
    )


def vector(data, filled):
    paint = (
        '        android:fillColor="@android:color/black"'
        if filled
        else '        android:strokeColor="@android:color/black"\n'
        f'        android:strokeWidth="{STROKE}"\n'
        '        android:strokeLineCap="round"\n'
        '        android:strokeLineJoin="round"'
    )
    return (
        f'<?xml version="1.0" encoding="utf-8"?>\n{MARK}\n'
        '<vector xmlns:android="http://schemas.android.com/apk/res/android"\n'
        '    android:width="24dp"\n    android:height="24dp"\n'
        '    android:viewportWidth="24"\n    android:viewportHeight="24">\n'
        f'    <path\n        android:pathData="{data}"\n{paint} />\n</vector>\n'
    )


def catalog(extra):
    return json.dumps({**extra, "info": {"author": "xcode", "version": 1}}, indent=2) + "\n"


def outputs():
    """Every file to write, with its text."""
    files = {IOS / "Contents.json": catalog({}), IOS / "Icons/Contents.json": catalog({})}
    for name, data, filled in icons():
        files[MACOS / f"{name}.svg"] = svg(data, filled)
        folder = IOS / f"Icons/{name}.imageset"
        files[folder / f"{name}.svg"] = svg(data, filled)
        files[folder / "Contents.json"] = catalog({
            "images": [{"filename": f"{name}.svg", "idiom": "universal"}],
            "properties": {"preserves-vector-representation": True, "template-rendering-intent": "template"},
        })
        files[ANDROID / f"ic_{name.replace('-', '_')}.xml"] = vector(data, filled)
        files[LINUX / f"{name}.path"] = data + "\n"
        if name.startswith("agent-"):
            files[README / f"{name.removeprefix('agent-')}.svg"] = svg(data, filled, "#7D8590")
    return files


def present():
    """The files an earlier run may have written. Android's folder holds other drawables too."""
    yield from MACOS.glob("*")
    yield from (file for file in (IOS / "Icons").rglob("*") if file.is_file())
    yield from LINUX.glob("*.path")
    yield from README.glob("*.svg")
    yield from (file for file in ANDROID.glob("ic_*.xml") if MARK in file.read_text())


def main():
    files = outputs()
    differing = [f for f, text in files.items() if not f.exists() or f.read_text() != text]
    gone = [file for file in present() if file not in files and file.name != ".DS_Store"]
    if sys.argv[1:] == ["--check"]:
        for file in sorted(differing + gone):
            print(f"{file.relative_to(ROOT)}: {'not from this set' if file in gone else 'differs'}")
        if differing or gone:
            sys.exit("The apps' icons are not those of design/icons. Run: python3 design/icons/build.py")
        return
    if sys.argv[1:]:
        sys.exit(__doc__)
    for file in differing:
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(files[file])
    for file in gone:
        file.unlink()
        if file.parent.suffix == ".imageset" and not any(file.parent.iterdir()):
            file.parent.rmdir()
    print(f"{sum(1 for _ in icons())} icons: {len(differing)} files written, {len(gone)} removed")


if __name__ == "__main__":
    main()
