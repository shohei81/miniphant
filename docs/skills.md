# Skills

A skill is a named procedure the user keeps once and every bot can follow:
how to write the weekly report, how to triage the inbox, the steps of a
release. Skills use the `SKILL.md` format and are shared by all the bots of
a hub, whatever their engine.

## Where they live

```text
<MPHANT_HOME>/skills/<name>/SKILL.md
```

`<name>` is 1 to 64 of `a-z`, `0-9`, `-` and `_`, starting with a letter or
digit. Other files in a skill's directory are left alone; only `SKILL.md`
is read. Skills are plain files: add, edit and remove them with any editor.
The hub reads them anew every turn, so a change reaches the next message.

## Format

```markdown
---
name: weekly-report
description: How to write the Friday report for the team.
---

1. Collect the merged pull requests of the week.
2. ...
```

The file starts with frontmatter between `---` lines:

- `name` (required) must equal the directory's name.
- `description` (required) says when the skill applies. A bot sees it in
  every conversation, so keep it to one sentence; more than 200 characters
  are cut off.

Values may be quoted, and continued on indented lines (`description: >`).
Other keys, such as `license`, are ignored. Everything after the
frontmatter is the procedure.

## How a bot uses them

A bot's instructions list its skills by name and description only, at most
30 of them, so prompts stay short. When a task matches one, the bot reads
the procedure:

- Bots on a provider, a remote agent the hub makes, and harnesses that take
  the hub's MCP server call the hub tool `skill_read` with the skill's
  name. The tool is offered only to a bot that has skills.
- Other harnesses read `<MPHANT_HOME>/skills/<name>/SKILL.md` themselves,
  with their own file tools.
- A saved remote agent keeps only its own tools and is not told about
  skills.

## Which bots get which

All bots get every skill unless their `bot.toml` names them:

```toml
skills = ["weekly-report", "inbox"]
```

`skills = []` gives a bot none. The list is kept when the bot's engine,
title or model changes.

`mph` chooses them without editing the file, from any paired device that
may manage bots:

```sh
mph bot skills list pal                  # what pal may use, and the skills on the hub
mph bot skills add pal inbox             # let it use inbox too
mph bot skills add pal later --force     # a skill the hub does not have yet
mph bot skills remove pal weekly-report  # stop it using weekly-report
mph bot skills none pal                  # skills = []
mph bot skills all pal                   # every skill, now and later (the default)
```

- `add` and `remove` change nothing when there is nothing to change.
- `add` refuses a name that cannot be a skill's (see [Where they
  live](#where-they-live)) and, without `--force`, one the hub has no
  readable skill for. To a bot that may use every skill it changes
  nothing.
- `remove` from a bot that may use every skill leaves it the skills the
  hub has now but those; skills added later are not given to it.
  Removing the last one leaves `skills = []`, none, not every one; `all`
  goes back to every one.
- `list` marks a chosen name the hub has no skill for.

These need a hub of protocol 16 or later; `mph` says when the hub is too
old.

The Mac, iPhone, Linux and Android apps choose them in a bot's settings
from a hub of protocol 16 or later: one switch for every skill, now and
later, and when it is off a switch for each skill the hub has. On iPhone
and Android a device paired read-only sees what the bot may follow
without the switches.

### What the list does not stop

The list decides which skills a bot is told about and which `skill_read`
gives it. It is not a sandbox. A harness that runs on the hub's machine
with its own file tools (the harnesses told to read the files
themselves, and any other that can read the user's files) can read every
`<MPHANT_HOME>/skills/<name>/SKILL.md` directly, whatever the list says.
Keep nothing in a skill that such a bot must not see.

## Limits

- A `SKILL.md` holds at most 32 KiB.
- A skill whose directory or `SKILL.md` is a link leading out of
  `<MPHANT_HOME>/skills` is refused; links inside it are followed.
- A skill that cannot be read (bad name, missing or broken frontmatter, a
  `name` other than its directory's, too large, not text) is left out of
  the list and reported in the hub's log.
