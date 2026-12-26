#!/usr/bin/env python3
"""Answers in place of a model, in the way of OpenAI's chat completions, so
that the screens of agents can be recorded: the same each time, for nothing.

    python3 scripted-model.py [port]     8321 unless another is given

What the last prompt begins with decides the answer:

    slow    a word five times a second for a minute
    run     a call of `bash` that makes a file, for the agent to ask about
    ask     a call of omp's `ask`, with one question; `ask two` with two
    call    a call of the tool that follows, `call read {"path": "a.txt"}`
    rich    a sentence and a call of `bash`, then a text with all of Markdown,
            whose end is a word a second for a minute
    fail    an error in place of an answer
    else    a short text with a list
"""

import json
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

SHORT = "Hi there. This is **bold**.\n\n1. one\n2. two\n3. three"
RICH = """\
Here is **what** I found in `main.rs`, and it is a sentence that is long enough \
to be wrapped by every terminal that is narrower than this one line of text is.

## A heading

これは日本語の長い段落です。端末の幅よりも長いので、途中で折り返されますが、\
元の文章では一行のままになっています。だから、つなげて表示する必要があります。

- first item with `code` in it
- second item, which is long enough that it has to go on in a second row of the \
terminal when that is only about a hundred cells wide
  - nested item

1. one
2. two

```rust
fn main() {
    let a = 1 * 2;
    println!("{a}");
}
```

| Name | Value |
| --- | --- |
| alpha | 1 |
| beta | 2 |

> A quoted line.

See the [docs](https://example.com/docs) for *more* of this."""


def options(*labels):
    return [{"label": label, "description": about} for label, about in labels]


def question(name, text, choices):
    return {"id": name, "question": text, "header": name, "options": choices}


ONE = question(
    "database",
    "Which database?",
    options(("Postgres", "The one in production"), ("SQLite", "Simpler")),
)
TWO = question(
    "region", "Which region?", options(("Tokyo", "Near"), ("Oregon", "Cheaper"))
)


def last_prompt(messages):
    """The last line of the user's last message, and whether tools ran since."""
    since = False
    for message in reversed(messages):
        if message["role"] == "tool":
            since = True
        if message["role"] == "user":
            content = message["content"]
            if isinstance(content, list):
                content = "\n".join(part.get("text", "") for part in content)
            # What the agent tells the model by itself comes before it.
            return content.strip().rsplit("\n", 1)[-1], since
    return "", since


class Scripted(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def do_GET(self):
        self.reply({"object": "list", "data": [{"id": "scripted", "object": "model"}]})

    def reply(self, value, status=200):
        body = json.dumps(value).encode()
        self.send_response(status)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        asked = json.loads(self.rfile.read(int(self.headers["content-length"])))
        prompt, ran = last_prompt(asked["messages"])
        # Titles and suggestions are asked for without tools.
        if not asked.get("tools"):
            return self.says(asked, ["Short title"])
        if prompt.startswith("fail"):
            return self.reply({"error": {"message": "No such thing."}}, 400)
        if prompt.startswith("slow"):
            return self.says(asked, ["word "] * 300, 0.2)
        if prompt.startswith("run") and not ran:
            command = {"command": "touch made.txt", "i": "Making a file"}
            return self.calls(asked, "bash", command)
        if prompt.startswith("ask") and not ran:
            questions = [ONE, TWO] if prompt == "ask two" else [ONE]
            return self.calls(asked, "ask", {"i": "Asking", "questions": questions})
        if prompt.startswith("call ") and not ran:
            _, tool, arguments = prompt.split(" ", 2)
            return self.calls(asked, tool, json.loads(arguments))
        if prompt.startswith("rich"):
            if ran:
                return self.says(asked, [RICH] + [" word"] * 60, 1)
            before = "I will look at the **files** first."
            return self.calls(asked, "bash", {"command": "echo one"}, before)
        self.says(asked, [SHORT])

    def says(self, asked, pieces, pause=0.0):
        self.stream(asked, ({"content": piece} for piece in pieces), "stop", pause)

    def calls(self, asked, tool, arguments, before=""):
        function = {"name": tool, "arguments": json.dumps(arguments)}
        name = f"call_{len(asked['messages'])}"
        call = {"index": 0, "id": name, "type": "function", "function": function}
        deltas = [{"content": before}] if before else []
        self.stream(asked, [*deltas, {"tool_calls": [call]}], "tool_calls")

    def stream(self, asked, deltas, reason, pause=0.0):
        usage = {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15}
        if not asked.get("stream"):
            message = {"role": "assistant", "content": ""}
            for delta in deltas:
                message["content"] += delta.get("content", "")
            choice = {"index": 0, "message": message, "finish_reason": reason}
            return self.reply({"id": "x", "choices": [choice], "usage": usage})
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("connection", "close")
        self.end_headers()
        self.close_connection = True

        def event(delta, reason=None, **more):
            choice = {"index": 0, "delta": delta, "finish_reason": reason}
            value = {"id": "x", "object": "chat.completion.chunk", "choices": [choice]}
            self.wfile.write(f"data: {json.dumps(value | more)}\n\n".encode())
            self.wfile.flush()

        try:
            event({"role": "assistant", "content": ""})
            for delta in deltas:
                event(delta)
                time.sleep(pause)
            event({}, reason, usage=usage)
            self.wfile.write(b"data: [DONE]\n\n")
        except (BrokenPipeError, ConnectionResetError):
            # The agent was stopped.
            pass


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8321
    ThreadingHTTPServer(("127.0.0.1", port), Scripted).serve_forever()
