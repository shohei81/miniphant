#!/usr/bin/env python3
"""A scripted model provider: an OpenAI-compatible chat completions API
that streams back "You said: <the last thing the user said>". It listens on
127.0.0.1:8090, which the hub may reach over plain HTTP because it is on
the hub's machine."""
import json
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


class Provider(BaseHTTPRequestHandler):
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.headers.get("Authorization") != "Bearer scripted-key":
            self.send_response(401)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(b'{"error": {"message": "invalid api key"}}')
            return
        said = next(m["content"] for m in reversed(body["messages"]) if m["role"] == "user")
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for piece in ["You said: ", said]:
            chunk = {"choices": [{"index": 0, "delta": {"content": piece}}]}
            self.wfile.write(f"data: {json.dumps(chunk)}\n\n".encode())
        done = {"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}
        self.wfile.write(f"data: {json.dumps(done)}\n\ndata: [DONE]\n\n".encode())


ThreadingHTTPServer(("127.0.0.1", 8090), Provider).serve_forever()
