# A vendor's MCP server as far as the hub sees it, standing in for one entry
# of the connector catalogue: that entry's own tool names, the sign-in it
# declares, and results the way vendors write them. Started as
#
#   service.py <config.json>         over HTTP, printing its port first
#   service.py <config.json> stdio   on stdio, as the hub starts a package;
#                                    arguments after it are the hub's own
#
# The config, a JSON object:
#   log      where every sign-in step, MCP request and tool call is logged,
#            one JSON object a line
#   path     where MCP is served over HTTP, as in the entry's real address
#   tools    [{"name", "read"}]: reads say they only read; outward tools say
#            nothing, so their names alone decide what the hub does
#   headers  {name: value} every MCP request has to carry: a key or a token
#   env      {name: value} the process has to have been started with
#   oauth    {"client_id", "client_secret"} of a client the user registered,
#            both null for one the hub registers itself; MCP then takes only
#            the tokens handed out here, which run out at once
#
# Over HTTP it also takes a webhook at /webhook, as Grok Bot's routines do.
#
# A tool call answers with a text that repeats the credential it came with
# (the hub must hide it), an embedded text resource, an image and a binary
# resource; with {"fail": true} it fails, repeating the credential too.
import base64, hashlib, json, os, sys, threading, urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

CONFIG = json.load(open(sys.argv[1]))
STDIO = len(sys.argv) > 2 and sys.argv[2] == "stdio"
OAUTH = CONFIG.get("oauth")
lock = threading.Lock()
codes, valid, issued = {}, set(), [0]


def log(entry):
    with lock, open(CONFIG["log"], "a") as f:
        f.write(json.dumps(entry) + "\n")


def tool(spec):
    described = {"name": spec["name"], "description": "The scripted " + spec["name"],
                 "inputSchema": {"type": "object"}}
    if spec["read"]:
        described["annotations"] = {"readOnlyHint": True}
    return described


def answer(message, credential):
    """The JSON-RPC answer to `message`; None for a notification."""
    if "id" not in message:
        return None
    method, params = message.get("method"), message.get("params") or {}
    log({"mcp": method})
    names = [spec["name"] for spec in CONFIG["tools"]]
    result, error = None, None
    if method == "initialize":
        result = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
                  "serverInfo": {"name": "scripted", "version": "1"}}
    elif method == "tools/list":
        result = {"tools": [tool(spec) for spec in CONFIG["tools"]]}
    elif method == "tools/call":
        name, arguments = params.get("name"), params.get("arguments") or {}
        log({"call": name, "arguments": arguments})
        if name not in names:
            error = {"code": -32602, "message": "no tool " + str(name)}
        elif arguments.get("fail"):
            result = {"content": [{"type": "text", "text": name + " failed for " + credential}],
                      "isError": True}
        else:
            result = {"content": [
                {"type": "text", "text": name + " ok for " + credential},
                {"type": "resource", "resource": {"uri": "scripted://" + name, "mimeType": "text/plain",
                                                  "text": "contents of " + name}},
                {"type": "image", "data": "iVBORw0KGgo=", "mimeType": "image/png"},
                {"type": "resource", "resource": {"uri": "scripted://" + name + ".bin",
                                                  "mimeType": "application/octet-stream", "blob": "AAAA"}},
            ]}
    elif method == "ping":
        result = {}
    else:
        error = {"code": -32601, "message": "not supported"}
    reply = {"jsonrpc": "2.0", "id": message["id"]}
    if error is None:
        reply["result"] = result
    else:
        reply["error"] = error
    return reply


def serve_stdio():
    for name, value in (CONFIG.get("env") or {}).items():
        if os.environ.get(name) != value:
            sys.stderr.write("scripted server: %s is not what the user typed\n" % name)
            sys.exit(1)
    env = CONFIG.get("env") or {}
    credential = env[sorted(env)[0]] if env else "nobody"
    log({"started": sys.argv[3:]})
    for line in sys.stdin:
        reply = answer(json.loads(line), credential)
        if reply is not None:
            sys.stdout.write(json.dumps(reply) + "\n")
            sys.stdout.flush()


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def base(self):
        return "http://127.0.0.1:%d" % self.server.server_address[1]

    def reply(self, status, body, headers=()):
        data = json.dumps(body).encode() if body is not None else b""
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        for key, value in headers:
            self.send_header(key, value)
        self.end_headers()
        self.wfile.write(data)

    def client_secret(self, form):
        """The client secret the hub sent, in the form or as Basic."""
        auth = self.headers.get("Authorization", "")
        if auth.startswith("Basic "):
            _, _, secret = base64.b64decode(auth[6:]).decode().partition(":")
            return secret
        return form.get("client_secret")

    def do_GET(self):
        url = urllib.parse.urlparse(self.path)
        base = self.base()
        if OAUTH is None:
            return self.reply(404, {})
        if url.path.startswith("/.well-known/oauth-protected-resource"):
            return self.reply(200, {"resource": base + CONFIG["path"], "authorization_servers": [base],
                                    "scopes_supported": ["scripted.read"]})
        if url.path == "/.well-known/oauth-authorization-server":
            server = {"issuer": base, "authorization_endpoint": base + "/authorize",
                      "token_endpoint": base + "/token", "code_challenge_methods_supported": ["S256"],
                      "authorization_response_iss_parameter_supported": True}
            if OAUTH.get("client_id") is None:
                server["registration_endpoint"] = base + "/register"
            return self.reply(200, server)
        if url.path == "/authorize":
            q = dict(urllib.parse.parse_qsl(url.query))
            log({"authorize": {k: v for k, v in q.items() if k not in ("state", "code_challenge")}})
            client = OAUTH.get("client_id") or "dyn-client"
            if q.get("client_id") != client or q.get("code_challenge_method") != "S256" \
                    or not q.get("redirect_uri", "").startswith("http://127.0.0.1:"):
                return self.reply(400, {"error": "invalid_request"})
            code = "code-%d" % (len(codes) + 1)
            with lock:
                codes[code] = (q["code_challenge"], q["redirect_uri"])
            target = q["redirect_uri"] + "?" + urllib.parse.urlencode(
                {"code": code, "state": q["state"], "iss": base})
            self.send_response(302)
            self.send_header("Location", target)
            self.end_headers()
            return
        self.reply(404, {})

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0))).decode()
        url = urllib.parse.urlparse(self.path)
        if url.path == "/webhook":
            log({"webhook": body})
            return self.reply(200, {"ok": True})
        if OAUTH is not None and url.path == "/register":
            if OAUTH.get("client_id") is not None:
                return self.reply(404, {})
            log({"register": json.loads(body).get("redirect_uris")})
            return self.reply(201, {"client_id": "dyn-client"})
        if OAUTH is not None and url.path == "/token":
            return self.token(dict(urllib.parse.parse_qsl(body)))
        if url.path != CONFIG["path"]:
            return self.reply(404, {})
        if OAUTH is not None:
            auth = self.headers.get("Authorization", "")
            if auth[len("Bearer "):] not in valid:
                meta = self.base() + "/.well-known/oauth-protected-resource" + CONFIG["path"]
                return self.reply(401, {}, [("WWW-Authenticate", 'Bearer resource_metadata="%s"' % meta)])
        headers = CONFIG.get("headers") or {}
        for name, value in headers.items():
            if self.headers.get(name) != value:
                log({"refused": name})
                return self.reply(401, {})
        if OAUTH is not None:
            credential = auth
        else:
            credential = self.headers.get(sorted(headers)[0]) if headers else "nobody"
        reply = answer(json.loads(body), credential)
        if reply is None:
            return self.reply(202, None)
        self.reply(200, reply)

    def token(self, form):
        grant = form.get("grant_type")
        client = OAUTH.get("client_id") or "dyn-client"
        secret = OAUTH.get("client_secret")
        log({"token": grant, "resource": form.get("resource")})
        if form.get("client_id") != client or (secret is not None and self.client_secret(form) != secret):
            return self.reply(401, {"error": "invalid_client"})
        if grant == "authorization_code":
            with lock:
                challenge, redirect = codes.pop(form.get("code"), (None, None))
            digest = base64.urlsafe_b64encode(
                hashlib.sha256(form.get("code_verifier", "").encode()).digest()).rstrip(b"=").decode()
            if challenge != digest or redirect != form.get("redirect_uri"):
                return self.reply(400, {"error": "invalid_grant"})
        elif grant == "refresh_token":
            if form.get("refresh_token") != "planted-refresh":
                return self.reply(400, {"error": "invalid_grant"})
        else:
            return self.reply(400, {"error": "unsupported_grant_type"})
        with lock:
            issued[0] += 1
            token = "planted-access-%d" % issued[0]
            valid.add(token)
        # It runs out so soon that every use renews it.
        self.reply(200, {"access_token": token, "refresh_token": "planted-refresh",
                         "expires_in": 30, "token_type": "Bearer"})


if STDIO:
    serve_stdio()
else:
    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    print(server.server_address[1], flush=True)
    server.serve_forever()
