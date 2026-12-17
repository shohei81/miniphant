#!/usr/bin/env python3
# A Chromium on the pipe the hub gives it (fd 3 in, fd 4 out): it answers what
# the hub asks about the page of playwright.py in its two tabs, sends,
# from the tab in front only, a frame of 640 x 360 for
# a page of 1280 x 720 when the screencast starts and two more on each click,
# refuses to start a screencast already going, as Chromium does,
# answers a screenshot with an 800 x 450 JPEG, the one in `picture.jpg`
# beside it if there is one (an error once a file
# `no-screenshots` is beside it, nothing at all once `hung-screenshots` is,
# and one over 96 KiB unless the quality is 40 or less once
# `big-screenshots` is), puts "Request a quote" at 40,200 (160 x 32)
# of a 1280 x 720 viewport,
# and writes every command it gets to chrome.log beside itself.
import base64, json, os, sys
here = os.path.dirname(os.path.abspath(sys.argv[0]))
log = open(os.path.join(here, "chrome.log"), "a")
log.write(json.dumps({"argv": sys.argv[1:]}) + "\n"); log.flush()
r = os.fdopen(3, "rb", buffering=0); w = os.fdopen(4, "wb", buffering=0)
def jpeg(width, height):
    return bytes([0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08, height >> 8, height & 0xFF, width >> 8, width & 0xFF,
                  0x03, 0x01, 0x22, 0x00, 0x02, 0x11, 0x01, 0x03, 0x11, 0x01, 0xFF, 0xD9])
JPEG = jpeg(640, 360)
PICTURE = jpeg(800, 450)
if os.path.exists(os.path.join(here, "picture.jpg")):
    PICTURE = open(os.path.join(here, "picture.jpg"), "rb").read()
# The same picture with a comment that makes it too big for an approval.
BIG = PICTURE[:2] + b"\xFF\xFE\xFF\xFF" + bytes(65533) + b"\xFF\xFE\xFF\xFF" + bytes(65533) + PICTURE[2:]
FACTS = {
    "Reference": {"tag": "input", "type": "text", "autocomplete": "cc-csc"},
    "Request a quote": {"tag": "button", "type": "submit", "submits": True, "form": True, "method": "post",
                        "text_fields": 2, "fields": [{"label": "Name", "value": "Ann", "secret": False},
                                                     {"label": "Password", "value": "", "secret": True}]},
}
frames = 0
casting = set()
front = "TAB"
TABS = {"T1": ("TAB", "https://shop.example/"), "T2": ("TAB2", "https://shop.example/sent")}
URLS = {s: u for s, u in TABS.values()}
def send(m):
    w.write(json.dumps(m).encode() + b"\0")
def frame(session):
    global frames
    frames += 1
    send({"method": "Page.screencastFrame", "sessionId": session, "params": {
        "data": base64.b64encode(JPEG).decode(), "sessionId": frames,
        "metadata": {"deviceWidth": 1280, "deviceHeight": 720}}})
buf = b""
while True:
    chunk = r.read(65536)
    if not chunk:
        break
    buf += chunk
    while b"\0" in buf:
        raw, buf = buf.split(b"\0", 1)
        m = json.loads(raw)
        log.write(json.dumps(m) + "\n"); log.flush()
        method, params = m.get("method"), m.get("params", {})
        result = {}
        if method == "Target.attachToBrowserTarget":
            result = {"sessionId": "HUB"}
        elif method == "Target.getTargets":
            result = {"targetInfos": [{"targetId": t, "type": "page", "url": u, "title": "Little Shop"} for t, (_, u) in TABS.items()]}
        elif method == "Target.getTargetInfo":
            t = params.get("targetId", "T1")
            result = {"targetInfo": {"targetId": t, "type": "page", "url": TABS[t][1], "title": "Little Shop"}}
        elif method == "Target.activateTarget":
            front = TABS[params["targetId"]][0]
        elif method == "Target.attachToTarget":
            result = {"sessionId": TABS[params["targetId"]][0]}
        elif method == "Page.getFrameTree":
            result = {"frameTree": {"frame": {"id": "T1", "url": URLS.get(m.get("sessionId"), "https://shop.example/")}}}
        elif method == "Page.createIsolatedWorld":
            result = {"executionContextId": 7}
        elif method == "DOM.getDocument":
            result = {"root": {"backendNodeId": 1}}
        elif method == "Accessibility.queryAXTree":
            name = params.get("accessibleName")
            result = {"nodes": [{"backendDOMNodeId": 10}] if name in FACTS else []}
            last = name
        elif method == "DOM.resolveNode":
            result = {"object": {"objectId": "obj:" + last}}
        elif method == "Runtime.callFunctionOn":
            result = {"result": {"type": "object", "value": FACTS.get(params["objectId"][4:], {})}}
        elif method == "DOM.getBoxModel":
            result = {"model": {"border": [40, 200, 200, 200, 200, 232, 40, 232]}}
        elif method == "Page.getLayoutMetrics":
            result = {"cssVisualViewport": {"pageX": 0, "pageY": 0, "clientWidth": 1280, "clientHeight": 720}}
        elif method == "Page.captureScreenshot":
            big = os.path.exists(os.path.join(here, "big-screenshots")) and params["quality"] > 40
            result = {"data": base64.b64encode(BIG if big else PICTURE).decode()}
        reply = {"id": m["id"], "result": result}
        if method == "Page.captureScreenshot" and os.path.exists(os.path.join(here, "no-screenshots")):
            reply = {"id": m["id"], "error": {"code": -32000, "message": "Unable to capture screenshot"}}
        if method == "Page.captureScreenshot" and os.path.exists(os.path.join(here, "hung-screenshots")):
            continue
        if method == "Page.startScreencast":
            if m.get("sessionId") in casting:
                reply = {"id": m["id"], "error": {"code": -32000, "message": "Screencast is already active"}}
            casting.add(m.get("sessionId"))
        elif method == "Page.stopScreencast":
            casting.discard(m.get("sessionId"))
        if "sessionId" in m:
            reply["sessionId"] = m["sessionId"]
        send(reply)
        if method == "Page.startScreencast" and "error" not in reply and m["sessionId"] == front:
            frame(m["sessionId"])
        if method == "Input.dispatchMouseEvent":
            frame(m.get("sessionId", "TAB")); frame(m.get("sessionId", "TAB"))
        if method == "Browser.close":
            sys.exit(0)
