"""The Android app on an emulator, which begins and ends with the pictures and
keeps nothing."""
import os
import re
import subprocess
import time
import xml.etree.ElementTree as ElementTree
from pathlib import Path

from home import wait

REPO = Path(__file__).resolve().parents[2]
ANDROID = REPO / "android"
APP = "dev.miniphant.app"
PORT = 5584


def sdk():
    found = subprocess.run(["sh", "-euc", f'. "{ANDROID}/find-sdk.sh"; echo "${{ANDROID_HOME:-$(find_sdk emulator)}}"'],
                           capture_output=True, text=True)
    if found.returncode:
        raise SystemExit("no Android SDK with an emulator: install Android Studio, or set ANDROID_HOME")
    return Path(found.stdout.strip())


def build():
    """The app for the emulator, with what check.sh finds."""
    # An older one than the hub would offer its own update.
    version = re.search(r'^version = "(.*)"', (REPO / "Cargo.toml").read_text(), re.M)[1]
    subprocess.run([ANDROID / "build-rust.sh"], env={**os.environ, "MPH_ANDROID_ARM": "1"}, check=True)
    subprocess.run([ANDROID / "check.sh", "assembleApkDebug"], env={**os.environ, "MPH_VERSION": version}, check=True)
    return ANDROID / "app/build/outputs/apk/apk/debug/app-apk-debug.apk"


class Phone:
    def __init__(self, apk, log):
        self.sdk = sdk()
        self.adb = [str(self.sdk / "platform-tools/adb"), "-s", f"emulator-{PORT}"]
        device = os.environ.get("MPHANT_AVD") or self.first_device()
        self.log = open(log, "w")
        self.process = subprocess.Popen(
            [self.sdk / "emulator/emulator", "-avd", device, "-port", str(PORT), "-read-only", "-no-window",
             "-no-audio", "-no-boot-anim", "-no-snapshot", "-no-metrics"], stdin=subprocess.DEVNULL, stdout=self.log,
            stderr=self.log, start_new_session=True)
        wait(lambda: self.shell("getprop sys.boot_completed") == "1", "the emulator", 180)
        self.run("uninstall", APP)
        # Its package manager may take a moment more.
        wait(lambda: "Success" in self.run("install", "-r", str(apk)), "the app on the emulator", 120)
        self.dress()

    def dress(self):
        self.shell(f"pm grant {APP} android.permission.POST_NOTIFICATIONS")
        self.speak("en-US")
        self.shell("settings put global sysui_demo_allowed 1; settings put global hide_error_dialogs 1")
        # It would update its apps meanwhile, by gigabytes.
        self.shell("pm disable-user --user 0 com.android.vending")

    def speak(self, language):
        self.shell(f"cmd locale set-app-locales {APP} --locales {language}")
        time.sleep(2)

    def calm(self):
        """A calm row at the top: the time, a full battery, and no notifications."""
        for what in ("enter", "clock -e hhmm 0941", "battery -e level 100 -e plugged false",
                     "network -e wifi show -e level 4 -e fully true -e mobile hide"):
            self.shell(f"am broadcast -a com.android.systemui.demo -e command {what}")
        self.shell("cmd statusbar send-disable-flag notification-icons")

    def first_device(self):
        listed = subprocess.run([self.sdk / "emulator/emulator", "-list-avds"], capture_output=True, text=True).stdout
        names = [line for line in listed.splitlines() if re.fullmatch(r"[\w.-]+", line)]
        if not names:
            raise SystemExit("no virtual phone: make one in Android Studio's Device Manager")
        return names[0]

    def run(self, *arguments, check=False):
        done = subprocess.run([*self.adb, *arguments], capture_output=True, text=True, timeout=120)
        if check and done.returncode:
            raise SystemExit(f"adb {' '.join(arguments)}: {done.stdout}{done.stderr}")
        return done.stdout.strip()

    def shell(self, line):
        return self.run("shell", line)

    def theme(self, name):
        self.shell(f"cmd uimode night {'yes' if name == 'dark' else 'no'}")
        time.sleep(2)

    def open(self, link=None):
        self.shell(f"am start -W -a android.intent.action.VIEW -d '{link}' {APP}" if link
                   else f"am start -W -n {APP}/.MainActivity")

    def reach(self, port):
        """What answers at a port here answers at the same one of the phone."""
        self.run("reverse", f"tcp:{port}", f"tcp:{port}", check=True)

    def nodes(self):
        """What is on the screen: each text or description, and its middle."""
        self.shell("uiautomator dump /sdcard/screen.xml")
        read = self.run("exec-out", "cat", "/sdcard/screen.xml")
        try:
            tree = ElementTree.fromstring(read)
        except ElementTree.ParseError:
            return []
        found = []
        for node in tree.iter("node"):
            left, top, right, bottom = map(int, re.findall(r"-?\d+", node.get("bounds")))
            for text in {node.get("text"), node.get("content-desc")} - {"", None}:
                found.append((text, ((left + right) // 2, (top + bottom) // 2), node.get("class")))
        return found

    def find(self, text):
        """Where this is written, or a text with it."""
        nodes = self.nodes()
        for is_it in (lambda seen: seen == text, lambda seen: text in seen):
            for seen, place, _ in nodes:
                if is_it(seen):
                    return place
        return None

    def until(self, text):
        self.wait(lambda: self.find(text), text)

    def wait(self, until, what):
        # Right after it began it takes its time.
        try:
            wait(until, f"on the phone: {what}", 120)
        except SystemExit as late:
            raise SystemExit(f"{late}; there is {[text for text, *_ in self.nodes()]}") from None

    def tap(self, text, to):
        """Taps what says this, again where the page moved meanwhile, until it led to another."""
        def led():
            place = self.find(text)
            if place:
                self.shell(f"input tap {place[0]} {place[1]}")
                time.sleep(2)
            return self.find(to)

        self.wait(led, f"from {text} to {to}")

    def join(self, link, machine):
        """Opens a link and takes it. Android may lose the first one, while it is still at its own start,
        and on a busy computer ask whether to wait for a part of itself."""
        def joined():
            if self.find("isn't responding"):
                x, y = self.find("Wait")
                self.shell(f"input tap {x} {y}")
            if not self.find("Connect"):
                self.open(link)
            return self.find("Connect")

        self.wait(joined, f"the link of {machine}")
        self.tap("Connect", to=f"Connected to {machine}")

    def write(self, field, text):
        x, y = self.find(field)
        self.shell(f"input tap {x} {y}")
        time.sleep(1)
        self.shell(f"input text {text}")

    def back(self):
        self.shell("input keyevent BACK")
        time.sleep(1)

    def shot(self, file, theme):
        """Takes a picture, and says whether the phone looked as it should."""
        self.calm()
        time.sleep(1)
        with open(file, "wb") as out:
            subprocess.run([*self.adb, "exec-out", "screencap", "-p"], stdout=out, check=True, timeout=60)
        # In the row at the top one reads the time and the signal, nothing is
        # between them, and only a battery that is charged has a colour.
        time_, between, signal, whole = (
            self.look(file, part) for part in ("120x64+0+0", "680x64+140+0", "60x64+870+0", "1080x64+0+0"))
        return ((whole["mean"] > 0.4) == (theme == "light") and time_["contrast"] > 0.6 and signal["contrast"] > 0.6
                and between["contrast"] < 0.3 and whole["colour"] < 0.004)

    @staticmethod
    def look(file, part):
        said = subprocess.run(
            ["magick", file, "-alpha", "off", "-crop", part, "+repage", "-format",
             "%[fx:mean] %[fx:maxima-minima] %[fx:abs(mean.r-mean.g)]", "info:"],
            capture_output=True, text=True, check=True).stdout
        return dict(zip(("mean", "contrast", "colour"), map(float, said.split())))

    def end(self):
        self.run("emu", "kill")
        try:
            self.process.wait(20)
        except subprocess.TimeoutExpired:
            self.process.kill()
