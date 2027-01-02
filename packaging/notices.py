#!/usr/bin/env python3
"""Prints whose crates are in what we ship, and under what terms:

    packaging/notices.py hub <os>-<arch>     mphd and mph
    packaging/notices.py mac                 the Mac app, with both in it
    packaging/notices.py linux <arch>        the Linux app

For THIRD_PARTY_NOTICES.txt in the hub archives (packaging/pack-hub.sh), the Mac
app (macos/build-app.sh) and the Flatpaks. Asks cargo for the crates and takes
the terms from their own files, so nothing has to be kept up by hand. Fails when
a crate says nothing of its terms that can be passed on. What is no crate, such
as the icons, the apps have in a file of their own.
"""

import json
import pathlib
import re
import subprocess
import sys

MAC = "aarch64-apple-darwin"
LINUX = {
    "x86_64": "x86_64-unknown-linux-gnu",
    "arm64": "aarch64-unknown-linux-gnu",
    "aarch64": "aarch64-unknown-linux-gnu",
}
HUB = ["--package", "mphantd", "--package", "mphant"]
# As scripts/client-bindings.sh builds it.
MAC_CORE = ["--package", "mphant-ffi", "--no-default-features", "--features", "desktop"]
LINUX_APP = ["--manifest-path", "linux/Cargo.toml"]
TERMS = re.compile(r"(licen[cs]e|copying|copyright|notice|unlicense)", re.I)
LINE = "=" * 72
# Crates that come without the text of their terms: who holds the copyright, as
# https://github.com/madsmtm/objc2/blob/main/LICENSE-MIT.txt,
# https://github.com/erweixin/RaTeX/blob/main/LICENSE and
# https://gitlab.gnome.org/World/Rust/webkit6-rs/-/blob/main/LICENSE have it.
MIT = {
    **dict.fromkeys(["block2", "objc2", "objc2-encode"], "Copyright 2026 Mads Marquart"),
    **dict.fromkeys(
        ["ratex-font", "ratex-katex-fonts", "ratex-layout", "ratex-lexer", "ratex-parser", "ratex-types"],
        "Copyright (c) erweixin",
    ),
    **dict.fromkeys(
        ["javascriptcore6", "javascriptcore6-sys", "webkit6", "webkit6-sys"],
        "Copyright (c) 2023 World / Rust",
    ),
}
MIT_TEXT = """The MIT License

{}

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""
# Asks that whoever gets the program is told where the source is.
MPL_TEXT = """Under the Mozilla Public License 2.0, https://mozilla.org/MPL/2.0/. The source is
at the address above and, as used here, at https://crates.io."""
root = pathlib.Path(__file__).resolve().parent.parent


def cargo(*arguments):
    command = ["cargo", *arguments, "--locked"]
    return subprocess.run(command, cwd=root, check=True, stdout=subprocess.PIPE, text=True).stdout


def crates(triple, builds):
    """The packages in what the builds make; what only runs while building is
    left out. Each build is asked for alone, as together they would have each
    other's features."""
    used = set()
    for build in builds:
        tree = cargo(
            "tree", *build, "--target", triple,
            "--edges", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}",
        )
        used |= {tuple(line.split()[:2]) for line in tree.splitlines() if line}
    workspace = LINUX_APP if LINUX_APP in builds else []
    metadata = cargo("metadata", *workspace, "--format-version", "1", "--filter-platform", triple)
    packages = json.loads(metadata)["packages"]
    found = [p for p in packages if p["source"] and (p["name"], "v" + p["version"]) in used]
    return sorted(found, key=lambda p: (p["name"], p["version"]))


def is_apache(text):
    return "Apache License" in text and "TERMS AND CONDITIONS FOR USE, REPRODUCTION" in text


def terms(package):
    """Whether the crate comes under the Apache License, and the other texts
    that go along with it."""
    folder = pathlib.Path(package["manifest_path"]).parent
    expression = (package["license"] or "").replace("/", " OR ")
    apache = "Apache-2.0" in re.split(r" OR ", expression)
    texts = []
    for file in sorted(folder.iterdir()):
        if not file.is_file() or not TERMS.match(file.name) or file.suffix in {".rs", ".html"}:
            continue
        text = file.read_text(encoding="utf-8", errors="replace").strip()
        # Of several to choose from the Apache License is the one taken. What
        # is neither that nor the other choice is about parts of the crate.
        other_choice = re.search(r"[-_.](mit|zlib|0bsd|isc|boost|bsl)", file.name, re.I)
        if apache and (other_choice or re.fullmatch(r"(un)?licen[cs]e(\.\w+)?|copying", file.name, re.I)):
            continue
        if text and not (is_apache(text) and len(text) < 13_000):
            texts.append(text)
        elif is_apache(text):
            apache = True
    if not apache and not texts and package["license"] == "MIT" and package["name"] in MIT:
        texts.append(MIT_TEXT.format(MIT[package["name"]]))
    if package["license"] == "MPL-2.0":
        texts = [MPL_TEXT]
    return apache, texts


def shipped(arguments):
    """What it is called, the platform, and the builds it is made of."""
    hubs = {"macos-arm64": MAC, "linux-x86_64": LINUX["x86_64"], "linux-arm64": LINUX["arm64"]}
    if len(arguments) == 2 and arguments[0] == "hub" and arguments[1] in hubs:
        return "mphd and mph include", hubs[arguments[1]], [HUB]
    if arguments == ["mac"]:
        return "Miniphant, mphd and mph include", MAC, [HUB, MAC_CORE]
    if len(arguments) == 2 and arguments[0] == "linux" and arguments[1] in LINUX:
        return "Miniphant includes", LINUX[arguments[1]], [LINUX_APP]
    sys.exit(f"usage: packaging/notices.py hub {' | '.join(hubs)}\n"
             f"       packaging/notices.py mac\n"
             f"       packaging/notices.py linux {' | '.join(LINUX)}")


def main():
    what, triple, builds = shipped(sys.argv[1:])
    under_apache, others, silent = [], {}, []
    for package in crates(triple, builds):
        name = f"{package['name']} {package['version']}"
        where = package["repository"] or f"https://crates.io/crates/{package['name']}"
        apache, texts = terms(package)
        if apache:
            under_apache.append(f"{name} ({where})")
        for text in texts:
            key = " ".join(text.split())
            others.setdefault(key, (text, []))[1].append(f"{name} ({where})")
        if not apache and not texts:
            silent.append(f"{name}: {package['license']}")
    if silent:
        sys.exit("notices.py: no terms to pass on in\n  " + "\n  ".join(silent))
    print(f"{what} the following crates.")
    for text, names in others.values():
        print(f"\n{LINE}\n\n" + "\n".join(names) + f"\n\n{text}")
    print(f"\n{LINE}\n\nUnder the Apache License 2.0, which is in the file LICENSE beside this one:\n")
    print("\n".join(under_apache))


main()
