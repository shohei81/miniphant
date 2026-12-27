#!/usr/bin/env python3
"""Records the screens of a pi as fixtures of the hub's rules
(`src/typing/pi.rs`):

    PI=…/node_modules/.bin/pi crates/mphantd/tests/record-pi.py [look ...]

`PI` is the program itself and not the launcher that pi's installer puts on
the `PATH`, which tidies up that installation. pi runs with a home of its own
and `scripted-model.py` in place of a model, and an extension asks what pi
does not ask itself. Look at what changed before keeping it: the second and
third line of each fixture say how the rules read it now, right or wrong.
"""

import json
import os
import shutil
import subprocess
import sys
import threading
from concurrent.futures import ThreadPoolExecutor
from http.server import ThreadingHTTPServer
from importlib import import_module
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.dont_write_bytecode = True
Scripted = import_module("scripted-model").Scripted
omp = import_module("record-omp")

# Its name is on the screens.
HOME = Path("/tmp/mph-recorded-pi")
PI = Path(os.environ.get("PI") or shutil.which("pi")).absolute()


def model(name, **more):
    sizes = {"contextWindow": 200000, "maxTokens": 8192}
    return {"id": name.lower(), "name": name, **sizes, **more}


def models(port):
    local = {
        "baseUrl": f"http://127.0.0.1:{port}/v1",
        "apiKey": "none",
        "api": "openai-completions",
        "models": [model("Scripted"), model("Thinker", reasoning=True)],
    }
    return {"providers": {"local": local}}


# Asks before a command runs, and whatever its own commands say.
ASKS = """\
export default function (pi) {
  pi.on("tool_call", async (event, ctx) => {
    if (event.toolName !== "bash") return;
    const command = event.input.command;
    const said = await ctx.ui.select(`Dangerous command:\\n\\n  ${command}\\n\\nAllow?`, ["Yes", "No"]);
    if (said !== "Yes") return { block: true, reason: "Blocked by user" };
  });
  const asks = (name, ask) => pi.registerCommand(name, { description: `Asks: ${name}`, handler: (_, ctx) => ask(ctx.ui) });
  asks("one", (ui) => ui.select("Which database?", ["Postgres", "SQLite", "None of them, and a word on why that is so"]));
  asks("sure", (ui) => ui.confirm("Clear it?", "All messages will be deleted."));
  asks("words", (ui) => ui.input("What is it called?", "a name"));
  asks("edits", (ui) => ui.editor("Write a note", "some text"));
}
"""

LONG = omp.LONG
START = "until (auto)\nstill 700\n"


def sends(text):
    return f"type {text}\nstill 200\nkey enter\n"


# What is recorded, and how one gets there from a start.
STATES = {
    "plain": ("the text field, empty", ""),
    "text": ("a text in the field", "type fix the build\nstill 300\n"),
    "lines": (
        "a long line, a short one and an empty one",
        f"type {LONG}\nkey ctrl+j\ntype two\nkey ctrl+j\nkey ctrl+j\ntype four\nstill 300\n",
    ),
    "many": (
        "more lines than the field shows",
        "".join(f"type line {n}\nkey ctrl+j\n" for n in range(12))
        + "type last\nstill 300\n",
    ),
    "shell": ("a command for the shell", "type !ls\nstill 300\n"),
    "menu": ("the menu of commands under /", "type /\nstill 700\n"),
    "middle-menu": (
        "the menu of commands further down",
        "type /\nstill 700\n" + "key down\n" * 7 + "still 300\n",
    ),
    "files": ("the menu of files under @", "type see @\nuntil notes\nstill 300\n"),
    "working": (
        "working on a turn",
        sends("slow") + "until word word word\nuntil Working\n",
    ),
    "draft-working": (
        "working on a turn, with a draft",
        sends("slow") + "until word word word\ntype draft\nuntil draft\n",
    ),
    "queueing-working": (
        "working on a turn, with a message that waits",
        sends("slow") + "until word word word\n"
        "type and then\nuntil and then\nkey enter\nuntil queued\n",
    ),
    "done": ("a turn is done", sends("hello") + "until three\nstill 500\n"),
    "step": (
        "a turn with a step is done",
        sends("run it") + "until navigate\nkey enter\nuntil three\nstill 500\n",
    ),
    "stopped": (
        "a turn that was stopped",
        sends("slow") + "until word word word\nkey esc\nuntil aborted\nstill 500\n",
    ),
    "permission": (
        "an extension asks whether a command may run",
        sends("run it") + "until navigate\nuntil (auto)\n",
    ),
    "question": ("an extension asks a question", sends("/one") + "until SQLite\nstill 100\n"),
    "confirm-question": (
        "an extension asks whether to do something",
        sends("/sure") + "until deleted\nstill 100\n",
    ),
    "writes-question": (
        "an extension asks for words",
        sends("/words") + "until called\nstill 100\n",
    ),
    "models": ("the list of models", sends("/model") + "until refreshed\nstill 300\n"),
    "efforts": (
        "the list of thinking levels",
        sends("/thinking") + "until Light\nstill 300\n",
    ),
    "settings": ("the settings", sends("/settings") + "until compact\nstill 300\n"),
    "tree": (
        "the tree of the conversation",
        sends("hello") + "until three\nstill 500\n" + sends("/tree") + "until user:\nstill 300\n",
    ),
    "bash-working": (
        "a command of the user's own runs",
        sends("!sleep 9") + "until Running\n",
    ),
    "edits-question": (
        "an extension asks for a text of several lines",
        sends("/edits") + "until some text\nstill 100\n",
    ),
    "resume": (
        "the list of conversations",
        sends("hello") + "until three\nstill 500\n" + sends("/resume") + "until regex\nstill 300\n",
    ),
    "resumed": (
        "another conversation was gone on with",
        sends("fix the build")
        + "until three\nstill 500\n"
        + sends("/new")
        + "until New session\nstill 500\n"
        + sends("hello")
        + "until three\nstill 500\n"
        + sends("/resume")
        + "until regex\nstill 300\nkey down\nstill 200\nkey enter\nuntil Resumed session\nstill 500\n",
    ),
    "fork": (
        "the list of messages to go on from",
        sends("hello") + "until three\nstill 500\n" + sends("/fork") + "until Message 1\nstill 300\n",
    ),
}
# Those with what the agent wrote.
SAYS = ["working", "draft-working", "queueing-working"]
FEW = ["plain", "lines", "menu", "working", "question", "permission"]
FULL = {"tuiMode": "fullscreen"}

# The settings of each look, its size, and the states it is recorded in.
LOOKS = {
    "full": (FULL, "100 30", [state for state in STATES if state != "efforts"]),
    "regular": ({"tuiMode": "regular"}, "100 30", FEW + ["done", "models"]),
    "narrow": (FULL, "44 24", FEW + ["models"]),
    "low": (FULL, "60 12", ["resume", "resumed", "settings", "question"]),
    # Models of several providers, one of which thinks.
    "thinker": (
        {**FULL, "defaultModel": "thinker", "defaultThinkingLevel": "low"},
        "100 30",
        ["plain", "efforts"],
    ),
    "light": ({**FULL, "theme": "light"}, "100 30", ["plain", "working"]),
    # The cursor of the terminal, room beside the text, a longer menu.
    "roomy": (
        {
            **FULL,
            "showHardwareCursor": True,
            "editorPaddingX": 2,
            "autocompleteMaxVisible": 10,
            "outputPad": 0,
        },
        "100 30",
        ["plain", "lines", "menu", "working", "writes-question"],
    ),
}


def main():
    looks = sys.argv[1:] or list(LOOKS)
    program = omp.recorder()
    server = ThreadingHTTPServer(("127.0.0.1", 0), Scripted)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    node = Path(shutil.which("node")).resolve().parent
    # Nothing of who runs this: pi would take its colours from there, too.
    own = (
        f"env -i HOME={HOME} PATH={HOME}/bin:{node}:/usr/bin:/bin PI_OFFLINE=1 "
        "TERM=xterm-256color COLORTERM=truecolor TERM_PROGRAM=miniphant"
    )
    version = subprocess.run(
        ["/bin/sh", "-c", f"{own} {PI} --version"], capture_output=True, text=True
    ).stdout.strip()

    def record(job):
        look, state = job
        settings, size, _ = LOOKS[look]
        name = f"pi-{look}-{state}"
        about, steps = STATES[state] if state in STATES else ("", "")
        agent = HOME / f"{name}.agent"
        agent.mkdir()
        settings = {"defaultProvider": "local", "defaultModel": "scripted", **settings}
        (agent / "settings.json").write_text(json.dumps(settings))
        (agent / "models.json").write_text(json.dumps(models(server.server_port)))
        told = HOME / f"{name}.steps"
        folder, start, asks = "work", START, "-e ../asks.js"
        if state == "trust":
            about, folder = "whether to trust the folder", "own"
            start, asks = "until Trust\nstill 300\n", ""
        save = f"{'says' if state in SAYS else 'save'} {name} pi {version}, {look}: {about}"
        if state == "written":
            size, save = "100 60", "ansi pi"
            steps = "type rich\nstill 200\nkey enter\nuntil navigate\nkey enter\nuntil for more\nstill 30\n"
        told.write_text(
            f"size {size}\nrun cd {folder} && exec {own} "
            f"PI_CODING_AGENT_DIR={agent} {PI} {asks}\n{start}{steps}{save}\n"
        )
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

    HOME.mkdir()
    try:
        for folder in ("work", "own/.pi", "bin"):
            (HOME / folder).mkdir(parents=True)
        (HOME / "own/.pi/settings.json").write_text("{}")
        (HOME / "asks.js").write_text(ASKS)
        # pi would fetch those it does not find.
        for name in ("fd", "rg"):
            (HOME / "bin" / name).symlink_to(shutil.which(name))
        for name in ("notes.txt", "other.txt"):
            (HOME / "work" / name).write_text("one\n")
        subprocess.run(["git", "-C", HOME / "work", "init", "-q", "-b", "main"], check=True)
        jobs = [(look, state) for look in looks for state in LOOKS[look][2]]
        if "full" in looks:
            # `written` is a text with all of Markdown, in its colours.
            jobs += [("full", "trust"), ("full", "written")]
        with ThreadPoolExecutor(6) as pool:
            codes = list(pool.map(record, jobs))
    finally:
        shutil.rmtree(HOME)
    sys.exit(max(codes))


if __name__ == "__main__":
    main()
