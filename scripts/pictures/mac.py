"""The Mac app, worked and photographed by macos/Sources/Miniphant/PictureStage.swift."""
import os
import plistlib
import shutil
import subprocess
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
MACOS = REPO / "macos"
ID = "dev.miniphant.pictures"


def build(into, programs):
    """The app with its driver in it, as a bundle of its own that opens no links.
    It is compiled apart from the one of `just mac-check`, which has none."""
    # What check.sh does before Swift compiles.
    subprocess.run(["sh", "-euc", f'here="{MACOS}"; . "$here/core.sh"; fetch_ghostty; generate_core'], check=True)
    swift = ["swift", "build", "--scratch-path", into / "swift", "--product", "Miniphant", "-Xlinker", "-w"]
    with_driver = {**os.environ, "MPHANT_PICTURES": "1"}
    subprocess.run(swift, cwd=MACOS, env=with_driver, check=True)
    built = subprocess.run([*swift, "--show-bin-path"], cwd=MACOS, env=with_driver, check=True, capture_output=True,
                           text=True).stdout.strip()
    app = into / "Miniphant.app"
    contents = app / "Contents"
    shutil.rmtree(app, ignore_errors=True)
    for folder in ("MacOS", "Helpers", "Resources/ghostty"):
        (contents / folder).mkdir(parents=True)
    shutil.copy(f"{built}/Miniphant", contents / "MacOS")
    for name in ("mphd", "mph"):
        shutil.copy(programs / name, contents / "Helpers")
    about = plistlib.loads((MACOS / "Resources/Info.plist").read_bytes())
    # Else macOS would have this one open the user's links.
    del about["CFBundleURLTypes"]
    about |= {"CFBundleIdentifier": ID, "LSUIElement": True}
    (contents / "Info.plist").write_bytes(plistlib.dumps(about))
    for name in ("icons", "en.lproj", "ja.lproj"):
        shutil.copytree(MACOS / "Resources" / name, contents / "Resources" / name)
    ghostty = MACOS / "vendor/Resources/ghostty"
    shutil.copytree(ghostty / "terminfo", contents / "Resources/terminfo")
    shutil.copytree(ghostty / "themes", contents / "Resources/ghostty/themes")
    subprocess.run(["codesign", "--force", "--deep", "--sign", "-", app], check=True, capture_output=True)
    return app


class App:
    """The app of the first computer, in its home folder."""

    def __init__(self, app, computer, language):
        config = computer.home / ".config"
        config.mkdir()
        self.forget()
        env = {**computer.env, "CFFIXED_USER_HOME": str(computer.home), "XDG_CONFIG_HOME": str(config)}
        # Its settings for this run: nothing is looked for, and nobody is told anything.
        settings = ["-updateCheck", "NO", "-notifications", "NO", "-appLanguage", language]
        self.log = open(computer.home / "app.log", "w")
        self.process = subprocess.Popen([app / "Contents/MacOS/Miniphant", *settings], env=env, cwd=computer.home,
                                        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=self.log,
                                        encoding="utf-8")

    def __call__(self, *steps):
        for step in steps:
            self.process.stdin.write(step + "\n")
            self.process.stdin.flush()
            said = []
            while not said or said[-1] != "ok":
                line = self.process.stdout.readline()
                if not line:
                    raise SystemExit(f"the Mac app ended at: {step}")
                said.append(line.rstrip("\n"))
                if said[-1].startswith(("never: ", "no ", "a display ")):
                    raise SystemExit(f"{step}: {said[-1]}")
        return "\n".join(said[:-1])

    @staticmethod
    def forget():
        subprocess.run(["defaults", "delete", ID], capture_output=True)

    def end(self):
        self.process.stdin.close()
        try:
            self.process.wait(10)
        except subprocess.TimeoutExpired:
            self.process.kill()
        self.forget()
