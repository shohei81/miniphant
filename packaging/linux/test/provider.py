#!/usr/bin/env python3
"""A scripted model provider: an OpenAI-compatible chat completions API on
127.0.0.1:8090, which the hub may reach over plain HTTP because it is on the
hub's machine. It streams back "You said: <the last thing the user said>",
except for a few things it knows: a note to draft (and make shorter), the
nightly build, which it takes three seconds to check, and the landlord, for
which it searches and reads the mail through the `mail` app and drafts a
reply, whose sending waits for the user."""
import json
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

REPLY = {
    "to": "landlord@example.com",
    "subject": "Re: Meter reading due Friday",
    "body": "Hello, the reading is 48 213 kWh. Best, Ann",
}


NOTE = """## Release notes

The hub now runs on **Linux** as well. Install it for your user with:

```
curl -fsSL https://github.com/shohei81/miniphant/releases/latest/download/install.sh | sh
```

Keys can stay in the *desktop's keyring* instead of a file."""

SHORTER = """- The hub runs on **Linux**.
- Keys can live in the keyring.
- `install.sh` sets up the service."""


def turn(messages):
    """What to answer: text, and a tool call if one is due."""
    last = max(i for i, m in enumerate(messages) if m["role"] == "user")
    # A new engine is handed the conversation so far in front of the
    # message; what was said is the last paragraph.
    said = messages[last]["content"].split("\n\n")[-1]
    if "note" in said.lower():
        return NOTE, None
    if "shorter" in said.lower():
        return SHORTER, None
    if "nightly build" in said.lower():
        # Looking takes a while, as real work does.
        time.sleep(3)
        return "The nightly build passed: all 28 hub tests are green.", None
    if "landlord" not in said.lower():
        return f"You said: {said}", None
    done = sum(1 for m in messages[last:] if m["role"] == "tool")
    if done == 0:
        return "", ("mail__search", {"query": "from:landlord newer_than:7d"})
    if done == 1:
        return "", ("mail__read_message", {"id": "m-1842"})
    if done == 2:
        text = (
            "One mail, from Tuesday: the meter reading is due **Friday**. "
            "Last month you sent 48 213 kWh. I drafted the reply with that number."
        )
        return text, ("mail__send_mail", REPLY)
    return "Sent.", None


class Provider(BaseHTTPRequestHandler):
    def chunk(self, delta, finish=None):
        choice = {"index": 0, "delta": delta}
        if finish:
            choice["finish_reason"] = finish
        self.wfile.write(f"data: {json.dumps({'choices': [choice]})}\n\n".encode())

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.headers.get("Authorization") != "Bearer scripted-key":
            self.send_response(401)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(b'{"error": {"message": "invalid api key"}}')
            return
        text, call = turn(body["messages"])
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for word in text.split(" ") if text else []:
            self.chunk({"content": word + " "})
        if call:
            name, arguments = call
            function = {"name": name, "arguments": json.dumps(arguments)}
            self.chunk({"tool_calls": [{"index": 0, "id": f"call-{name}", "type": "function", "function": function}]})
            self.chunk({}, "tool_calls")
        else:
            self.chunk({}, "stop")
        self.wfile.write(b"data: [DONE]\n\n")


ThreadingHTTPServer(("127.0.0.1", 8090), Provider).serve_forever()
