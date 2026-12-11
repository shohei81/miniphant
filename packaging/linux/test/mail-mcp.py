#!/usr/bin/env python3
"""A stand-in mail app: an MCP server on stdio with three tools, search,
read_message and send_mail. Sending is one of the things the hub asks the
user about first."""
import json
import sys

TOOLS = [
    {"name": "search", "description": "Search the mailbox.",
     "inputSchema": {"type": "object", "properties": {"query": {"type": "string"}}, "required": ["query"]}},
    {"name": "read_message", "description": "Read one message.",
     "inputSchema": {"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]}},
    {"name": "send_mail", "description": "Send a mail.",
     "inputSchema": {"type": "object", "properties": {
         "to": {"type": "string"}, "subject": {"type": "string"}, "body": {"type": "string"}},
         "required": ["to", "subject", "body"]}},
]

ANSWERS = {
    "search": "m-1842  Tue  landlord@example.com  Meter reading due Friday",
    "read_message": "The meter reading is due on Friday. Please send last month's number.",
    "send_mail": "Sent.",
}

for line in sys.stdin:
    request = json.loads(line)
    if "id" not in request:
        continue
    method = request["method"]
    if method == "initialize":
        result = {"protocolVersion": request["params"]["protocolVersion"], "capabilities": {"tools": {}},
                  "serverInfo": {"name": "mail", "version": "1"}}
    elif method == "tools/list":
        result = {"tools": TOOLS}
    elif method == "tools/call":
        text = ANSWERS.get(request["params"]["name"], "")
        result = {"content": [{"type": "text", "text": text}]}
    else:
        result = {}
    print(json.dumps({"jsonrpc": "2.0", "id": request["id"], "result": result}), flush=True)
