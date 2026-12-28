#!/usr/bin/env python3
"""Takes the pictures of docs/images: `just pictures`, or `just pictures mac`
and `just pictures phone` for some of them; the Mac's in English and Japanese.
`just pictures store` takes those of the listing on Google Play instead, in both
its languages, from the files of the release in dist/<version>, and builds nothing.

The Mac app and the Android app take them themselves, from hubs of their own
with stand-ins for the agents, which play story.py. Nothing of the user's is
read or written, no window comes up, and all of it is gone again afterwards.
"""
import importlib
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

import home
import mac
import phone
import store
import story

REPO = Path(__file__).resolve().parents[2]
IMAGES = REPO / "docs/images"
THEMES = ("light", "dark")
# At most this many bytes a picture: they are all in a README.
MOST = 150_000
# More than twice the 900 a README is wide.
WIDEST = 2000

# What the Mac's pictures are called in each language: the Japanese page has no
# picture of a question.
MAC = {
    "en": {name: name for name in ("split", "conversation", "commands", "connect", "question", "popup")},
    "ja": {name: f"{name}-ja" for name in ("split", "conversation", "commands", "connect", "popup")},
}


def needs(*tools):
    missing = [tool for tool in tools if not shutil.which(tool)]
    if missing:
        raise SystemExit(f"just pictures needs {', '.join(missing)}: brew install imagemagick, for magick")


def programs(work):
    """The hub and the command line, as they are now."""
    subprocess.run(["cargo", "build", "--locked", "-p", "mphantd", "-p", "mphant"], cwd=REPO, check=True)
    target = os.environ.get("CARGO_TARGET_DIR", REPO / "target")
    (work / "bin").mkdir()
    for name in ("mphd", "mph"):
        shutil.copy(Path(target) / "debug" / name, work / "bin")
    return work / "bin"


def released(work):
    """The hub, the command line and the Android app of the release."""
    version = re.search(r'^version = "(.*)"', (REPO / "Cargo.toml").read_text(), re.M)[1]
    files = REPO / "dist" / version
    hub, apk = files / f"miniphant-hub-{version}-macos-arm64.tar.gz", files / f"Miniphant-{version}.apk"
    if not (hub.exists() and apk.exists()):
        raise SystemExit(f"no release in {files}: gh release download v{version} --dir dist/{version}")
    (work / "bin").mkdir()
    subprocess.run(["tar", "-xzf", hub, "-C", work / "bin", "--strip-components", "1"], check=True)
    return work / "bin", apk


# The colour of the hairline around a picture, and how much of it.
LINE = {"light": ("black", "0.16"), "dark": ("white", "0.2")}


def finish(taken, name, theme, corners=None):
    """Lays a hairline around a picture, as it lies on a page of its own colour, and keeps it.
    Without a theme it stays as it is."""
    rounded = [] if corners is None else [
        "(", "+clone", "-alpha", "transparent", "-fill", "white", "-draw",
        f"roundrectangle 0,0 %[fx:w-1],%[fx:h-1] {corners},{corners}", ")", "-compose", "DstIn", "-composite",
        "-compose", "Over"]
    color, share = LINE.get(theme, ("none", "0"))
    # A phone is shown smaller, so its line is wider.
    edge = [] if theme is None else [
        "(", "+clone", "-alpha", "extract", "-bordercolor", "black", "-border", "8", "-morphology", "EdgeIn",
        f"Disk:{2.5 if corners is None else 4.5}", "-shave", "8x8", "-background", color, "-alpha", "shape",
        "-channel", "A", "-evaluate", "multiply", share, "+channel", ")", "-composite"]
    framed = taken.with_name(f"{name}-framed.png")
    subprocess.run(["magick", taken, "-resize", f"{WIDEST}>", *rounded, *edge, "-strip", framed], check=True)
    file = IMAGES / f"{name}.webp"
    for quality in (90, 84, 78, 70, 60):
        subprocess.run(["magick", framed, "-quality", str(quality), "-define", "webp:method=6", file], check=True)
        if file.stat().st_size <= MOST:
            break
    print(f"{file.relative_to(REPO)}: {file.stat().st_size // 1000} KB, quality {quality}")


def tell(language):
    """Has the story told in this language from now on, and gives the titles of its sessions."""
    os.environ["MPHANT_STORY"] = language
    importlib.reload(story)
    return [story.TURNS[told].title for told in (story.SOLD_TWICE, story.POOL, story.PREVIEWS)]


def take_mac(work, theme, app, computers, titles, names):
    """The windows of the Mac app in one theme, each kept under its name."""
    sold, pool, previews = titles
    here, there = computers
    here.mph("prompt", "4", story.RUNS)
    taken = work / f"taken-{theme}"
    taken.mkdir(exist_ok=True)

    app(f"set appearance.theme {theme}", "size 1180 760", "login " + here.login("Mac"), "link " + there.invitation())
    # Two windows with the changes; the first goes back to the conversation,
    # and the second is split for the shell.
    app(f"open {sold}", "until composer: Optional", "run diff.show", "wait 1000", "run window.vsplit",
        "run window.left", "run window.quit", "run window.right", "run window.split", "divide 1 0.57", "wait 500",
        "open bookings", "wait 1000", "run window.left", "steps", "run window.down", "key esc",
        f"write {story.DRAFT}", "wait 1500", f"shot {taken}/split.png")

    app("run insert.clear", "run window.only", "size 1140 740", f"open {pool}", "wait 1000", "key esc", "steps k6",
        "wait 1500", f"shot {taken}/conversation.png", "size 1100 720")
    app(f"open {sold}", "wait 1000", "run device.add", "until DeskInviteState.waiting", f"code {story.CODE}",
        "wait 1500", f"shot {taken}/connect.png", "code", "key esc", "wait 500")
    app("key esc", "write /m", "until /migrate", "wait 1500", f"shot {taken}/commands.png",
        "run insert.clear")
    app(f"open {previews}", "until question: Optional", "wait 1500", f"shot {taken}/question.png")
    app(f"open {sold}", "wait 1000", "key esc", "write /model", "send", "until popup: Optional", "wait 1500",
        f"shot {taken}/popup.png")
    for name, kept in names.items():
        finish(taken / f"{name}.png", f"{kept}-{theme}", theme)


def take_phone(work, device, computers):
    """The pages of the Android app, each in both themes."""
    device.theme("light")
    for one in computers:
        link = one.invitation()
        device.reach(one.door)
        device.join(link, one.name)
        device.tap("Show sessions", to="Search")

    def take(page, opened=lambda: None):
        for theme, other in (THEMES, THEMES[::-1]):
            taken = work / f"taken-{theme}"
            taken.mkdir(exist_ok=True)

            def shot():
                # The row at the top takes its colours when the theme changes.
                device.theme(other)
                device.theme(theme)
                opened()
                return device.shot(taken / f"phone-{page}.png", theme)

            device.wait(shot, f"{page} in the {theme} theme")

    device.until("Run this command?")
    take("sessions")
    device.tap(story.TURNS[story.SOLD_TWICE].title, to="6 steps")
    device.tap("6 steps", to="See the new test fail")
    take("session")
    device.tap("Actions for bookings", to="Execution")
    device.tap("Execution", to="Edited")

    def step():
        """What went into a step, and what came out: a sheet, which goes with another theme."""
        device.tap("See the new test fail", to="AssertionError")

    take("execution", step)
    device.tap("Close", to="Edited")
    device.tap("Back", to="Machines")
    device.tap("Machines", to="Usage")
    device.tap("Add a machine", to="Connect over SSH")
    device.tap("Connect over SSH", to="Host")
    device.write("Host", "build.example.net")
    device.write("User", "ada")
    device.back()
    take("ssh")
    for theme in THEMES:
        for page in ("sessions", "session", "execution", "ssh"):
            finish(work / f"taken-{theme}/phone-{page}.png", f"phone-{page}-{theme}", theme, corners=72)


def take_store(work, device, computers, language):
    """The pages of the Android app for Google Play. The way there is in English."""
    device.theme("light")
    for one in computers:
        link = one.invitation()
        device.reach(one.door)
        device.join(link, one.name)
        device.tap("Show sessions", to="Search")

    def take(page, sheet=None):
        taken = work / f"{language}-{page}.png"
        # A sheet goes with another language.
        device.speak(language)
        if sheet:
            sheet()
        device.wait(lambda: device.shot(taken, "light"), f"{page} in {language}")
        if sheet:
            device.back()
        device.speak("en-US")
        store.page(language, page, taken)
        if language == "ja-JP" and page != "new":
            # For the Japanese landing page.
            finish(taken, f"phone-{page}-ja", "light", corners=72)
        return taken

    sold = story.TURNS[story.SOLD_TWICE].title
    device.until("Run this command?")
    asking = take("sessions")
    device.tap(sold, to="6 steps")
    take("session")
    device.tap("Actions for bookings", to="Execution")
    device.tap("Execution", to="Edited")
    take("execution", lambda: device.tap(story.said("See the new test fail"), to="AssertionError"))
    device.tap("Back", to="6 steps")
    device.tap("Actions for bookings", to="Changes")
    device.tap("Changes", to="seats.ts")
    take("changes")
    device.tap("Back", to="6 steps")
    device.tap("Back", to="New session")
    device.tap("New session", to="Agent")
    take("new")
    store.graphic(language, asking)
    store.icon(language)


def together(work, theme):
    """The Mac app with the phone before it, from the pictures of each."""
    both = work / f"both-{theme}.png"
    rim = {"light": "#1d1d20", "dark": "#3a3a40"}[theme]
    subprocess.run(
        ["magick", "-size", "2160x1400", "xc:none", IMAGES / f"split-{theme}.webp", "-composite",
         "(", IMAGES / f"phone-sessions-{theme}.webp", "-resize", "510x",
         "(", "-size", "530x1153", "xc:none", "-fill", rim, "-draw", "roundrectangle 0,0 529,1152 43,43", ")",
         "+swap", "-gravity", "center", "-composite",
         "(", "+clone", "-background", "black", "-shadow", "45x28+0+16", ")", "+swap", "-background", "none",
         "-layers", "merge", "+repage", ")",
         "-gravity", "southeast", "-geometry", "-20-20", "-composite", both], check=True)
    finish(both, f"both-{theme}", None)


def main(parts):
    needs("magick", "cargo", "git")
    parts = parts or ["mac", "phone"]
    # Short: the path of a socket has to fit into it.
    work = Path(tempfile.mkdtemp(prefix="mphant-pictures-", dir="/tmp"))
    try:
        if parts == ["store"]:
            bin_, apk = released(work)
            for language in store.LINES:
                tell(language[:2])
                # One for each: an emulator takes gigabytes of the disk while it runs.
                device = phone.Phone(apk, work / "emulator.log")
                try:
                    with home.computers(work / "home", bin_) as computers:
                        take_store(work, device, computers, language)
                finally:
                    device.end()
            return
        bin_ = programs(work)
        if "phone" in parts:
            device = phone.Phone(phone.build(), work / "emulator.log")
            try:
                with home.computers(work / "home", bin_) as computers:
                    take_phone(work, device, computers)
            finally:
                device.end()
        if "mac" in parts:
            built = mac.build(work, bin_)
            for language, names in MAC.items():
                titles = tell(language)
                for theme in THEMES:
                    with home.computers(work / "home", bin_) as computers:
                        app = mac.App(built, computers[0], language)
                        try:
                            take_mac(work, theme, app, computers, titles, names)
                        finally:
                            app.end()
        for theme in THEMES:
            together(work, theme)
    finally:
        shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    if set(sys.argv[1:]) - {"mac", "phone"} and sys.argv[1:] != ["store"]:
        raise SystemExit(__doc__)
    main(sys.argv[1:])
