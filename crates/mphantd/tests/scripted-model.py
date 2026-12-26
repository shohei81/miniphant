#!/usr/bin/env python3
"""Answers in place of a model, in the way of OpenAI's chat completions, so
that the screens of agents can be recorded: the same each time, for nothing.

    python3 scripted-model.py [port]     8321 unless another is given

What the last prompt begins with decides the answer:

    slow    a word five times a second for a minute
    run     a call of `bash` that makes a file, for the agent to ask about
    ask     a call of omp's `ask`, with one question; `ask two` with two
    else    a short text with a list
"""

import json
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

SHORT = "Hi there. This is **bold**.\n\n1. one\n2. two\n3. three"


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

    def reply(self, value):
        body = json.dumps(value).encode()
        self.send_response(200)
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
        if prompt.startswith("slow"):
            return self.says(asked, ["word "] * 300, 0.2)
        if prompt.startswith("run") and not ran:
            command = {"command": "touch made.txt", "i": "Making a file"}
            return self.calls(asked, "bash", command)
        if prompt.startswith("ask") and not ran:
            questions = [ONE, TWO] if prompt == "ask two" else [ONE]
            return self.calls(asked, "ask", {"i": "Asking", "questions": questions})
        self.says(asked, [SHORT])

    def says(self, asked, pieces, pause=0.0):
        self.stream(asked, ({"content": piece} for piece in pieces), "stop", pause)

    def calls(self, asked, tool, arguments):
        function = {"name": tool, "arguments": json.dumps(arguments)}
        call = {"index": 0, "id": "call_1", "type": "function", "function": function}
        self.stream(asked, [{"tool_calls": [call]}], "tool_calls")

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
