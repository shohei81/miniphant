#!/usr/bin/env python3
# A Chromium on the pipe the hub gives it (fd 3 in, fd 4 out): it answers what
# the hub asks about the page of playwright.py, sends a frame of 640 x 360 for
# a page of 1280 x 720 when the screencast starts and two more on each click,
# and writes every command it gets to chrome.log beside itself.
import base64, json, os, sys
here = os.path.dirname(os.path.abspath(sys.argv[0]))
log = open(os.path.join(here, "chrome.log"), "a")
log.write(json.dumps({"argv": sys.argv[1:]}) + "\n"); log.flush()
r = os.fdopen(3, "rb", buffering=0); w = os.fdopen(4, "wb", buffering=0)
JPEG = bytes([0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x01, 0x68, 0x02, 0x80, 0x03, 0x01, 0x22, 0x00, 0x02, 0x11, 0x01, 0x03, 0x11, 0x01, 0xFF, 0xD9])
FACTS = {
    "Reference": {"tag": "input", "type": "text", "autocomplete": "cc-csc"},
    "Request a quote": {"tag": "button", "type": "submit", "submits": True, "form": True, "method": "post",
                        "text_fields": 2, "fields": [{"label": "Name", "value": "Ann", "secret": False},
                                                     {"label": "Password", "value": "", "secret": True}]},
}
frames = 0
def send(m):
    w.write(json.dumps(m).encode() + b"\0")
def frame():
    global frames
    frames += 1
    send({"method": "Page.screencastFrame", "sessionId": "TAB", "params": {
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
            result = {"targetInfos": [{"targetId": "T1", "type": "page", "url": "https://shop.example/", "title": "Little Shop"}]}
        elif method == "Target.getTargetInfo":
            result = {"targetInfo": {"targetId": "T1", "type": "page", "url": "https://shop.example/", "title": "Little Shop"}}
        elif method == "Target.attachToTarget":
            result = {"sessionId": "TAB"}
        elif method == "Page.getFrameTree":
            result = {"frameTree": {"frame": {"id": "T1", "url": "https://shop.example/"}}}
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
        reply = {"id": m["id"], "result": result}
        if "sessionId" in m:
            reply["sessionId"] = m["sessionId"]
        send(reply)
        if method == "Page.startScreencast":
            frame()
        if method == "Input.dispatchMouseEvent":
            frame(); frame()
        if method == "Browser.close":
            sys.exit(0)
