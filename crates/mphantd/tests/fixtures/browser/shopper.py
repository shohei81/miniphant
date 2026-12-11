# A text-only model behind a chat completions API that asks a shop for a
# quote: it reads the page, types a name into the field the snapshot calls
# "Name", clicks the button called "Request a quote", and says what came
# back. It sees nothing but text. Every request is logged into the file named
# first; the port it listens on is printed.
import json, re, sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

def ref(snapshot, role, name):
    return re.search(role + ' "' + name + '"[^\\n]*\\[ref=(\\w+)\\]', snapshot).group(1)

def call(name, arguments):
    return [{"tool_calls": [{"index": 0, "id": "call_" + name, "type": "function",
                             "function": {"name": name, "arguments": json.dumps(arguments)}}]}]

class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        with open(sys.argv[1], "a") as log:
            log.write(json.dumps(body) + "\n")
        results = [m["content"] for m in body["messages"] if m["role"] == "tool"]
        if not results:
            deltas = call("browser__browser_snapshot", {})
        elif len(results) == 1:
            deltas = call("browser__browser_type", {"element": "Name", "text": "Ann",
                                                     "target": ref(results[0], "textbox", "Name")})
        elif len(results) == 2:
            deltas = call("browser__browser_click", {"element": "Request a quote",
                                                      "target": ref(results[0], "button", "Request a quote")})
        else:
            deltas = [{"content": "Asked for a quote: " + results[-1].splitlines()[-1]}]
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for delta in deltas + [{}]:
            event = {"choices": [{"index": 0, "delta": delta,
                                  "finish_reason": None if delta else "stop"}]}
            self.wfile.write(("data: " + json.dumps(event) + "\n\n").encode())
        self.wfile.write(b"data: [DONE]\n\n")

server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
server.daemon_threads = True
print(server.server_address[1], flush=True)
server.serve_forever()
