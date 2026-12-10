"""Assembles the mockups into one page: `python3 build.py > all.html`."""
import base64
import pathlib

here = pathlib.Path(__file__).parent
icon = base64.b64encode((here.parent / "icon" / "rounded.png").read_bytes()).decode()
body = (here / "mac.html").read_text() + (here / "android.html").read_text()
body = body.replace("{{ICON}}", f"data:image/png;base64,{icon}")
css = (here / "styles.css").read_text()
print(f'<!doctype html><html><head><meta charset="utf-8"><style>{css}</style></head><body>{body}</body></html>')
