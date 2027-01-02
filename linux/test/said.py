#!/usr/bin/env python3
"""The server the pages of pages.sh tell what becomes of them: each word of
theirs is a line of /tmp/said, and where the pointer finds something one of
/tmp/spots. It is also a page on another port, 8000, and with
a certificate of its own, /tmp/own.pem, on 8443."""
import ssl
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import unquote

PAGE = b"""<!doctype html>
<meta charset="utf-8">
<title>Another port</title>
<body style="margin: 0">
<input type="file" style="display: block; width: 300px; height: 60px">
<h1>Another port</h1>
<script>
  const say = (what) => fetch(`http://localhost:8000/said?${encodeURIComponent(what)}`, { mode: "no-cors" });
  document.querySelector("input").onchange = async ({ target: { files: [file] } }) =>
    say(`file ${file.name} ${(await file.text()).length}`);
  say(`other ${location.protocol}`);
</script>"""


class Hears(BaseHTTPRequestHandler):
    def do_GET(self):
        path, _, said = self.path.partition("?")
        if path == "/said":
            said = unquote(said)
            with open("/tmp/spots" if said.startswith("spot ") else "/tmp/said", "a") as file:
                file.write(said + "\n")
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.send_header("Content-Length", str(len(PAGE)))
        self.end_headers()
        self.wfile.write(PAGE)

    def log_message(self, *_):
        pass


plain, signed = (ThreadingHTTPServer(("127.0.0.1", port), Hears) for port in (8000, 8443))
context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain("/tmp/own.pem")
signed.socket = context.wrap_socket(signed.socket, server_side=True)
threading.Thread(target=signed.serve_forever, daemon=True).start()
plain.serve_forever()
