"""The made-up story of the pictures in docs/images: two computers, what is
worked on there, and what is said about it. All pictures tell the same one.

Nothing here is anybody's: no name, address, account or key, and no link that
Miniphant opens.

With MPHANT_STORY=ja in the environment what people and agents say is in
Japanese (ja.py); what programs print stays as it is.
"""
import difflib
import os
from dataclasses import dataclass, field

import ja

SAID = ja.SAID if os.environ.get("MPHANT_STORY") == "ja" else {}


def said(text):
    return SAID.get(text, text)


# ── What is in the folders ───────────────────────────────────────────────

# No line is longer than a window beside a conversation is wide.
SEATS = '''import { db, sql, Taken } from "./db";

export async function hold(seat: Id, who: Id) {
  const row = await db.one(sql`
    SELECT guest FROM seats
    WHERE id = ${seat}`);
  if (row.guest) throw new Taken(seat);
  await db.run(sql`
    UPDATE seats SET guest = ${who}
    WHERE id = ${seat}`);
  return { seat, who };
}

export async function release(seat: Id) {
  await db.run(sql`
    UPDATE seats SET guest = NULL
    WHERE id = ${seat}`);
}
'''
READ_FIRST = SEATS[SEATS.index("  const row"):SEATS.index("  return {")]
HELD = '''  const held = await db.run(sql`
    UPDATE seats SET guest = ${who}
    WHERE id = ${seat} AND guest IS NULL`);
  if (!held.count) throw new Taken(seat);
'''

TESTS = '''import { expect, test } from "vitest";
import { hold, release } from "../src/seats";

test("a seat can be held again", async () => {
  await hold("14C", "ada");
  await release("14C");
  await hold("14C", "grace");
});
'''
NEW_TEST = '''
test("one of fifty gets a seat", async () => {
  const all = Array.from({ length: 50 },
    (_, i) => hold("14C", `guest-${i}`));
  const got = await Promise.allSettled(all);
  expect(won(got)).toHaveLength(1);
});
'''

# A computer, its folders with the files of the last commit, and what has
# changed since.
FOLDERS = {
    "mac-mini": {
        "bookings": (
            {
                "src/seats.ts": SEATS,
                "src/db.ts": "export class Taken extends Error {}\n",
                "test/seats.test.ts": TESTS,
                "load/evening.js": "// A Friday evening, for k6.\n",
                "package.json": '{\n  "name": "bookings",\n  "scripts": { "test": "vitest run" }\n}\n',
                "README.md": "# Bookings\n\nSeats, held and paid for.\n",
            },
            {"src/seats.ts": SEATS.replace(READ_FIRST, HELD), "test/seats.test.ts": TESTS + NEW_TEST},
        ),
        "website": ({"pricing.css": ":root { color-scheme: light; }\n"}, {}),
    },
    "studio": {
        "photo-index": ({"src/main.rs": "fn main() {}\n"}, {}),
        "backup": ({"nightly.sh": "#!/bin/sh\nset -eu\n"}, {}),
    },
}
BRANCH = {"bookings": "seats"}

# ── What is said ─────────────────────────────────────────────────────────


@dataclass
class Step:
    tool: str
    given: dict
    said: str
    seconds: float
    failed: bool = False

    @property
    def patch(self):
        """What an edit changed, as Claude Code notes it."""
        old, new = (self.given[key].splitlines() for key in ("old_string", "new_string"))
        lines = [line for line in difflib.ndiff(old, new) if line[0] != "?"]
        return [{"oldStart": 4, "oldLines": len(old), "newStart": 4, "newLines": len(new),
                 "lines": [line[0] + line[2:] for line in lines]}]


@dataclass
class Turn:
    """What the agent does and answers when it is told something."""

    title: str
    steps: list = field(default_factory=list)
    answer: str = ""
    # Then it asks whether it may run this, and what for.
    asks: tuple = ()
    # How many tokens the conversation has then.
    context: int = 0


RACE_FOUND = """\
 FAIL  test/seats.test.ts > one of fifty gets a seat
AssertionError: expected 50 to be 1

 Test Files  1 failed | 3 passed (4)
      Tests  1 failed | 12 passed (13)"""
ALL_PASS = """\
 ✓ test/refunds.test.ts (5 tests) 212ms
 ✓ test/seats.test.ts (2 tests) 341ms
 ✓ test/prices.test.ts (4 tests) 38ms
 ✓ test/mail.test.ts (2 tests) 19ms

 Test Files  4 passed (4)
      Tests  13 passed (13)
   Duration  1.84s"""
LOAD = """\
running (1m00.0s), 000/120 VUs, 14412 complete iterations
evening ✓ [ 100% ] 120 VUs  1m0s

  http_req_duration: avg=35.1ms p(95)=61.7ms max=184ms
  http_req_failed:   0.00%  0 out of 14412
  http_reqs:         14412  240.2/s"""

SOLD_TWICE = said("Seat 14C was sold twice last night. Find out how, and make sure it can't happen again.")
POOL = said("How many database connections do we need on a busy evening? Measure it, don't guess.")
PREVIEWS = said("Make the previews 640 pixels wide and build all of them again.")
BACKUP = said("Copy the photos to the NAS every night, and tell me when a copy fails.")
PRICING = said("Give the pricing page a dark theme.")

TURNS = {
    SOLD_TWICE: Turn(
        "Seat sold twice",
        [
            Step("Grep", {"pattern": "UPDATE seats"}, "src/seats.ts:9\nsrc/seats.ts:16", 0.3),
            Step("Read", {"file_path": "src/seats.ts"}, SEATS, 0.1),
            Step("Edit", {"file_path": "test/seats.test.ts", "old_string": "", "new_string": NEW_TEST.strip("\n")},
                 "The file was updated.", 0.2),
            Step("Bash", {"command": "npm test", "description": "See the new test fail"}, RACE_FOUND, 3.1, True),
            Step("Edit", {"file_path": "src/seats.ts", "old_string": READ_FIRST, "new_string": HELD},
                 "The file was updated.", 0.2),
            Step("Bash", {"command": "npm test", "description": "Run all tests"}, ALL_PASS, 2.6),
        ],
        """\
Both requests saw the seat as free before either had taken it. Now one statement does both, and only the first can win:

```sql
UPDATE seats SET guest = ${who}
WHERE id = ${seat} AND guest IS NULL
```

The new test has fifty guests ask for 14C at once: **one gets it**, the others hear that it is taken.""",
        context=62_000,
    ),
    POOL: Turn(
        "Pool size",
        [
            Step("Read", {"file_path": "src/pool.ts"}, "export const pool = new Pool({ max: 40 });", 0.1),
            Step("Bash", {"command": "k6 run load/evening.js", "description": "Play a busy evening for a minute"},
                 LOAD, 61.4),
        ],
        r"**12 are enough**, a few of them to spare; today there are 40. With $\lambda$ requests a second that "
        r"""each hold a connection for $W$ seconds,

$$L = \lambda W = 240 \times 0.035 \approx 8.4$$

are in use at a time, and the measurement agrees:

| | requests/s | time, p95 | in use |
| --- | ---: | ---: | ---: |
| a usual evening | 90 | 48 ms | 3 |
| Friday, 8 pm | 240 | 62 ms | 9 |""",
        context=41_000,
    ),
    PREVIEWS: Turn(
        "Previews",
        [
            Step("Grep", {"pattern": "PREVIEW_WIDTH"}, "src/preview.rs:12", 0.6),
            Step("Edit", {"file_path": "src/preview.rs", "old_string": "const PREVIEW_WIDTH: u32 = 1280;",
                          "new_string": "const PREVIEW_WIDTH: u32 = 640;"}, "The file was updated.", 0.1),
        ],
        "The width is one constant, now 640. What is left is to build the previews of all 18,204 photos again, "
        "in the place of the old ones.",
        asks=("cargo run --release -- previews --all --replace", "Build all previews again"),
        context=23_000,
    ),
    BACKUP: Turn(
        "Nightly copies",
        [
            Step("Write", {"file_path": "nightly.sh", "content": "#!/bin/sh\nset -eu\n"}, "The file was written.", 0.1),
            Step("Bash", {"command": "sh nightly.sh --dry-run", "description": "Try it without copying"},
                 "18204 files, 412 GB, 0 to copy", 4.2),
        ],
        "It runs at 3 every night, and a copy that fails sends you a notification.",
        context=19_000,
    ),
}
for turn in TURNS.values():
    turn.title, turn.answer = said(turn.title), said(turn.answer)
    turn.asks = tuple(map(said, turn.asks))
    for step in turn.steps:
        if "description" in step.given:
            step.given["description"] = said(step.given["description"])

# What Codex is at all the time.
CODEX = said("Dark theme")

ANSWERS = ["Yes", "Yes, and don't ask again for: cargo run",
           "No, and tell Claude what to do differently"]

# Where each session runs, in the order of the sidebar: its folder, its agent,
# and what that is told. A shell has none.
SESSIONS = {
    "mac-mini": [("bookings", "claude", SOLD_TWICE), ("bookings", "claude", POOL), ("website", "codex", PRICING),
                 ("bookings", None, None)],
    "studio": [("photo-index", "claude", PREVIEWS), ("backup", "claude", BACKUP)],
}

# What the shell runs, and what is written to Claude Code but not sent.
RUNS = "npm test"
DRAFT = said("Add a line to the changelog")
# Where the code to scan leads. The app's own would let somebody in.
CODE = "https://github.com/shohei81/miniphant"
