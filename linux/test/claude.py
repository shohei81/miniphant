#!/usr/bin/env python3
"""A stand-in for Claude Code, installed as `claude` in the test session: its
screen as the hub reads it (a text field between two rules, `-- INSERT --`
under it, a menu over it after `/`), a small part of its Vim mode, and its
transcript. It answers by itself:

    a prompt     works for three seconds, takes seven steps, one of which
                 fails, and answers with Markdown, a formula and a table
    ask          asks for permission, as before a command; `ask long` before
                 one of 2000 characters
    choose       asks a question with explained answers, one of them in
                 words of one's own
    long         answers with many lines
    full         says that its context is nearly full
    page         says where the page it made is served, and where its slides are;
                 in Japanese with `page ja`
    slides       writes those, `slides/index.html`, anew
    agents       starts subagents, which go on after its answer; `end` ends
                 them
    /model       opens a picker in place, /config one on the whole screen

Asked about itself, as the hub does, it names a version, an account and its
models.

Every byte it reads goes to /tmp/typed, for tests of the keyboard."""
import datetime
import json
import os
import re
import select
import signal
import sys
import termios
import textwrap
import time
import tty
import unicodedata
import uuid

TYPED = "/tmp/typed"
ANSWER = r"""The build fails because `target/` is stale.

## What I changed

1. `scripts/clean.sh` removes only what **this** build made.
2. A test covers a path with a space in it.

| step | before | after |
| --- | ---: | ---: |
| check | 41 s | 6 s |
| テスト | 2 min | 38 s |

```sh
cargo clean -p mphantd && cargo test -p mphantd
```

The time is $t = t_0 + \frac{n}{k}$ for $n$ crates on $k$ cores:

$$\sum_{i=1}^{n} \frac{c_i}{k} \le t \le \max_i c_i + \frac{1}{k}\sum_{i=1}^{n} c_i$$

- [x] clean
- [ ] update `README.md`

> 残りは README の更新だけです。
"""
PAGE = {"en": "The page runs at http://localhost:5173. The talk is in `slides/index.html`.",
        "ja": "ページは http://localhost:5173 で開けます。スライドは `slides/index.html` です。"}
TESTS = "\n".join(["   Compiling mphantd v0.1.6", "    Finished `test` profile in 27.18s", "running 28 tests",
                   *(f"test link::case_{i} ... ok" for i in range(1, 29)),
                   "test result: ok. 28 passed; 0 failed; finished in 9.41s"])
PATCH = [{"oldStart": 1, "oldLines": 4, "newStart": 1, "newLines": 5, "lines": [
    " #!/bin/sh", " set -eu", "-rm -rf target", "-echo cleaned", "+# Only what this build made.",
    "+cargo clean -p \"$1\"", "+echo \"cleaned $1\""]}]
# A tool, what it is given, what it says, and whether that is an error.
STEPS = [
    ("Grep", {"pattern": "rm -rf"}, "scripts/clean.sh:3:rm -rf target", False),
    ("Read", {"file_path": "scripts/clean.sh"}, "#!/bin/sh\nset -eu\nrm -rf target\necho cleaned", False),
    ("Edit", {"file_path": "scripts/clean.sh", "old_string": "rm -rf target\necho cleaned",
              "new_string": "# Only what this build made.\ncargo clean -p \"$1\"\necho \"cleaned $1\""},
     "The file was updated.", False),
    ("WebFetch", {"url": "https://doc.rust-lang.org/cargo/", "prompt": "How is a package cleaned?"},
     "cargo clean -p <package>", False),
    ("Bash", {"command": "cargo test --workspace", "description": "Run all tests"},
     "error: test failed, to rerun pass `-p mphant-render`", True),
    ("Bash", {"command": "cargo test -p mphantd", "description": "Run the hub's tests"}, TESTS, False),
    ("TodoWrite", {"todos": [{"content": "Clean only this build", "status": "completed"},
                             {"content": "Update README.md", "status": "pending"}]}, "Saved.", False),
]
MENU = [
    ("/add-dir", "Add a working directory"),
    ("/clear", "Start a new conversation"),
    ("/compact", "Summarize the conversation so far"),
    ("/config", "Open the settings"),
    ("/context", "Show what the context holds"),
    ("/cost", "Show what this session cost"),
    ("/model", "Choose the model"),
    ("/release-notes", "Write the notes of a release (project)"),
    ("/review", "Review the changes of this branch"),
]
# What it asks before a command: what that is for, and the answers.
WHY = "Build the release from nothing"
YES_OR_NO = ["Yes", "Yes, and do not ask again for: rm -rf target/", "No, and tell Claude what to do differently"]
LONG = ("cargo build --release --target aarch64-apple-darwin && " * 40)[:1980] + " # the very last one"
ANSWERS = [("Postgres (Recommended)", "Runs on the server already; backups are set up there"),
           ("SQLite", "One file beside the service"), ("Type something else", "")]
PICKER = ["Default (recommended) ✔  Opus 5.6", "Opus                     For complex work",
          "Sonnet                   For simpler tasks", "Haiku                    For quick answers"]


# Subagents: who started it, its kind, what it is to do, how long ago it began,
# what it was told, its steps, and its answer once there is one.
CREW = {
    "a3": (None, "Explore", "Look for other callers", 95, "Who else calls clean.sh?",
           [("Grep", {"pattern": "clean.sh"})], "Only `just clean` does."),
    "a1": (None, "Explore", "Find why the build is stale", 88, "Find why the build is stale. Change nothing.",
           [("Read", {"file_path": "scripts/clean.sh"}), ("Agent", {"description": "Read the log"}),
            ("Bash", {"command": "cargo test --workspace"})], None),
    "a2": ("a1", "general-purpose", "Read the log", 70, "Read the log of the last build.",
           [("Read", {"file_path": "build.log"})], "Nothing in it."),
    "a4": (None, "general-purpose", "テストを書く", 40, "空白を含むパスのテストを書いてください。",
           [("Read", {"file_path": "README.md"}), ("Edit", {"file_path": "tests/clean.rs"})], None),
    "a5": (None, "general-purpose", "Ask upstream", 30, "Ask whether it is known.", [], "API Error: overloaded"),
}
EFFORTS = ["low", "medium", "high", "xhigh", "max"]
MODELS = [
    {"value": "default", "displayName": "Default"},
    {"value": "opus", "displayName": "Opus 5.6", "description": "For hard work", "supportedEffortLevels": EFFORTS},
    {"value": "sonnet", "displayName": "Sonnet 5.6", "description": "For everyday work",
     "supportedEffortLevels": EFFORTS[:3]},
    {"value": "haiku", "displayName": "Haiku 5", "description": "Quickest answers"},
]


def about_itself(args):
    """Answers for its version, its account and its models; false for a
    start."""
    if args == ["--version"]:
        print("2.1.358 (Claude Code)")
    elif args[:2] == ["auth", "status"]:
        print(json.dumps({"loggedIn": True, "authMethod": "claude.ai", "subscriptionType": "max"}))
    elif "stream-json" in args:
        for line in sys.stdin:
            asked = json.loads(line)["request_id"]
            said = {"models": {"models": MODELS},
                    "settings": {"applied": {"model": "opus", "effort": "high"}}}[asked]
            print(json.dumps({"type": "control_response", "response": {
                "subtype": "success", "request_id": asked, "response": said}}), flush=True)
    else:
        return False
    return True


def width(text):
    return sum(2 if unicodedata.east_asian_width(c) in "WF" else 1 for c in text)


def rows(line, cols):
    """The rows a line takes, without the colours."""
    return max(1, -(-width(re.sub(r"\x1b\[[0-9;]*m", "", line)) // cols))


class Agent:
    def __init__(self):
        args = sys.argv[1:]
        self.vim = "vim" in self.settings(args)
        self.id = args[args.index("--session-id") + 1] if "--session-id" in args else str(uuid.uuid4())
        folder = re.sub(r"[^A-Za-z0-9]", "-", os.getcwd())
        self.path = os.path.expanduser(f"~/.claude/projects/{folder}/{self.id}.jsonl")
        os.makedirs(os.path.dirname(self.path), exist_ok=True)
        self.last, self.text, self.at, self.insert = None, "", 0, True
        self.lines = ["\x1b[1mClaude Code\x1b[0m stand-in", os.getcwd(), ""]
        # The command it asks about.
        self.asking, self.stopped = None, False
        # The answer the mark is on, and the user's own words.
        self.choosing, self.words = None, ""
        self.picking, self.config, self.chosen, self.model = False, False, 0, "Opus 5.6"
        self.title("✳ Claude Code")

    @staticmethod
    def settings(args):
        if "--settings" not in args:
            return ""
        value = args[args.index("--settings") + 1]
        return open(value).read() if os.path.exists(value) else value

    def title(self, text):
        sys.stdout.write(f"\x1b]0;{text}\x07")

    def note(self, kind, content, path=None, ago=0, **more):
        """Writes into its transcript, or that of a subagent at `path`."""
        now = datetime.datetime.now(datetime.timezone.utc) - datetime.timedelta(seconds=ago)
        entry = {"type": kind, "uuid": str(uuid.uuid4()), "parentUuid": self.last, "isSidechain": bool(path),
                 "sessionId": self.id, "cwd": os.getcwd(), "message": {"role": kind, "content": content},
                 "timestamp": now.strftime("%Y-%m-%dT%H:%M:%S.") + f"{now.microsecond // 1000:03}Z", **more}
        if not path:
            self.last = entry["uuid"]
        with open(path or self.path, "a") as file:
            file.write(json.dumps(entry, ensure_ascii=False, separators=(",", ":")) + "\n")

    def subagent(self, name, end=None):
        """What stands beside its transcript: whose it is, and how it ended."""
        parent, kind, what, *_ = CREW[name]
        about = {"agentType": kind, "description": what, **({"parentAgentId": parent} if parent else {}), **(end or {})}
        folder = self.path.removesuffix(".jsonl") + "/subagents"
        os.makedirs(folder, exist_ok=True)
        with open(f"{folder}/agent-{name}.meta.json", "w") as file:
            json.dump(about, file)
        return f"{folder}/agent-{name}.jsonl"

    def start_crew(self):
        for name, (parent, kind, what, ago, told, steps, said) in CREW.items():
            path = self.subagent(name)
            self.note("user", told, path, ago)
            for i, (tool, given) in enumerate(steps):
                call = {"type": "tool_use", "id": f"{name}-{i}", "name": tool, "input": given}
                self.note("assistant", [call], path, ago - 4 * i - 2)
                started = {"toolUseResult": {"agentId": "a2"}} if tool == "Agent" else {}
                if said or i + 1 < len(steps):
                    done = {"type": "tool_result", "tool_use_id": f"{name}-{i}", "content": "ok"}
                    self.note("user", [done], path, ago - 4 * i - 5, **started)
            if said:
                failed = {"isApiErrorMessage": True} if said.startswith("API Error") else {}
                self.note("assistant", [{"type": "text", "text": said}], path, 3, stop_reason="end_turn", **failed)
                self.subagent(name, {} if failed else {"finished": True})
            if parent:
                continue
            call = f"toolu_{uuid.uuid4().hex[:16]}"
            given = {"description": what, "prompt": told, "subagent_type": kind}
            self.note("assistant", [{"type": "tool_use", "id": call, "name": "Agent", "input": given}])
            self.note("user", [{"type": "tool_result", "tool_use_id": call, "content": "It works in the background."}],
                      toolUseResult={"agentId": name, "status": "async_launched"})
        self.note("assistant", [{"type": "text", "text": "They are at it. I go on once they are done."}])
        self.lines += ["They are at it.", ""]

    def end_crew(self):
        for name, (*_, said) in CREW.items():
            if not said:
                path = self.subagent(name)
                self.note("assistant", [{"type": "text", "text": "Done: it was `target/`."}], path)
                self.subagent(name, {"finished": True})
        self.note("assistant", [{"type": "text", "text": "All of them are done."}])
        self.lines += ["All of them are done.", ""]

    def draw(self, status=""):
        cols, height = os.get_terminal_size()
        out = ["\x1b[?25l\x1b[H\x1b[2J"]
        rule = "─" * cols
        menu = self.menu()
        if self.config:
            screen = ["  Settings", "", *(f"  {'❯' if i == self.chosen else ' '} {name}" for i, name in enumerate(
                ["Theme            dark", "Editor mode      vim", "Auto-compact     true"])), "", "  esc to close"]
            sys.stdout.write("\x1b[?25l\x1b[H\x1b[2J" + "\r\n".join(screen))
            sys.stdout.flush()
            return
        if self.picking:
            bottom = ["▔" * cols, "  Select model", "", *(
                f"  {'❯' if i == self.chosen else ' '} {i + 1}. {name}" for i, name in enumerate(PICKER)), "",
                "  ↑/↓ to navigate · enter to save · esc to cancel"]
            place = (height, 1)
        elif self.asking:
            fence = "╌" * cols
            bottom = [rule, " Bash command", " " + WHY, "", fence, " " + self.asking, fence, "",
                      " Do you want to proceed?",
                      *(f" {' ' if i else '❯'} {i + 1}. {answer}" for i, answer in enumerate(YES_OR_NO)),
                      "", " esc to cancel"]
            # Where it has no room for all, its beginning is left out, and a row above the keys says so.
            bottom = [part for line in bottom for part in textwrap.wrap(
                line, cols, subsequent_indent="      " if ". " in line[:6] else " ", drop_whitespace=False) or [""]]
            if len(bottom) > height:
                gone = len(bottom) - height + 1
                bottom = [*bottom[gone:-1], f" ↑ {gone} more lines", bottom[-1]]
            chosen = next(at for at, line in enumerate(bottom) if line.startswith(" ❯"))
            place = (height - len(bottom) + chosen + 1, 2)
        elif self.choosing is not None:
            bottom = [rule, "  Ask · Database", "", "  Where should the invoices be kept?"]
            for i, (label, detail) in enumerate(ANSWERS):
                own = self.words if i == 2 and self.words else label
                bottom += [f"  {'❯' if i == self.choosing else ' '} {i + 1}. {own}"]
                bottom += [f"       {detail}"] if detail else []
            bottom += ["", "  ↑/↓ to navigate · enter to submit · ctrl+g to edit in Vim" if self.choosing == 2 else
                       "  ↑/↓ to navigate · enter to select · esc to cancel"]
            place = (height, 1)
        else:
            first = max(0, min(self.chosen - 2, len(menu) - 5))
            mode = "  -- INSERT -- ⏸ manual mode on" if self.insert and self.vim else "  ⏸ manual mode on"
            bottom = [f"  {'❯ ' if first + i == self.chosen else '  '}{n:<24}{d}"[:cols]
                      for i, (n, d) in enumerate(menu[first:first + 5])]
            field = self.text.split("\n")
            before = self.text[:self.at].split("\n")
            bottom += [rule, "❯\xa0" + field[0], *("  " + line for line in field[1:]), rule, mode]
            place = (height - 2 - len(field) + len(before), 3 + width(before[-1]))
        room = max(0, height - sum(rows(line, cols) for line in bottom))
        # What it does stands right over the field.
        shown, free = [], room - (3 if status else 0)
        for line in reversed(self.lines):
            free -= rows(line, cols)
            if free < 0:
                break
            shown.append(line)
        # A prompt it repeats stands on a ground of its own, across the screen.
        out += [f"\x1b[48;5;238m\x1b[K{line}\x1b[0m\r\n" if line.startswith("❯ ") else line + "\r\n"
                for line in reversed(shown)]
        if status:
            out.append(f"\x1b[{room - 1};1H{status}")
        out.append(f"\x1b[{room + 1};1H" + "\r\n".join(bottom))
        out.append(f"\x1b[{place[0]};{place[1]}H")
        if not self.asking and not self.picking and self.choosing is None:
            out.append("\x1b[?25h")
        sys.stdout.write("".join(out))
        sys.stdout.flush()

    def menu(self):
        busy = self.asking or self.picking or self.choosing is not None
        shown = self.text.startswith("/") and " " not in self.text and not busy
        return [m for m in MENU if m[0].startswith(self.text)] if shown else []

    def work(self, seconds, what):
        end = time.time() + seconds
        turn = 0
        while time.time() < end and not self.stopped:
            self.title("◐◓◑◒"[turn % 4] + " Claude Code")
            self.draw(f"\x1b[35m·\x1b[0m {what}… ({turn // 4 + 1}s · ↓ {12 + 9 * turn} tokens)")
            turn += 1
            if self.keys(0.25):
                self.draw()
        self.title("✳ Claude Code")

    def prompt(self, text):
        first, *others = text.split("\n")
        self.lines += ["❯ " + first, *("  " + line for line in others), ""]
        if text in ("/model", "/config"):
            self.picking, self.config, self.chosen = text == "/model", text == "/config", 0
            return
        self.note("user", text)
        self.stopped = False
        if text in ("ask", "ask long"):
            self.work(0.5, "Working")
            self.ask(LONG if text == "ask long" else "rm -rf target/ && cargo build --release")
            return
        if text == "choose":
            self.choosing, self.words = 0, ""
            return
        if text in ("agents", "end"):
            self.start_crew() if text == "agents" else self.end_crew()
            return
        if text in ("page", "page ja"):
            call = f"toolu_{uuid.uuid4().hex[:16]}"
            given = {"command": "npx vite", "description": "Start the site"}
            self.note("assistant", [{"type": "tool_use", "id": call, "name": "Bash", "input": given}])
            said = "VITE ready in 240 ms\n\n  ➜  Local:   http://localhost:5173/"
            self.note("user", [{"type": "tool_result", "tool_use_id": call, "content": said}])
            answer = PAGE["ja" if "ja" in text else "en"]
            self.note("assistant", [{"type": "text", "text": answer}])
            self.lines += [answer, ""]
            return
        if text == "slides":
            path = os.path.abspath("slides/index.html")
            old = open(path).read()
            new = old.replace("first draft", "second draft")
            call = f"toolu_{uuid.uuid4().hex[:16]}"
            given = {"file_path": path, "old_string": "first draft", "new_string": "second draft"}
            self.note("assistant", [{"type": "tool_use", "id": call, "name": "Edit", "input": given}])
            self.work(1, "Working")
            with open(path, "w") as file:
                file.write(new)
            self.note("user", [{"type": "tool_result", "tool_use_id": call, "content": "The file was updated."}])
            self.note("assistant", [{"type": "text", "text": "The slides are new."}])
            self.lines += ["The slides are new.", ""]
            return
        if text == "full":
            said = {"role": "assistant", "model": "opus", "content": [{"type": "text", "text": "So much."}],
                    "usage": {"input_tokens": 4, "cache_read_input_tokens": 849000, "output_tokens": 996}}
            self.note("assistant", None, message=said, requestedModel="opus[1m]")
            self.lines += ["So much.", ""]
            return
        if text == "long":
            answer = "\n".join(f"{i}. Line {i} of a long answer, with 日本語 in it." for i in range(1, 200))
        else:
            answer = ANSWER
            for name, given, result, failed in STEPS:
                call = f"toolu_{uuid.uuid4().hex[:16]}"
                self.note("assistant", [{"type": "tool_use", "id": call, "name": name, "input": given}])
                self.lines.append(f"\x1b[32m⏺\x1b[0m {name}({next(iter(given.values()))})")
                self.work(0.45, "Working")
                if self.stopped:
                    self.note("user", [{"type": "text", "text": "[Request interrupted by user]"}])
                    return
                changed = {"toolUseResult": {"filePath": os.path.abspath(given["file_path"]),
                                             "structuredPatch": PATCH}} if name == "Edit" else {}
                self.note("user", [{"type": "tool_result", "tool_use_id": call, "content": result,
                                    "is_error": failed}], **changed)
        self.note("assistant", [{"type": "text", "text": answer}])
        self.lines += [""] + answer.splitlines() + [""]

    def ask(self, command):
        """Asks whether it may run a command."""
        self.asking, self.asked = command, f"toolu_{uuid.uuid4().hex[:16]}"
        given = {"command": command, "description": WHY}
        self.note("assistant", [{"type": "tool_use", "id": self.asked, "name": "Bash", "input": given}])

    def choose(self, key):
        """A key while the question with explained answers stands there."""
        if key in ("up", "down"):
            self.choosing = (self.choosing + (1 if key == "down" else -1)) % len(ANSWERS)
        elif key == "\x1b":
            self.choosing = None
        elif self.choosing == 2 and key >= " ":
            self.words += key
        elif key in ("1", "2", "3"):
            self.choosing = int(key) - 1
        if key == "\r" or key in ("1", "2") and self.choosing is not None and not self.words:
            self.lines += [f"picked {self.words or ANSWERS[self.choosing][0]}", ""]
            self.choosing = None

    def key(self, key):
        if self.choosing is not None:
            self.choose(key)
            return
        if key in ("up", "down"):
            count = len(PICKER) if self.picking else 3 if self.config else len(self.menu())
            if count:
                self.chosen = (self.chosen + (1 if key == "down" else -1)) % count
            return
        if self.picking or self.config:
            if key in ("\r", "\x1b"):
                if self.picking and key == "\r":
                    self.lines += [f"  ⎿  Set model to {PICKER[self.chosen].split()[0]}", ""]
                self.picking = self.config = False
                self.chosen = 0
            return
        if self.asking:
            if key in ("1", "2", "3", "\r", "\x1b"):
                self.asking = None
                self.note("user", [{"type": "tool_result", "tool_use_id": self.asked, "content": "done"}])
                self.lines += [f"picked {key!r}", ""]
        elif key == "\x03":
            self.stopped = True
            self.lines += ["  ⎿  Interrupted", ""]
        elif key == "\r":
            menu = self.menu()
            text = menu[self.chosen][0] if menu else self.text
            self.text, self.at, self.chosen = "", 0, 0
            if text:
                self.prompt(text)
        elif not self.vim or self.insert:
            self.chosen = 0
            if key == "\x1b":
                self.insert, self.at = not self.vim, max(0, self.at - 1)
            elif key in ("\x7f", "\x08"):
                self.text, self.at = self.text[:max(0, self.at - 1)] + self.text[self.at:], max(0, self.at - 1)
            elif key in ("\x15", "\x17"):
                self.text, self.at = self.text[self.at:], 0
            elif key >= " " or key == "\n":
                self.text = self.text[:self.at] + key + self.text[self.at:]
                self.at += len(key)
        elif key in "iaIA":
            self.insert = True
            self.at = {"i": self.at, "a": min(len(self.text), self.at + 1), "I": 0, "A": len(self.text)}[key]
        elif key == "h":
            self.at = max(0, self.at - 1)
        elif key == "l":
            self.at = min(max(0, len(self.text) - 1), self.at + 1)
        elif key == "x":
            self.text = self.text[:self.at] + self.text[self.at + 1:]
        elif key == "D":
            self.text = self.text[:self.at]

    def keys(self, wait):
        """Reads what was typed; true when there was anything."""
        if not select.select([0], [], [], wait)[0]:
            return False
        data = os.read(0, 4096)
        with open(TYPED, "ab") as log:
            log.write(data)
        text = data.decode(errors="replace")
        # Kitty's way of writing a key, and arrows and the like, which this
        # agent has no use for.
        text = re.sub(r"\x1b\[27(;1)?u", "\x1b", text)
        text = re.sub(r"\x1b\[13;2u", "\n", text)
        for key in re.findall(r"\x1b(?:\[[0-9;?]*[A-Za-z~]|O[A-Z])|[^\x00-\x1f\x7f]|[\x00-\x1f\x7f]", text):
            if len(key) > 1:
                key = {"A": "up", "B": "down"}.get(key[-1])
            if key:
                self.key(key)
        return True

    def run(self):
        sys.stdout.write("\x1b[?1049h\x1b[?2004h")
        signal.signal(signal.SIGWINCH, lambda *_: self.draw())
        before = termios.tcgetattr(0)
        tty.setraw(0)
        try:
            self.draw()
            while True:
                if self.keys(3600):
                    self.draw()
        finally:
            termios.tcsetattr(0, termios.TCSANOW, before)
            sys.stdout.write("\x1b[?1049l")


if __name__ == "__main__" and not about_itself(sys.argv[1:]):
    Agent().run()
