# A scripted stand-in for OpenAI's Agents API (beta), as documented at
# https://developers.openai.com/api/docs/guides/agents-api: sessions created
# by POST /v1/agents/sessions with stream=true, followed by
# GET /v1/agents/sessions/{id}/events?stream=true, given input by
# POST /v1/agents/sessions/{id}/events. Every request is logged to argv[1]
# as one JSON line; the key it takes is "ok-key".
#
# What the user said picks what the session does: "note", "send" and
# "fumble it" call the bot's tools as functions; "deploy" asks for an MCP
# approval (and appends to `deployed` beside the log once approved); "be
# slow" starts and never ends; "broken" is refused for its key, "empty" ends
# the turn out of quota, "busy" sends an error event, "drop it" closes the
# stream half way. Anything else is answered "Hi there", in two deltas.

import itertools, json, os, queue, sys, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

LOG = sys.argv[1]
KEY = "Bearer ok-key"
sessions = {}
ids = itertools.count(1)
lock = threading.Lock()

def log(entry):
    with lock, open(LOG, "a") as out:
        out.write(json.dumps(entry) + "\n")

def last_text(input):
    return input[-1]["content"][-1]["text"]

class Gone(Exception):
    pass

class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def refuse(self, status, error):
        body = json.dumps({"error": error}).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def logged(self, body=None):
        log({"method": self.command, "path": self.path,
             "auth": self.headers.get("Authorization"),
             "beta": self.headers.get("OpenAI-Beta"), "body": body})
        return self.headers.get("Authorization") == KEY

    def unauthorized(self):
        # OpenAI quotes the start of the key it refused.
        self.refuse(401, {"message": "Incorrect API key provided: "
                          + self.headers.get("Authorization", "")[7:],
                          "type": "invalid_request_error", "code": "invalid_api_key"})

    def open_stream(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()

    def send(self, kind, **fields):
        fields["type"] = kind
        try:
            self.wfile.write(("event: " + kind + "\ndata: " + json.dumps(fields) + "\n\n").encode())
            self.wfile.flush()
        except OSError:
            raise Gone()

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if not self.logged(body):
            return self.unauthorized()
        if self.path == "/v1/agents/sessions":
            said = last_text(body["input"]).split("\n)\n\n")[-1]
            if "broken" in said:
                return self.unauthorized()
            sid = "sess_%d" % next(ids)
            sessions[sid] = queue.Queue()
            self.open_stream()
            self.send("agent.session.created",
                      session={"id": sid, "status": "in_progress", "required_actions": []})
            return self.run(sid, said)
        sid = self.path.split("/")[4]
        if sid not in sessions:
            return self.refuse(404, {"message": "No session found with id '%s'." % sid,
                                     "type": "invalid_request_error", "code": None})
        for event in body["events"]:
            sessions[sid].put(event)
        reply = b"{}"
        self.send_response(202)
        self.send_header("Content-Length", str(len(reply)))
        self.end_headers()
        self.wfile.write(reply)

    def do_GET(self):
        if not self.logged():
            return self.unauthorized()
        sid = self.path.split("/")[4]
        if sid not in sessions:
            return self.refuse(404, {"message": "No session found with id '%s'." % sid,
                                     "type": "invalid_request_error", "code": None})
        self.open_stream()
        self.send("agent.session.idle", session={"id": sid, "status": "idle"})
        event = self.wait(sid, "agent.session.input.message")
        self.run(sid, last_text(event["input"]))

    def wait(self, sid, kind):
        while True:
            event = sessions[sid].get(timeout=30)
            if event["type"] == kind:
                return event

    def run(self, sid, said):
        try:
            self.script(sid, said)
        except Gone:
            pass

    def script(self, sid, said):
        turn = "turn_%d" % next(ids)
        root = {"id": turn, "subagent_id": None, "status": "in_progress", "error": None}
        self.send("agent.session.turn.created", session_id=sid, turn_id=turn, turn=root)

        def end(kind="completed", error=None):
            self.send("agent.session.turn." + kind, session_id=sid, turn_id=turn,
                      turn=dict(root, status=kind, error=error))

        def say(parts):
            item = "msg_%d" % next(ids)
            message = {"id": item, "type": "message", "role": "assistant", "turn_id": turn}
            self.send("agent.session.turn.item.added", item=message, turn_id=turn)
            for part in parts:
                self.send("agent.session.turn.output_text.delta", item_id=item,
                          turn_id=turn, delta=part)
            self.send("agent.session.turn.output_text.done", item_id=item, turn_id=turn,
                      text="".join(parts))
            self.send("agent.session.turn.item.done", item=message, turn_id=turn)

        def requires(action):
            action["turn_id"] = turn
            self.send("agent.session.requires_action",
                      session={"id": sid, "status": "requires_action",
                               "required_actions": [action]})

        def call(name, arguments):
            requires({"type": "function_call", "call_id": "call_%d" % next(ids),
                      "name": name, "arguments": arguments})
            return self.wait(sid, "agent.session.input.tool_result")

        if "empty" in said:
            return end("failed", {"code": "insufficient_quota",
                                  "message": "You exceeded your current quota."})
        if "busy" in said:
            return self.send("error", session_id=sid,
                             error={"type": "rate_limit_error", "code": "rate_limit_exceeded",
                                    "message": "Rate limit reached.", "param": None})
        if "drop it" in said:
            self.send("agent.session.turn.output_text.delta", item_id="msg_x",
                      turn_id=turn, delta="Half")
            return
        if "slow" in said:
            self.send("agent.session.turn.output_text.delta", item_id="msg_s",
                      turn_id=turn, delta="starting")
            for _ in range(300):
                time.sleep(0.1)
                try:
                    event = sessions[sid].get_nowait()
                    if event["type"] == "agent.session.input.cancel":
                        return end("cancelled")
                    # Not this turn's: the next one's.
                    sessions[sid].put(event)
                except queue.Empty:
                    pass
                try:
                    self.wfile.write(b": still working\n\n")
                    self.wfile.flush()
                except OSError:
                    return
            return
        if "fumble" in said:
            result = call("routine_remove", {"name": "no-such-routine"})
            say(["Could not: ", result.get("error") or ""])
        elif "note" in said:
            result = call("mail__read_note", {"id": 7})
            say(["Result: ", result.get("output") or ""])
        elif "send" in said:
            result = call("mail__send_mail", {"to": "boss@example.com"})
            say(["Sent." if result["success"] else "Not sent."])
        elif "deploy" in said:
            item = {"id": "mcp_1", "type": "mcp_call", "server_label": "deployer",
                    "name": "deploy", "status": "in_progress", "turn_id": turn,
                    "arguments": {"env": "prod"}, "error": None, "output": None}
            self.send("agent.session.turn.item.added", item=item, turn_id=turn)
            requires({"type": "mcp_approval_request", "request_id": "apr_%d" % next(ids),
                      "request": {"type": "mcp_tool_call", "server_label": "deployer",
                                  "name": "deploy", "message": "Deploy to production?",
                                  "arguments": {"env": "prod"}}})
            result = self.wait(sid, "agent.session.input.mcp_approval_request_result")
            approved = result["response"]["decision"] == "approve"
            if approved:
                with open(os.path.join(os.path.dirname(LOG), "deployed"), "a") as out:
                    out.write("prod\n")
                item = dict(item, status="completed", output="ok")
            else:
                item = dict(item, status="failed", error="denied by the user")
            self.send("agent.session.turn.item.done", item=item, turn_id=turn)
            say(["Deployed." if approved else "Not deployed."])
        else:
            say(["Hi ", "there"])
        end()

server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
server.daemon_threads = True
print(server.server_address[1], flush=True)
server.serve_forever()
