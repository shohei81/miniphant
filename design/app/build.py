"""Assembles the mockups into one page: `python3 build.py > all.html`.

`{{name:size}}` in the sources becomes an inline icon, and `{{diff:name}}` the
unified diff in `diffs/name.diff` as a diff view with line numbers. Every frame is drawn
light; the Light / Dark buttons at the top of the page (or `#dark` in the
address, or the D key) switch all of them.
"""
import base64
import html
import pathlib
import re

PATHS = {
    "plus": '<path d="M12 5v14M5 12h14"/>',
    "search": '<circle cx="11" cy="11" r="7"/><path d="M20 20l-3.5-3.5"/>',
    "inbox": '<path d="M22 12h-6l-2 3h-4l-2-3H2"/><path d="M5.45 5.11L2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"/>',
    "phone": '<path d="M22 16.92v3a2 2 0 0 1-2.18 2 19.79 19.79 0 0 1-8.63-3.07 19.5 19.5 0 0 1-6-6 19.79 19.79 0 0 1-3.07-8.67A2 2 0 0 1 4.11 2h3a2 2 0 0 1 2 1.72 12.84 12.84 0 0 0 .7 2.81 2 2 0 0 1-.45 2.11L8.09 9.91a16 16 0 0 0 6 6l1.27-1.27a2 2 0 0 1 2.11-.45 12.84 12.84 0 0 0 2.81.7A2 2 0 0 1 22 16.92z"/>',
    "hangup": '<g transform="rotate(135 12 12)"><path d="M22 16.92v3a2 2 0 0 1-2.18 2 19.79 19.79 0 0 1-8.63-3.07 19.5 19.5 0 0 1-6-6 19.79 19.79 0 0 1-3.07-8.67A2 2 0 0 1 4.11 2h3a2 2 0 0 1 2 1.72 12.84 12.84 0 0 0 .7 2.81 2 2 0 0 1-.45 2.11L8.09 9.91a16 16 0 0 0 6 6l1.27-1.27a2 2 0 0 1 2.11-.45 12.84 12.84 0 0 0 2.81.7A2 2 0 0 1 22 16.92z"/></g>',
    "clock": '<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>',
    "more": '<circle cx="5" cy="12" r="1.4" fill="currentColor" stroke="none"/><circle cx="12" cy="12" r="1.4" fill="currentColor" stroke="none"/><circle cx="19" cy="12" r="1.4" fill="currentColor" stroke="none"/>',
    "up": '<path d="M12 19V5M5.5 11.5L12 5l6.5 6.5"/>',
    "mic": '<rect x="9" y="2" width="6" height="12" rx="3"/><path d="M5 10v1a7 7 0 0 0 14 0v-1M12 18v4"/>',
    "speaker": '<path d="M11 5L6 9H2v6h4l5 4V5z"/><path d="M15.5 8.5a5 5 0 0 1 0 7M18.5 5.5a9 9 0 0 1 0 13"/>',
    "terminal": '<path d="M4 17l6-5-6-5M12 19h8"/>',
    "check": '<path d="M5 12.5l4.5 4.5L19 7.5"/>',
    "back": '<path d="M15 5l-7 7 7 7"/>',
    "chevron": '<path d="M9 5l7 7-7 7"/>',
    "stop": '<rect x="6" y="6" width="12" height="12" rx="2.5" fill="currentColor" stroke="none"/>',
    "bubble": '<path d="M21 12a8 8 0 0 1-8 8H4l2.2-2.6A8 8 0 1 1 21 12z"/>',
    "sliders": '<path d="M4 6h9M17 6h3M4 12h3M11 12h9M4 18h11M19 18h1"/><circle cx="15" cy="6" r="2"/><circle cx="9" cy="12" r="2"/><circle cx="17" cy="18" r="2"/>',
    "wave": '<path d="M4 10v4M8 6v12M12 3v18M16 7v10M20 10v4"/>',
    "x": '<path d="M6 6l12 12M18 6L6 18"/>',
    "down": '<path d="M6 9l6 6 6-6"/>',
    "micoff": '<path d="M9 9v2a3 3 0 0 0 5.1 2.1M15 9.3V5a3 3 0 0 0-5.9-.7M5 10v1a7 7 0 0 0 11.5 5.4M19 10v1a7 7 0 0 1-.6 2.8M12 18v4M3 3l18 18"/>',
    "monitor": '<rect x="3" y="4" width="18" height="12" rx="2"/><path d="M8 20h8M12 16v4"/>',
    "sidebar": '<rect x="3" y="4" width="18" height="16" rx="3"/><path d="M9.5 4v16"/>',
    "panel": '<rect x="3" y="4" width="18" height="16" rx="3"/><path d="M14.5 4v16"/>',
    "copy": '<rect x="8.5" y="8.5" width="11.5" height="11.5" rx="2.5"/><path d="M15.5 8.5V6.5a2.5 2.5 0 0 0-2.5-2.5H6.5A2.5 2.5 0 0 0 4 6.5V13a2.5 2.5 0 0 0 2.5 2.5h2"/>',
    "expand": '<path d="M14 4h6v6M10 20H4v-6M20 4l-6 6M4 20l6-6"/>',
}

TOOLBAR = (
    '<div class="toolbar"><button class="light" onclick="theme(0)">Light</button>'
    '<button class="dark" onclick="theme(1)">Dark</button></div>'
    "<script>function theme(d){document.body.classList.toggle('dark',!!d);"
    "history.replaceState(null,'',d?'#dark':'#')}"
    "if(location.hash=='#dark')theme(1);"
    "addEventListener('keydown',e=>{if(e.key=='d')theme(!document.body.classList.contains('dark'))})</script>"
)


def diff(match):
    rows, old, new = [], 0, 0
    source = (here / "diffs" / f"{match.group(1)}.diff").read_text()
    for line in html.escape(source, quote=False).rstrip("\n").split("\n"):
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
        rows.append(
            f'<div class="{cls}"><span class="o">{o}</span><span class="nn">{n}</span>'
            f'<span class="m">{mark}</span><span class="c">{text}</span></div>'
        )
    return f'<div class="diff">{"".join(rows)}</div>'


def icon(match):
    name, size = match.group(1), match.group(2) or "16"
    return (
        f'<svg width="{size}" height="{size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" '
        f'stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">{PATHS[name]}</svg>'
    )


here = pathlib.Path(__file__).parent
app_icon = base64.b64encode((here.parent / "icon" / "rounded.png").read_bytes()).decode()
body = (here / "mac.html").read_text() + (here / "android.html").read_text()
body = re.sub(r"\{\{diff:([a-z0-9-]+)\}\}", diff, body)
body = re.sub(r"\{\{([a-z]+)(?::(\d+))?\}\}", icon, body)
body = body.replace("{{ICON}}", f"data:image/png;base64,{app_icon}")
css = (here / "styles.css").read_text()
print(f'<!doctype html><html><head><meta charset="utf-8"><style>{css}</style></head><body>{TOOLBAR}{body}</body></html>')
