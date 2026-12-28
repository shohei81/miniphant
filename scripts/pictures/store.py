"""The pictures of the listing on Google Play (fastlane/metadata/android), made
from what the Android app of a release shows: pages of the phone under a line
of what they are for, the graphic at the top, and the icon."""
import subprocess
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
LISTINGS = REPO / "fastlane/metadata/android"

# The accent of docs/visual-design.md, and a light ground of it.
ACCENT, GROUND, INK = "#3663c3", "#dfe8fb", "#0f1115"
# Google recommends listings whose pictures are 9:16. The phone's own pixels fit
# in with room for the line, which may have a fifth of the height.
WIDTH, HEIGHT, HEAD = 1620, 2880, 430
FONTS = {
    "en-US": "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
    "ja-JP": "/System/Library/Fonts/ヒラギノ角ゴシック W7.ttc",
}

LINES = {
    "en-US": {
        "sessions": "Your agent asks.\nYou answer on your phone.",
        "session": "Read what it did,\nand tell it what comes next",
        "execution": "Every command it ran,\nwith the output",
        "changes": "Every line it changed",
        "new": "Start an agent\nin any folder",
        "graphic": "Your agent asks.\nYou answer\non your phone.",
    },
    "ja-JP": {
        "sessions": "エージェントの質問に\nスマートフォンで答える",
        "session": "作業の結果を読んで\n次の指示を出す",
        "execution": "実行したコマンドと\nその出力を確認",
        "changes": "変更したコードを\n1行ずつ確認",
        "new": "フォルダを選んで\nエージェントを開始",
        "graphic": "エージェントの質問に\nスマートフォンで\n答える",
    },
}
# Where the question is on the first page: left, top, right, bottom.
CARD = (40, 558, 1040, 1440)
PAGES = ("sessions", "session", "execution", "changes", "new")


def magick(*arguments):
    subprocess.run(["magick", *map(str, arguments)], check=True)


def rounded(corner):
    return ["(", "+clone", "-alpha", "transparent", "-fill", "white", "-draw",
            f"roundrectangle 0,0 %[fx:w-1],%[fx:h-1] {corner},{corner}", ")", "-compose", "DstIn", "-composite",
            "-compose", "Over"]


def page(language, name, taken):
    """A page of the phone under its line."""
    folder = LISTINGS / language / "images/phoneScreenshots"
    folder.mkdir(parents=True, exist_ok=True)
    magick("-size", f"{WIDTH}x{HEIGHT}", f"xc:{GROUND}",
           "(", "-size", f"{WIDTH - 160}x{HEAD - 90}", "-background", "none", "-fill", INK, "-font", FONTS[language],
           "-pointsize", "104", "-interline-spacing", "10", "-gravity", "center",
           f"caption:{LINES[language][name]}", ")", "-gravity", "north", "-geometry", "+0+45", "-composite",
           "(", taken, "-alpha", "set", *rounded(72), ")", "-gravity", "north", "-geometry", f"+0+{HEAD}", "-composite",
           "-alpha", "remove", "-alpha", "off", "-strip", "-define", "png:color-type=2", "-depth", "8",
           folder / f"{PAGES.index(name) + 1}_{name}.png")


def graphic(language, taken):
    """The picture at the top of the listing: the line, and the question as the app shows it."""
    left, top, right, bottom = CARD
    magick("-size", "1024x500", f"xc:{ACCENT}",
           "(", "-size", "430x360", "-background", "none", "-fill", "white", "-font", FONTS[language],
           "-pointsize", "52" if language == "en-US" else "42", "-interline-spacing", "8", "-gravity", "west",
           f"caption:{LINES[language]['graphic']}", ")", "-gravity", "west", "-geometry", "+72+0", "-composite",
           "(", taken, "-alpha", "set", "-gravity", "northwest", "-crop", f"{right - left}x{bottom - top}+{left}+{top}", "+repage", *rounded(48),
           "-resize", "440x400", ")", "-gravity", "east", "-geometry", "+64+0", "-composite",
           "-alpha", "remove", "-alpha", "off", "-strip", "-define", "png:color-type=2", "-depth", "8",
           LISTINGS / language / "images/featureGraphic.png")


def icon(language):
    """The whole square: Google Play rounds its corners itself."""
    magick(REPO / "design/icon/source.png", "-resize", "512x512", "-alpha", "set", "-strip", "-define",
           "png:color-type=6", "-depth", "8", LISTINGS / language / "images/icon.png")
