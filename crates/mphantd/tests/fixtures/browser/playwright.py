# Playwright MCP as far as the hub sees it: the tools, answers with the page
# as the real one writes them (the snapshot inline, or in a file it links to
# after a click), and every call and the server's own arguments logged into
# the directory named first.
import json, os, sys
here = sys.argv[1]
with open(os.path.join(here, "playwright-args.json"), "w") as f:
    json.dump({"argv": sys.argv[2:], "cwd": os.getcwd()}, f)
names = ["browser_navigate", "browser_snapshot", "browser_click", "browser_type", "browser_press_key",
         "browser_evaluate", "browser_run_code_unsafe", "browser_file_upload"]
TOOLS = [{"name": n, "description": n, "inputSchema": {"type": "object"},
          "annotations": {"destructiveHint": True}} for n in names]
SHOP = ("- heading \"Little Shop\" [level=1] [ref=e2]\n- link \"Blue teapot\" [ref=e3]\n"
        "- textbox \"Name\" [ref=e4]\n- textbox \"Reference\" [ref=e5]\n"
        "- button \"Request a quote\" [ref=e6] [box=40,200,160,32]\n- button \"Pay now\" [ref=e7]\n")
AFTER = "- heading \"Thanks\" [ref=e10]\n- button \"Delete account\" [ref=e11]\n"
for line in sys.stdin:
    message = json.loads(line)
    if "id" not in message:
        continue
    method = message.get("method")
    if method == "initialize":
        result = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
                  "serverInfo": {"name": "fake-playwright", "version": "1"}}
    elif method == "tools/list":
        result = {"tools": TOOLS}
    elif method == "tools/call":
        name, arguments = message["params"]["name"], message["params"]["arguments"]
        with open(os.path.join(here, "playwright-calls.log"), "a") as log:
            log.write(name + " " + json.dumps(arguments, sort_keys=True) + "\n")
        url = arguments.get("url", "https://shop.example/") if name == "browser_navigate" else "https://shop.example/"
        page = "### Page\n- Page URL: " + url + "\n- Page Title: Little Shop\n"
        if name == "browser_click" and arguments.get("target") == "e6":
            os.makedirs(".playwright-mcp", exist_ok=True)
            with open(".playwright-mcp/page-2.yml", "w") as f:
                f.write(AFTER)
            text = "### Page\n- Page URL: https://shop.example/sent\n- Page Title: Sent\n### Snapshot r2\n- [Snapshot](.playwright-mcp/page-2.yml)\n"
        elif name in ("browser_navigate", "browser_snapshot"):
            text = page + "### Snapshot r1\n```yaml\n" + SHOP + "```\n"
        else:
            text = "done " + name
        result = {"content": [{"type": "text", "text": text}]}
    else:
        result = {}
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": message["id"], "result": result}) + "\n")
    sys.stdout.flush()
