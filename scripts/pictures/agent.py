#!/usr/bin/env python3
"""The agents of the story, `agent.py claude …` and `agent.py codex …`: as
`claude`, the stand-in of the Linux app's tests (linux/test/claude.py), which
does and answers what story.py says, at once but with the times it would have
taken; as `codex`, one that is always at work."""
import json
import os
import signal
import sys
import time
import uuid

HERE = os.path.dirname(os.path.realpath(__file__))
sys.path[:0] = [HERE, os.path.join(HERE, "../../linux/test")]
sys.dont_write_bytecode = True

import claude  # noqa: E402
import story  # noqa: E402

claude.TYPED = os.devnull
claude.YES_OR_NO = story.ANSWERS
claude.MENU = [
    ("/clear", "Start a new conversation"),
    ("/compact", "Summarize the conversation so far and go on"),
    ("/context", "Show what the context holds"),
    ("/cost", "Show what this session cost"),
    ("/memory", "Edit what Claude remembers of the project"),
    ("/migrate", "Write a migration and its way back (project)"),
    ("/model", "Choose the model"),
    ("/review", "Review the changes of this branch"),
    ("/security-review", "Look for security problems in the changes"),
]
claude.PICKER = [
    "Default (recommended) ✔  Opus 5.6 · for hard work",
    "Sonnet                   Sonnet 5.6 · for everyday work",
    "Haiku                    Haiku 5 · quickest answers",
]
# Between two steps the agent thinks for so long.
THINKS = 1.6


class Agent(claude.Agent):
    def __init__(self):
        self.named = "Claude Code"
        # What is said is from a moment before the time the phone shows in the
        # pictures: of today or, earlier in the day, of yesterday.
        now = time.localtime()
        self.since = (now.tm_hour * 60 + now.tm_min - (9 * 60 + 39)) % 1440 * 60 + now.tm_sec - 40
        super().__init__()
        self.lines = []

    def note(self, kind, content, path=None, ago=0, **more):
        super().note(kind, content, path, ago + self.since, **more)

    def title(self, text):
        super().title(text.replace("Claude Code", self.named))

    def prompt(self, text):
        turn = story.TURNS.get(text)
        if not turn:
            super().prompt(text)
            return
        self.named = turn.title
        self.lines += ["❯ " + text, ""]
        ago = THINKS + sum(step.seconds + THINKS for step in turn.steps)
        self.note("user", text, ago=ago)
        for step in turn.steps:
            ago -= THINKS
            call = f"toolu_{uuid.uuid4().hex[:16]}"
            self.note("assistant", [{"type": "tool_use", "id": call, "name": step.tool, "input": step.given}], ago=ago)
            ago -= step.seconds
            changed = {"toolUseResult": {"filePath": os.path.abspath(step.given["file_path"]),
                                         "structuredPatch": step.patch}} if step.tool == "Edit" else {}
            self.note("user", [{"type": "tool_result", "tool_use_id": call, "content": step.said,
                                "is_error": step.failed}], ago=ago, **changed)
            self.lines.append(f"\x1b[32m⏺\x1b[0m {step.tool}({next(iter(step.given.values()))})")
        said = {"role": "assistant", "model": "opus", "content": [{"type": "text", "text": turn.answer}],
                "usage": {"input_tokens": 4, "cache_read_input_tokens": turn.context, "output_tokens": 412}}
        self.note("assistant", None, message=said, requestedModel="opus[1m]")
        self.lines += ["", *turn.answer.splitlines(), ""]
        self.work(1.5, "Working")
        if turn.asks:
            command, claude.WHY = turn.asks
            self.ask(command)


def codex():
    """Its screen as the hub reads it, and what it last heard of its limits."""
    if sys.argv[1:] == ["--version"]:
        print("codex-cli 0.178.0")
        return
    if sys.argv[1:2] in (["login"], ["debug"]):
        sys.exit(1)
    now = time.time()
    folder = os.path.expanduser(time.strftime("~/.codex/sessions/%Y/%m/%d"))
    os.makedirs(folder, exist_ok=True)

    def window(used, minutes):
        return {"used_percent": used, "window_minutes": minutes, "resets_at": int(now) + minutes * 36}

    lines = [
        {"type": "session_meta", "payload": {"id": str(uuid.uuid4()), "cwd": os.getcwd(), "source": "cli"}},
        {"type": "event_msg", "payload": {"type": "token_count", "info": None, "rate_limits": {
            "limit_id": "codex", "primary": window(37.0, 300), "secondary": window(21.0, 10080)}}},
    ]
    stamp = time.strftime("%Y-%m-%dT%H:%M:%S.000Z", time.gmtime(now))
    with open(f"{folder}/rollout-{time.strftime('%Y-%m-%dT%H-%M-%S')}-{uuid.uuid4()}.jsonl", "w") as file:
        file.writelines(json.dumps({"timestamp": stamp, **line}) + "\n" for line in lines)
    signal.signal(signal.SIGWINCH, lambda *_: None)
    claude.tty.setraw(0)
    turn = 0
    while True:
        # It begins once it was told something, which is all it hears.
        if claude.select.select([0], [], [], 0.2)[0] and b"\r" in os.read(0, 4096):
            turn = 1
        rows = os.get_terminal_size().lines
        title = f"{'⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏'[turn % 10]} {story.CODEX}" if turn else "Codex"
        turn += turn > 0
        sys.stdout.write(f"\x1b]0;{title}\x07\x1b[{rows - 3};1H› Ask Codex to do anything\x1b[K"
                         f"\x1b[{rows - 1};1H  gpt-6-sol high · ~/code/website\x1b[K"
                         f"\x1b[{rows};1H  {'esc to interrupt' if turn else ''}\x1b[K\x1b[{rows - 3};3H")
        sys.stdout.flush()


if __name__ == "__main__":
    if sys.argv.pop(1) == "codex":
        codex()
    elif not claude.about_itself(sys.argv[1:]):
        Agent().run()
