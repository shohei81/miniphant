#!/usr/bin/env python3
"""Records the screens of the omp that is installed here, in every look its
settings offer, as fixtures of the hub's rules (`src/typing/omp.rs`):

    crates/mphantd/tests/record-omp.py [look ...]

omp runs with a home of its own and `scripted-model.py` in place of a model.
Look at what changed before keeping it: the second and third line of each
fixture say how the rules read it now, right or wrong.
"""

import json
import os
import shutil
import socket
import subprocess
import sys
import threading
from concurrent.futures import ThreadPoolExecutor
from http.server import ThreadingHTTPServer
from importlib import import_module
from pathlib import Path

HERE = Path(__file__).resolve().parent
SCREENS = HERE / "fixtures" / "screens"
# Its name is on the screens.
HOME = Path("/tmp/mph-recorded")
sys.path.insert(0, str(HERE))
sys.dont_write_bytecode = True
Scripted = import_module("scripted-model").Scripted

CONFIG = """\
setupVersion: 3
modelRoles: { default: local/scripted }
update: { auto: false }
tools: { approvalMode: always-ask }
composer: { predictions: false }
"""
MODELS = """\
providers:
  local:
    baseUrl: http://127.0.0.1:PORT/v1
    apiKey: none
    api: openai-completions
    models:
      - id: scripted
        name: Scripted
        reasoning: false
        input: [text]
        cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 }
        contextWindow: 200000
        maxTokens: 8192
"""

START = "until v\nstill 1000\n"
LONG = (
    "a text that is so long that it has to go on in the next row of the field, "
    "whatever its shape, and then a little more"
)
# What is recorded, and how one gets there from a start.
STATES = {
    "insert": ("Insert mode, idle", ""),
    "lines": (
        "Insert mode, a long line and a short one",
        f"type {LONG}\nkey ctrl+j\ntype two\nstill 300\n",
    ),
    "menu": ("the menu of commands under /", "type /\nstill 500\n"),
    "permission": (
        "asks whether it may run a command",
        "type run it\nstill 200\nkey enter\nuntil Approve\nstill 40\n",
    ),
    "question": (
        "asks a question",
        "type ask one\nstill 200\nkey enter\nuntil SQLite\nstill 40\n",
    ),
    "working": (
        "working on a turn, Insert mode",
        "type slow\nstill 200\nkey enter\nuntil word word word\nuntil Working\n",
    ),
    "working-normal": (
        "working on a turn, Normal mode, with a draft",
        "type slow\nstill 200\nkey enter\nuntil word word word\n"
        "type draft\nuntil draft\nkey esc\nuntil NORMAL\nstill 20\n",
    ),
    "resume": (
        "the list of conversations",
        "type hello\nstill 200\nkey enter\nuntil three\nstill 700\n"
        "type /resume\nstill 300\nkey enter\nuntil select\nstill 300\n",
    ),
    "switch": (
        "the models for this session",
        "type /switch\nstill 300\nkey enter\nuntil quick role\nstill 300\n",
    ),
    "rewind": (
        "the messages to go back to",
        "type hello\nstill 200\nkey enter\nuntil three\nstill 700\n"
        "type /branch\nstill 300\nkey enter\nuntil step\nstill 300\n",
    ),
}
EACH = ["insert", "lines", "menu", "working-normal"]
ASKS = ["permission", "question", "working"]
LISTS = ["resume", "switch", "rewind"]


def shape(name):
    return f"composer: {{ shape: {name}, predictions: false }}\n"


def line(settings):
    return shape("band") + f"statusLine: {{ {settings} }}\n"


# The settings of each look, and the states it is recorded in.
LOOKS = {
    **{
        name: (shape(name), EACH)
        for name in "box claude pi borderless rule field rail".split()
    },
    # A font's own signs, with parts before the model.
    "nerd": (
        "symbolPreset: nerd\n"
        + line(
            "preset: custom, separator: powerline, "
            "leftSegments: [vim, hostname, model, mode, path, git], "
            "rightSegments: [token_in, cache_hit, context_pct, time_spent]"
        ),
        EACH + ASKS,
    ),
    "ascii": ("symbolPreset: ascii\n" + shape("box"), EACH + ASKS),
    **{
        name: (line(f"separator: {name}"), ["insert"])
        for name in "powerline slash pipe block none".split()
    },
    "minimal": (line("preset: minimal"), ["insert"]),
    "silent": (
        line("preset: custom, leftSegments: [], rightSegments: []"),
        ["insert", "working"],
    ),
    # On a screen of its own, as only its settings are else.
    "fullscreen": (shape("band") + "tui: { screen: fullscreen }\n", EACH + ASKS),
    "band": (shape("band"), LISTS),
    # The lower edge has a row of its own.
    "ime": (shape("box") + "tui: { imeSafeCursor: true }\n", ["insert", "lines"]),
    "drawn-cursor": (shape("band") + "showHardwareCursor: false\n", ["insert", "lines"]),
}


def settings(look):
    text = LOOKS[look][0]
    if "tui: {" in text:
        return text.replace("tui: {", "tui: { vimMode: true,")
    return text + "tui: { vimMode: true }\n"


def recorder():
    """The test that records, as a program."""
    command = ["cargo", "test", "-p", "mphantd", "--lib", "--no-run"]
    told = subprocess.run(
        [*command, "--message-format=json"], stdout=subprocess.PIPE, check=True
    )
    built = [json.loads(row) for row in told.stdout.splitlines()]
    return [one["executable"] for one in built if one.get("executable")][-1]


def nameless(name):
    """Takes this computer's name out of a fixture, and leaves its columns."""
    path = SCREENS / f"{name}.txt"
    host = socket.gethostname().removesuffix(".local")
    other = "a-computer-of-yours-or-of-someone-else"[: len(host)]
    path.write_text(path.read_text().replace(host, other))


def main():
    looks = sys.argv[1:] or list(LOOKS)
    program = recorder()
    version = subprocess.run(["omp", "--version"], capture_output=True, text=True)
    version = version.stdout.strip().removeprefix("omp/")
    server = ThreadingHTTPServer(("127.0.0.1", 0), Scripted)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    agent, work = HOME / "agent", HOME / "work"

    def record(job):
        look, state = job
        about, steps = STATES[state]
        name = f"omp-{look}-{state}"
        (HOME / f"{look}.yml").write_text(settings(look))
        told = HOME / f"{name}.steps"
        told.write_text(
            f"size 100 30\nrun cd work && PI_CODING_AGENT_DIR={agent} "
            f"exec omp --no-title --config ../{look}.yml\n{START}{steps}"
            f"save {name} omp {version}, {look}: {about}\n"
        )
        run = subprocess.run(
            [program, "records_screens", "--ignored", "--nocapture"],
            env={**os.environ, "RECORD": str(told)},
            cwd=HERE.parent,
            capture_output=True,
            text=True,
        )
        if run.returncode == 0:
            nameless(name)
            print(name, "recorded", flush=True)
        else:
            print(name, "failed", (run.stdout + run.stderr)[-3000:], flush=True)
        return run.returncode

    HOME.mkdir()
    try:
        agent.mkdir()
        work.mkdir()
        (agent / "config.yml").write_text(CONFIG)
        port = str(server.server_address[1])
        (agent / "models.yml").write_text(MODELS.replace("PORT", port))
        for command in (
            ["init", "-q", "-b", "main"],
            ["commit", "-qm", "x", "--allow-empty"],
        ):
            subprocess.run(["git", "-C", work, *command], check=True)
        jobs = [(look, state) for look in looks for state in LOOKS[look][1]]
        # One first: it writes what the others share.
        codes = [record(jobs[0])]
        with ThreadPoolExecutor(6) as pool:
            codes += pool.map(record, jobs[1:])
    finally:
        shutil.rmtree(HOME)
    sys.exit(max(codes))


if __name__ == "__main__":
    main()
