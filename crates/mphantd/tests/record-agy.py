#!/usr/bin/env python3
"""Records the screens of an Antigravity CLI as fixtures of the hub's rules
(`src/typing/agy.rs`), and a conversation of its (`src/transcript/agy.rs`):

    AGY=…/agy crates/mphantd/tests/record-agy.py [look | look/state ... | session]

agy tidies up beside its own program and renews it, so a copy of it runs, with
a home of its own, a key that is none, and a model that is scripted here: what
it shows and keeps of an account is not recorded. Look at what changed before
keeping it: the second and third line of each fixture say how the rules read
it now, right or wrong.
"""

import json
import os
import re
import shutil
import sqlite3
import subprocess
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from importlib import import_module
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.dont_write_bytecode = True
omp = import_module("record-omp")
SHORT = import_module("scripted-model").SHORT

# Its name is on the screens, and `/tmp` leads there on a Mac.
HOME = Path("/tmp/mph-recorded-agy").resolve()
AGY = Path(os.environ.get("AGY") or shutil.which("agy")).resolve()
OUT = HOME / "out.txt"
if sys.platform == "darwin":
    # It edits files below `/tmp` without asking.
    OUT = Path("/var/tmp/mph-recorded-agy.txt")


def call(name, **arguments):
    return {"functionCall": {"name": name, "args": arguments}}


def runs(command):
    more = {"WaitMsBeforeAsync": 2000, "toolSummary": "Running a command"}
    return call("run_command", CommandLine=command, **more)


def asks(*questions):
    entries = [
        {"question": text, "options": options, "is_multi_select": several}
        for text, options, several in questions
    ]
    return call("ask_question", questions=entries)


# What a subagent is told, before what the model does first for it.
TOLD = "Please do this: "


def spawns(task):
    more = {"Role": "Tester", "TypeName": "self", "Prompt": TOLD + task}
    return call("invoke_subagent", **more)


STEPS = "".join(f"echo step {n} of the build\n" for n in range(2, 41))
DATABASE = ("Which database?", ["Postgres", "SQLite"], False)
REGIONS = ("Which regions?", ["Tokyo", "Oregon"], True)


def answer(prompt):
    """What the model does first for a prompt, if it does anything."""
    word, _, rest = prompt.partition(" ")
    if word == "run":
        return [runs(rest)]
    if word == "build":
        return [runs(f"rm -rf precious\n{STEPS}cargo build")]
    if word == "spawn":
        return [spawns(rest)]
    if word == "read":
        notes = call("read_file", Path=str(HOME / "work/notes.txt"))
        return [{"text": "I look at the **notes** first."}, notes, runs(rest)]
    if word == "edit":
        path = str(OUT if rest == "out" else HOME / "work" / rest)
        change = {"Target": "one", "Replacement": "one\ntwo"}
        return [call("edit_file", Path=path, **change)]
    if word == "write":
        path = str(HOME / "work" / rest)
        return [call("write_file", Path=path, Content="first\nsecond\n")]
    if word == "plan":
        steps = [("Look at it", "done"), ("Change it", "in_progress")]
        steps = [{"title": title, "status": status} for title, status in steps]
        return [call("update_steps", steps=steps)]
    if word == "ask":
        return [asks(*([DATABASE, REGIONS] if rest == "two" else [DATABASE]))]
    return None


class Gemini(BaseHTTPRequestHandler):
    """Answers in the way of the Gemini API."""

    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def reply(self, value, status=200):
        body = json.dumps(value).encode()
        self.send_response(status)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        asked = json.loads(self.rfile.read(int(self.headers["content-length"])))
        if ":countTokens" in self.path:
            return self.reply({"totalTokens": 10})
        prompt, ran = "", False
        for content in reversed(asked["contents"]):
            parts = content["parts"]
            ran |= any("functionResponse" in part for part in parts)
            text = "\n".join(part.get("text", "") for part in parts)
            said = re.findall(r"<USER_REQUEST>\n(.*?)\n</USER_REQUEST>", text, re.S)
            said = said or re.findall(TOLD + r"(.*)", text)
            if said:
                prompt = said[-1]
                break
        pieces, pause = [[{"text": SHORT}]], 0
        if not asked.get("tools"):
            pieces = [[{"text": "Short title"}]]
        elif prompt == "fail":
            error = {"code": 400, "message": "No such thing.", "status": "INVALID_ARGUMENT"}
            return self.reply({"error": error}, 400)
        elif prompt == "slow":
            pieces, pause = [[{"text": "word "}]] * 300, 0.2
        elif prompt == "think":
            pieces.insert(0, [{"text": "**Weighing it**\n\nA thought.", "thought": True}])
        elif not ran and answer(prompt):
            pieces = [answer(prompt)]
        self.stream(pieces, pause)

    def stream(self, pieces, pause):
        if ":stream" not in self.path:
            return self.reply(self.piece(pieces[-1], True))
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("connection", "close")
        self.end_headers()
        self.close_connection = True
        try:
            for at, parts in enumerate(pieces, 1):
                piece = json.dumps(self.piece(parts, at == len(pieces)))
                self.wfile.write(f"data: {piece}\r\n\r\n".encode())
                self.wfile.flush()
                time.sleep(pause)
        except (BrokenPipeError, ConnectionResetError):
            # The agent was stopped.
            pass

    @staticmethod
    def piece(parts, last):
        candidate = {"content": {"role": "model", "parts": parts}, "index": 0}
        if last:
            candidate["finishReason"] = "STOP"
        usage = {"promptTokenCount": 10, "candidatesTokenCount": 5, "totalTokenCount": 15}
        return {"candidates": [candidate], "usageMetadata": usage}


START = "until Gemini 4 Neon ·\nstill 700\n"


def sends(text):
    return f"type {text}\nstill 300\nkey enter\n"


HELLO = sends("hello") + "until three\nstill 700\n"
# How long a subagent works is counted on the screen.
SPAWNED = "until ctrl+k approve\nuntil three\nwait 700\n"
PAGE = sends("spawn run touch made.txt") + SPAWNED + "key alt+j\nuntil No, deny\nwait 300\n"
MENU = "type /\nuntil more\nstill 500\n"
# What is recorded, and how one gets there from a start.
STATES = {
    "plain": ("the text field, empty", ""),
    "text": ("a text in the field", "type fix the build\nstill 400\n"),
    "lines": (
        "a long line, a short one and an empty one",
        f"type {omp.LONG}\nstill 300\nkey ctrl+j\ntype two\nkey ctrl+j\nkey ctrl+j\ntype four\nstill 400\n",
    ),
    "shell": ("a command for the shell", "type !\nstill 300\ntype ls\nstill 400\n"),
    "menu": ("the menu of commands under /", MENU),
    "middle-menu": (
        "the menu of commands further down",
        MENU + "key down\nstill 100\n" * 7 + "still 400\n",
    ),
    "arguments": ("the menu of what follows /model", "type /model gemini-4-a\nstill 700\n"),
    "files": ("the menu of files under @", "type see @n\nuntil notes\nstill 400\n"),
    "plan": ("in plan mode", "key shift+tab\nstill 400\nkey shift+tab\nstill 400\n"),
    "working": ("working on a turn", sends("slow") + "until word word word\n"),
    "queueing-working": (
        "working on a turn, with a message that waits",
        sends("slow") + "until word word word\ntype and then\nstill 100\nkey enter\nuntil ▸ and then\n",
    ),
    "running-working": (
        "a command runs",
        sends("run sleep 9") + "until cancel\nstill 500\ntype 1\nuntil Running command\n",
    ),
    "done": ("a turn is done", HELLO),
    "step": (
        "a turn with a step is done",
        sends("run ls") + "until No, cancel\nstill 500\ntype 1\nuntil three\nstill 700\n",
    ),
    "background": (
        "a turn is done and its command goes on",
        sends("run sleep 60") + "until No, cancel\nstill 500\ntype 1\nuntil three\nstill 300\n",
    ),
    "stopped": (
        "a turn that was stopped",
        sends("slow") + "until word word word\nkey esc\nuntil Interrupted\nstill 700\n",
    ),
    "permission": ("asks whether a command may run", sends("run touch made.txt") + "until No, cancel\nstill 500\n"),
    "edit-permission": ("asks whether it may change a file", sends("edit out") + "until No, reject\nstill 500\n"),
    "question": ("asks a question", sends("ask") + "until Write-in\nstill 500\n"),
    "first-question": ("asks the first of two questions", sends("ask two") + "until Write-in\nstill 500\n"),
    "several-question": (
        "asks a question with several answers, one of them ticked",
        sends("ask two") + "until Write-in\nstill 500\ntype 1\nuntil 2/2\nstill 300\ntype 2\nuntil [x]\nstill 300\n",
    ),
    "writes-question": (
        "takes an answer in words",
        sends("ask") + "until Write-in\nstill 500\ntype 3\nuntil Your answer\nstill 300\ntype my own\nstill 300\n",
    ),
    "subagent-permission": (
        "a subagent asks whether a command may run",
        sends("spawn run touch made.txt") + SPAWNED,
    ),
    "subagent-edit-permission": (
        "a subagent asks whether it may change a file",
        sends("spawn edit out") + SPAWNED,
    ),
    "subagent-long-permission": (
        "a subagent asks whether a long command may run",
        sends("spawn build") + "until cargo build\nwait 1500\n",
    ),
    "subagent-page-permission": ("the page of a subagent that asks", PAGE),
    "subagent-left-permission": (
        "the page of a subagent that asks, whose question was left",
        PAGE + "key esc\nuntil a respond\nwait 300\n",
    ),
    "models": ("the list of models", sends("/model") + "until Effort\nstill 400\n"),
    "settings": ("the settings", sends("/config") + "until Agent Mode\nstill 400\n"),
    "rewind": ("the list of prompts to go back to", HELLO + sends("/rewind") + "until (current)\nstill 400\n"),
    "help": ("the keys there are", "type ?\nuntil Close\nstill 400\n"),
    "resume": (
        "the list of conversations",
        HELLO + sends("/resume") + "until to search\nstill 500\n",
    ),
    "diff": ("what has changed", sends("/diff") + "until dismiss\nstill 400\n"),
    "hooks": ("the hooks there are", sends("/hooks") + "until PreToolUse\nstill 400\n"),
}
INSERT = "until -- INSERT --\nstill 300\n"
VIM = {
    "insert": ("insert mode", ""),
    "insert-text": ("insert mode with a text", "type fix the build\nstill 400\n"),
    "menu": STATES["menu"],
    "normal-empty": ("normal mode without a text", "key esc\nstill 400\n"),
    "normal": ("normal mode", "type fix the build\nstill 200\nkey esc\nstill 400\n"),
    "visual": ("visual mode", "type fix the build\nstill 200\nkey esc\nstill 200\ntype v\nuntil VISUAL\nstill 300\n"),
    "subagent-permission": STATES["subagent-permission"],
    "working": STATES["working"],
    "working-normal": (
        "working on a turn, in normal mode",
        sends("slow") + "until word word word\nkey esc\nstill 50\n",
    ),
}
# Before it takes input: whether to trust the folder, how to sign in, and the
# colours.
FIRST = {
    "trust": ("whether to trust the folder", "until Yes, I trust\nstill 300\n"),
    "login-question": ("how to sign in", "until Continue with Google\nstill 300\n"),
    "colors-question": ("which colours to use", "until solarized dark\nstill 300\n"),
}
FEW = ["plain", "lines", "menu", "working", "permission", "question", "models"]
OWN = {
    "usageIndicators": ["context"],
    "statusLine": {"type": "command", "command": "echo a line of my own"},
}

# The settings of each look, its size, and the states it is recorded in.
LOOKS = {
    "main": ({}, "100 30", STATES, list(STATES)),
    "full": ({"altScreenMode": "always"}, "100 30", STATES, FEW + ["done"]),
    "narrow": ({}, "46 34", STATES, FEW + ["subagent-page-permission"]),
    "low": (
        {},
        "60 12",
        STATES,
        ["resume", "models", "permission", "subagent-long-permission"],
    ),
    "vim": ({"editorMode": "vim", "vimInsertFirst": True}, "100 30", VIM, list(VIM)),
    "own": (OWN, "100 30", STATES, ["done", "permission"]),
    "first": ({}, "100 30", FIRST, list(FIRST)),
}


def environment(home, port, key=True):
    model = f"GEMINI_API_KEY=none GOOGLE_GEMINI_BASE_URL=http://127.0.0.1:{port} " if key else ""
    # Nothing of who runs this, and no way out.
    return (
        f"env -i HOME={home} PATH=/usr/bin:/bin SHELL=/bin/sh LANG=en_US.UTF-8 "
        "TERM=xterm-256color COLORTERM=truecolor TERM_PROGRAM=miniphant "
        "AGY_CLI_DISABLE_AUTO_UPDATE=1 AGY_CLI_FORCE_FILE_TOKEN_STORAGE=1 "
        "HTTP_PROXY=http://127.0.0.1:1 HTTPS_PROXY=http://127.0.0.1:1 "
        f"NO_PROXY=127.0.0.1 BROWSER=/usr/bin/false {model}"
    )


def make_home(name, key=True, trusts=True, begun=True):
    own = HOME / name / ".gemini/antigravity-cli"
    (own / "cache").mkdir(parents=True)
    settings = {"enableTelemetry": False}
    if key:
        settings["modelProvider"] = "gemini"
    if trusts:
        settings["trustedWorkspaces"] = [str(HOME / "work")]
    (own / "settings.json").write_text(json.dumps(settings))
    if begun:
        done = {"consumerOnboardingComplete": True, "onboardingComplete": True}
        (own / "cache/onboarding.json").write_text(json.dumps(done))
    return HOME / name


# ── A conversation ─────────────────────────────────────────────────────

APPROVED = "until No, cancel\nstill 500\ntype 1\n"
SESSION = "".join(
    sends(prompt) + then + "still 1200\n"
    for prompt, then in [
        ("think", "until three\n"),
        ("read ls", APPROVED + "until (ls)\nstill 1500\n"),
        ("edit long.txt", "until long.txt)\n"),
        ("write new.txt", "until new.txt)\n"),
        ("plan", "still 1000\n"),
        ("run false", APPROVED),
        ("run touch no.txt", "until No, cancel\nstill 500\ntype 4\nuntil declined\n"),
        ("ask two", "until Write-in\nstill 500\ntype 1\nuntil 2/2\ntype 1\nuntil [x]\nkey enter\n"),
        ("fail", "until INVALID\n"),
        ("run sleep 4", APPROVED + "still 5000\n"),
        ("/compact", "key enter\nuntil compacted\n"),
        ("slow", "until word word word\nkey esc\nuntil Interrupted\n"),
    ]
)


def varint(value):
    out = b""
    while value > 127:
        out += bytes([value & 127 | 128])
        value >>= 7
    return out + bytes([value])


def fields(message):
    """The fields of a protobuf message: number, wire type, bytes, value."""
    at = 0

    def number():
        nonlocal at
        value = shift = 0
        while True:
            byte = message[at]
            at += 1
            value |= (byte & 127) << shift
            shift += 7
            if byte < 128:
                return value

    while at < len(message):
        begin = at
        key = number()
        size = {0: 0, 1: 8, 5: 4}.get(key & 7)
        if key & 7 == 0:
            number()
        size = number() if size is None else size
        at += size
        yield key >> 3, message[begin:at], message[at - size : at]


# The parts of a message that the hub reads, and those of a message in it.
STEP = {
    1: {}, 4: {},
    5: {1: {}, 4: {}, 8: {}, 12: {}, 32: {}},
    19: {2: {}, 3: {}}, 20: {1: {}, 3: {}, 7: {}, 8: {}}, 24: {},
    30: {5: {}, 11: {}, 12: {}}, 31: {}, 114: {1: {}}, 140: {},
}  # fmt: skip


def only(message, keep):
    """A message without the settings and the numbers of each request."""
    kept = b""
    for number, whole, inner in fields(message or b""):
        if not keep:
            return message
        if number in keep:
            if keep[number]:
                inner = only(inner, keep[number])
                whole = varint(number << 3 | 2) + varint(len(inner)) + inner
            kept += whole
    return kept


def keep_session(home):
    own = home / ".gemini/antigravity-cli"
    [path] = (own / "conversations").glob("*.db")
    db = sqlite3.connect(path)
    rows = db.execute(
        "SELECT idx, step_type, status, step_payload FROM steps ORDER BY idx"
    )
    steps = [
        {"idx": idx, "type": kind, "status": status, "payload": only(step, STEP).hex()}
        for idx, kind, status, step in rows
    ]
    rows = db.execute("SELECT data FROM executor_metadata ORDER BY idx")
    turns = [only(row, {1: {}, 2: {}, 3: {}, 9: {}}).hex() for (row,) in rows]
    rows = db.execute("SELECT data FROM gen_metadata ORDER BY idx DESC LIMIT 1")
    [answer] = [only(row, {1: {21: {}}}).hex() for (row,) in rows]
    schema = db.execute("SELECT sql FROM sqlite_master WHERE sql IS NOT NULL")
    session = {
        "schema": [sql for (sql,) in schema],
        "steps": steps,
        "turns": turns,
        "answer": answer,
    }
    kept = HERE / "fixtures/sessions/agy.json"
    kept.write_text(json.dumps(session, indent=1) + "\n")


def main():
    looks = sys.argv[1:] or [*LOOKS, "session"]
    program = omp.recorder()
    server = ThreadingHTTPServer(("127.0.0.1", 0), Gemini)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    own = HOME / "agy"

    def follow(name, steps):
        told = HOME / f"{name}.steps"
        told.write_text(steps)
        run = subprocess.run(
            [program, "records_screens", "--ignored", "--nocapture"],
            env={**os.environ, "RECORD": str(told)},
            cwd=HERE.parent,
            capture_output=True,
            text=True,
        )
        said = "recorded" if run.returncode == 0 else (run.stdout + run.stderr)[-3000:]
        print(name, said, flush=True)
        return run.returncode

    def record(job):
        look, state = job
        if look == "session":
            home = make_home("session")
            command = f"{environment(home, server.server_port)} {own} --no-server"
            steps = f"size 100 50\nrun cd {HOME}/work && exec {command}\n{START}{SESSION}"
            code = follow("session", steps + "still 1500\n")
            if code == 0:
                keep_session(home)
            return code
        settings, size, states, _ = LOOKS[look]
        about, steps = states[state]
        name = f"agy-{look}-{state}"
        key = state != "login-question"
        first = look == "first"
        home = make_home(name, key, state != "trust", state != "colors-question")
        (home / "settings.json").write_text(json.dumps(settings))
        command = f"{environment(home, server.server_port, key)} {own} --no-server"
        start = "" if first else START
        if look == "own":
            start = "until a line of my own\nstill 700\n"
        elif look == "vim":
            start = INSERT
        return follow(
            name,
            f"size {size}\nrun cd {HOME}/work && exec {command} --settings {home}/settings.json\n"
            f"{start}{steps}save {name} agy {version}, {look}: {about}\n",
        )

    HOME.mkdir()
    try:
        # Takes no room where the system can share it.
        subprocess.run(["cp", *(["-c"] if sys.platform == "darwin" else []), AGY, own], check=True)
        version = subprocess.run(
            ["/bin/sh", "-c", f"{environment(make_home('version'), 1)} {own} --version"],
            capture_output=True,
            text=True,
        ).stdout.strip()
        (HOME / "work").mkdir()
        for name in ("notes.txt", "other.txt"):
            (HOME / "work" / name).write_text("one\n")
        long = [*"abcdefghij", "one", *"klmnop"]
        (HOME / "work/long.txt").write_text("\n".join(long) + "\n")
        OUT.write_text("one\n")
        subprocess.run(["git", "-C", HOME / "work", "init", "-q", "-b", "main"], check=True)
        jobs = []
        for wanted in looks:
            look, _, state = wanted.partition("/")
            states = [None] if look == "session" else [state] if state else LOOKS[look][3]
            jobs += [(look, state) for state in states]
        with ThreadPoolExecutor(5) as pool:
            codes = list(pool.map(record, jobs))
    finally:
        shutil.rmtree(HOME)
        OUT.unlink(missing_ok=True)
    sys.exit(max(codes))


if __name__ == "__main__":
    main()
