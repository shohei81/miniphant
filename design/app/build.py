#!/usr/bin/env python3
"""Assembles the mockups into one page.

    python3 design/app/build.py [--ja] > all.html
    node design/app/shots.mjs all.html <folder> [part of a name, another]

The page takes its theme from the address, `#light`, `#dark` or `#tokyo`, or
from the keys 1, 2, 3; `shots.mjs` takes a picture of every frame in each.

`mac/*.html` and `phone/*.html` hold the content of one screen each, and every
phone screen is drawn twice, as an iPhone and as an Android phone. In them

    {{name}} {{name:20}}          an icon of design/icons, 16 unless a size is given
    {{@claude}} {{@claude:20}}    the mark of an agent
    {{part:name}} {{part:name:x}} the file parts/name.html; `{{on:x}}` in it is ` on` where x was given
    {{diff:name}} {{diff:name:3-4}}  diffs/name.diff with line numbers, those lines selected
    {{ios:a|b}}                   a on the iPhone, b on Android
    ␣                             the open box that stands for the leader

With `--ja` the words are those of the right column in `words.md`, which the
apps take theirs from; what a screen of `TRANSLATED` says and the file has not
is named.

The colours are made here from three terminal themes by the rules of
docs/visual-design.md, as `crates/mphant-desk/src/palette.rs` makes them.
"""
import html
import pathlib
import re
import sys

HERE = pathlib.Path(__file__).resolve().parent
ICONS = HERE.parent / "icons"

MAC = (
    "chat chat-files chat-marked compose compose-files approval question split modes hints keys sidebar-right sidebar-hidden sidebar-hidden-right see-white see-black files changes picker new new-typed new-agent new-model new-effort popup execution empty welcome welcome-agents welcome-sign-in settings settings-file-wrong settings-agents settings-appearance settings-colours settings-keys settings-notifications settings-devices settings-devices-add settings-device settings-relay settings-permissions settings-about "
    ""
    "connect-sidebar connect-phone connect-phone-asks connect-phone-done connect-phone-old "
    "connect-add connect-reaching connect-number connect-confirm connect-confirm-both connect-terminal connect-install connect-asks"
).split()
PHONE = (
    "sessions machines machine connect-add connect-scan connect-old connect-done connect-asks add-ssh ssh-trust ssh-no-hub new-session new-session-agent new-session-model new-session-models "
    "chat chat-files compose-files menu plus commands approval question other dialog execution step terminal "
    "settings settings-appearance settings-appearance-theme settings-colours settings-agents settings-prompts settings-conversation settings-terminal settings-keys "
    "settings-notifications settings-security settings-ssh settings-about"
).split()

TRANSLATED = re.compile(r"mac/(connect-|settings|welcome|new)|phone/(connect-|new-session|machine$)")

# What stands in the screens in every language: names, versions, paths, addresses, keys and what a program prints.
NAMES = re.compile(
    r"Codex|Grok|Shell|zsh|esc|ChatGPT|Claude Max|High|Medium|Extra high|(Opus|Sonnet|Haiku) .*|For .*|Quickest answers|JetBrains Mono|office"
    r"|Tokyo Night|Catppuccin|Gruvbox|Rosé Pine|Everforest|Solarized|Kanagawa|Nord|Dracula"
    r"|miniphant-site|gemini-tools|administration|phant-site|-tools|stration|kitchen-mini|gpu-0\d|nas|studio, build-01"
    r"|.*(~|://|@|\.mp3|github\.com|curl |\$ |\d\.\d|(Mac|iP)[a-z]+).*|To sign in, .*|and enter this code:|Waiting for you to sign in…"
)

# The table of words.md a screen has its words from, by how its name begins.
SECTIONS = {"connect-phone": "Sheet", "connect-asks": "Card", "settings": "Settings", "welcome": "First start", "machine": "Phones"}

# Background, foreground, then red, green, blue, magenta (1, 2, 4, 5) and bright yellow (11).
THEMES = {
    "light": ("ffffff", "0f1115", "dc2626", "15803d", "3d70de", "9333c7", "d97706"),
    "dark": ("151517", "f5f7fa", "f25a5a", "4ed17e", "7aaaff", "c99bf5", "f7ad31"),
    "tokyo": ("1a1b26", "c0caf5", "f7768e", "9ece6a", "7aa2f7", "bb9af7", "e0af68"),
}


def channels(color):
    return [int(color[i : i + 2], 16) for i in (0, 2, 4)]


def mix(start, end, percent):
    pairs = zip(channels(start), channels(end))
    return "".join(f"{int(a + (b - a) * percent / 100 + 0.5):02x}" for a, b in pairs)


def contrast(a, b):
    def luminance(color):
        linear = [c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4 for c in (v / 255 for v in channels(color))]
        return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]

    high, low = sorted((luminance(a) + 0.05, luminance(b) + 0.05), reverse=True)
    return high / low


def readable(color, background, foreground, least=4.5):
    end = "000000" if contrast("000000", background) > contrast("ffffff", background) else "ffffff"
    for to in (foreground, end):
        for step in range(51):
            mixed = mix(color, to, step * 2)
            if contrast(mixed, background) >= least:
                return mixed
        color = to
    return end


def written_on(ground, background, foreground):
    for pair in ((background, foreground), ("000000", "ffffff")):
        best = max(pair, key=lambda c: contrast(c, ground))
        if contrast(best, ground) >= 4.5:
            break
    return best


def palette_over(theme, opacity):
    """The colours on a ground that is `opacity` percent opaque: what stands on it reads over white and over black."""
    colors = palette(*theme)
    grounds = [mix(behind, theme[0], opacity) for behind in ("ffffff", "000000")]

    def reads(color):
        return min(contrast(color, ground) for ground in grounds)

    end = max("000000", "ffffff", key=reads)
    for token, least in {"fg": 7, "fg2": 4.5, "fg3": 3, "accent": 4.5, "attention": 3, "danger": 4.5, "added": 4.5, "visual": 4.5}.items():
        steps = (mix(colors[token], end, step * 2) for step in range(51))
        colors[token] = next((color for color in steps if reads(color) >= least), end)
    colors["on-accent"] = written_on(colors["accent"], *theme[:2])
    return colors


def palette(background, foreground, red, green, blue, magenta, yellow):
    dark = contrast("ffffff", background) > contrast("000000", background)

    def text(color, least=4.5):
        return readable(color, background, foreground, least)

    def on(color):
        return written_on(color, background, foreground)

    def toward(color, light, night):
        return mix(background, color, night if dark else light)

    accent, danger, added, visual = text(blue), text(red), text(green), text(magenta)
    return {
        "bg": background,
        "fg": text(foreground),
        "fg2": text(toward(foreground, 65, 72)),
        "fg3": text(toward(foreground, 52, 52), 3),
        "raised": toward(foreground, 0, 4.5),
        "card": toward(foreground, 2.5, 2.5),
        "code": toward(foreground, 4.5, 7.5),
        "fill": toward(foreground, 5.5, 9),
        "pressed": toward(foreground, 10.5, 15),
        "line": toward(foreground, 11, 12),
        "bubble": toward(accent, 10, 16),
        "accent": accent,
        "on-accent": on(accent),
        "accent-soft": toward(accent, 17, 24),
        "mode-normal": accent,
        "mode-insert": added,
        "mode-visual": visual,
        "mode-program": yellow,
        "on-mode-normal": on(accent),
        "on-mode-insert": on(added),
        "on-mode-visual": on(visual),
        "on-mode-program": on(yellow),
        "attention": yellow,
        "danger": danger,
        "added": added,
        "visual": visual,
        "added-line": toward(added, 11, 16),
        "removed-line": toward(danger, 11, 16),
    }


def variables():
    rules = []
    for name, theme in THEMES.items():
        values = "".join(f"--{token}:#{color};" for token, color in palette(*theme).items())
        soft, scrim = (".16", ".25") if name == "light" else (".45", ".5")
        values += f"--shadow:0 10px 24px rgba(0,0,0,{soft});--scrim:rgba(0,0,0,{scrim});"
        rules.append(f"body.{name} .frame{{{values}}}")
        # A window of which 70 % is opaque, over a white one and over a black one.
        values = "".join(f"--{token}:#{color};" for token, color in palette_over(theme, 70).items())
        rules.append(f"body.{name} .is-see-white,body.{name} .is-see-black{{{values}}}")
        for behind, color in (("white", "ffffff"), ("black", "000000")):
            rules.append(f"body.{name} .is-see-{behind}{{background:#{mix(color, theme[0], 70)}}}")
    return "\n".join(rules)


def icon(name, size):
    file = ICONS / (f"agents/{name[1:]}.svg" if name.startswith("@") else f"{name}.svg")
    source = re.sub(r"\s*\n\s*", "", file.read_text())
    return source.replace('width="24" height="24" viewBox', f'width="{size}" height="{size}" viewBox', 1)


def diff(name):
    name, _, selected = name.partition(":")
    first, last = map(int, selected.split("-")) if selected else (0, 0)
    rows, old, new = [], 0, 0
    source = (HERE / "diffs" / f"{name}.diff").read_text()
    for number, line in enumerate(html.escape(source, quote=False).rstrip("\n").split("\n"), 1):
        if line.startswith("@@"):
            m = re.match(r"@@ -(\d+)(?:,\d+)? \+(\d+)", line)
            old, new = int(m.group(1)), int(m.group(2))
            cls, o, n, mark, text = "hunk", "", "", "", line
        else:
            kind, text = line[:1], line[1:]
            if kind == "-":
                cls, o, n, mark = "del", old, "", "−"
                old += 1
            elif kind == "+":
                cls, o, n, mark = "add", "", new, "+"
                new += 1
            else:
                cls, o, n, mark = "", old, new, ""
                old += 1
                new += 1
        if first <= number <= last:
            cls += " selected"
        rows.append(
            f'<div class="{cls}"><span class="o">{o}</span><span class="nn">{n}</span>'
            f'<span class="m">{mark}</span><span class="c">{text}</span></div>'
        )
    return f'<div class="diff">{"".join(rows)}</div>'


def expand(source, ios=True):
    """Fills in what stands in double braces."""

    def part(match):
        name, _, chosen = match.group(1).partition(":")
        text = (HERE / "parts" / f"{name}.html").read_text()
        return re.sub(r"\{\{on:([^}]+)\}\}", lambda m: " on" if m.group(1) == chosen else "", text)

    while "{{part:" in source:
        source = re.sub(r"\{\{part:([^}]+)\}\}", part, source)
    # Either side of a choice may be an icon.
    side = r"((?:\{\{[^}]*\}\}|[^|}])*)"
    source = re.sub(r"\{\{ios:" + side + r"\|" + side + r"\}\}", lambda m: m.group(1 if ios else 2), source)
    source = re.sub(r"\{\{diff:([^}]+)\}\}", lambda m: diff(m.group(1)), source)
    source = source.replace("␣", "{{key-space:12}}")
    return re.sub(r"\{\{(@?[a-z0-9-]+)(?::(\d+))?\}\}", lambda m: icon(m.group(1), m.group(2) or "16"), source)


def words(screen):
    """The rows of words.md as (pattern of the English, the Japanese). `{name}` stands for any words."""
    own = next((title for name, title in SECTIONS.items() if screen.startswith(name)), "Picker")
    found = []
    for section in (HERE / "words.md").read_text().split("\n## ")[1:]:
        for english, translation in re.findall(r"^\| (.+?) \| (.+?) \|$", section, re.M):
            pattern = re.escape(english).replace(r"\{n\}", r"(?P<n>[\d.,]+)")
            pattern = re.sub(r"\\\{(\w+)\\\}", r"(?P<\1>.+?)", pattern)
            length = len(re.sub(r"\{\w+\}", "", english))
            # What is said word for word comes first, then the sentence with the most words of
            # its own; of two the one in the screen's own table.
            rank = ("{" in english, -length, not section.startswith(own))
            found.append((rank, re.compile(pattern), translation))
    return [row[1:] for row in sorted(found, key=lambda row: row[0])]


def japanese(source, kind, name):
    # The window behind a sheet speaks for itself; only the screen's own words count.
    around = re.sub(r"\s+", " ", "".join(file.read_text() for file in (HERE / "parts").glob("*.html")))
    table = words(name)

    def text(match):
        said = html.unescape(re.sub(r"\s+", " ", match.group(1)).strip())
        for pattern, translation in table:
            if found := pattern.fullmatch(said):
                filled = {key: value.replace(" and ", "と") for key, value in found.groupdict().items()}
                return ">" + html.escape(translation.format(**filled), quote=False) + "<"
        if TRANSLATED.match(f"{kind}/{name}") and not NAMES.fullmatch(said) and said not in around and re.search(r"[a-z]{2} ?[a-z]", said):
            print(f"{name}: {said}", file=sys.stderr)
        return match.group(0)

    return re.sub(r">([^<>]*[A-Za-z][^<>]*)<", text, source)


def frame(kind, name, screen, ios=True):
    content = expand(screen.read_text(), ios)
    if JAPANESE:
        content = japanese(content, screen.parent.name, screen.stem)
    return f'<div class="frame {kind}" data-shot="{name}">{content}</div>'


def page():
    frames = [f'<div class="row">{frame("mac is-" + name, f"mac-{name}", HERE / f"mac/{name}.html")}</div>' for name in MAC]
    for name in PHONE:
        screen = HERE / f"phone/{name}.html"
        both = frame("phone iphone", f"iphone-{name}", screen) + frame("phone android", f"android-{name}", screen, ios=False)
        frames.append(f'<div class="row">{both}</div>')
    script = (
        "const names=['light','dark','tokyo'];"
        "function theme(){document.body.className=names.includes(location.hash.slice(1))?location.hash.slice(1):'light'}"
        "theme();addEventListener('hashchange',theme);"
        "addEventListener('keydown',e=>{if(names[e.key-1])location.hash=names[e.key-1]})"
    )
    css = (HERE / "styles.css").read_text()
    language = "ja" if JAPANESE else "en"
    return (
        f'<!doctype html><html lang="{language}"><head><meta charset="utf-8"><title>Miniphant mockups</title>'
        f"<style>{css}\n{variables()}</style></head><body>{''.join(frames)}<script>{script}</script></body></html>"
    )


JAPANESE = "--ja" in sys.argv

if __name__ == "__main__":
    print(page())
