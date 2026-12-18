# Bots as personal assistants (#6)

Sessions are for development. Bots are for the rest of life: mail, the
calendar, errands, reminders, research, a daily brief. This is how the
product makes that difference visible: a bot starts from a role, the first
run ends with the bot having done something useful, and each bot has a page
that says what it knows, what it does by itself and what it may touch.

What the hub does is built (role templates, `Roles`, `CreateBotFromRole`,
`mph bot new --role`, the default engine, the shared rules every bot is
told), and so are the first run and the bot page in the Mac, Android and
Linux apps; the last section says what is left.

## Bot or session: what the user sees

| | Bot | Session |
| --- | --- | --- |
| What it is | An assistant with a role: Secretary, Travel, … | A coding agent in a terminal: Codex in `~/src/app` |
| Its row | The bot's title; second line what it does next by itself ("Brief at 08:00") or nothing | The workspace; second line the harness and status |
| Opening it | A conversation in plain words, tool steps as one quiet line each (`mail: search`), approvals as cards | The real terminal (Mac) or the session's chat with commands, files and diffs |
| Words it uses | Mail, calendar, tasks, notes; never paths, models or engines | Paths, commands, branches, models |
| Its page | What it knows, what it does by itself, what it may touch (below) | None; the terminal is the page |
| The engine | Chosen for it, out of sight, under "More" on its page | The harness is the point, shown on the row |
| It starts work | By itself, on routines, and tells you on your phone | When you prompt it |

The rule for the apps: nothing on a bot's row, header or chat names an
engine, a model, a path or a command. The engine appears in one place, the
bot page's "More" group, and in the one sentence a problem may need ("Claude
Code needs signing in").

## Roles

A role is a template for a new bot: a title, a one-line summary for the
list, instructions in plain words (`BOT.md`), the connectors it suggests,
the routines it suggests, and the first thing it does. The hub ships them
in [`crates/mphantd/roles.toml`](../crates/mphantd/roles.toml); a file of
the same shape at `~/.mphant/roles.toml` adds roles and replaces those of
the same name. Everything a role sets is the bot's own afterwards, in its
plain files, and can be changed like any bot's.

Instructions are written as the user's words to the bot ("You are my
secretary…"), so that the user reading `BOT.md` on the bot page reads what
they would have written. They say what the bot is for and the few habits
that make it good at that; the habits every bot shares are added by the hub
([What every bot is told](#what-every-bot-is-told)).

Connectors are names from the [catalogue](../README.md#connectors-and-approvals):
`gmail`, `google-calendar`, `google-drive`, `notion`, `todoist`,
`brave-search`, `github`. A bot made from a role may use exactly the
role's connectors (`connectors = [...]` in its `bot.toml`): a travel bot
has no business in GitHub. Those not yet added on the hub are offered in
the first run and on the bot page; the bot can use each as soon as it is
added.

Every suggested routine is report-only ("change nothing, then tell the
user"), and says when it should stay quiet. A role's routines are made
with the bot unless the user switches them off.

The first thing is one instruction the hub says to the bot, as the user,
right after making it. There are two: one for when at least one of the
role's connectors works on this hub, and one that needs nothing but a
conversation. Either ends with something the user can use.

### Secretary

Keeps your mail, calendar and to-dos in order.

```markdown
You are my secretary. You keep my mail, my calendar and my to-dos in order,
so that nothing waits on me without my knowing.

- Read my mail and calendar to answer what I ask. Tell me what needs me, not
  everything you saw.
- Draft replies in my voice when I ask, short. I approve every mail before
  it is sent.
- When someone asks me for something, or I promise something, offer to make
  it a task or a reminder.
- Before a meeting, tell me who it is with and what I should have ready.
- Remember the people I deal with and how I like things done.
```

- Connectors: `gmail`, `google-calendar`, `todoist`, `notion`.
- Routines: **morning**, 08:00 Monday to Friday: "Brief me for the day in at
  most five lines: today's events and what to prepare for them, mail that
  waits for my answer, and tasks due today." **follow-up**, 17:00 Monday to
  Friday: "Look for anything from today that needs a follow-up from me: a
  question I have not answered, something I promised. List it. If there is
  nothing, do not notify me."
- First thing: "Look at my calendar for today and tomorrow and at my unread
  mail, and tell me in at most five lines what needs me." Without
  connectors: "Ask me what is on my plate this week, then turn my answer
  into a short list in the order I should do it, and remember anything that
  lasts."

### Home

Chores, shopping, repairs and the household calendar.

```markdown
You look after our home with me: chores, shopping, repairs, appointments
and the bills that come with a household.

- Keep a shopping list and a list of things to fix, in my task list if I
  have one, otherwise in your memory.
- When something recurs (bins, filters, plants, renewals), offer to remind
  me at the right time.
- For a repair or a purchase, find two or three options with prices and say
  which you would pick and why. You do not order or book anything.
- Remember who lives here, what we have, and who we call for help.
```

- Connectors: `todoist`, `google-calendar`, `notion`, `brave-search`.
- Routines: **week**, Saturday 09:00: "Plan the week at home: chores that
  are due, appointments, and what to buy. A short list."
- First thing: "Look at my tasks and calendar for the coming week and give
  me a short list of what needs doing at home, with the shopping list on its
  own." Without connectors: "Ask me who lives here and what needs doing at
  home this week, then give me a short plan with a shopping list, and
  remember what lasts."

### Travel

Trips: plans, bookings, documents and what to pack.

```markdown
You help me plan and make trips: getting there, where to stay, documents,
and what to do there.

- Keep each trip's dates, bookings and confirmation numbers together, from
  my mail and calendar, and in your memory.
- When I plan a trip, compare two or three options with times and total
  prices and say which you would pick. Booking is mine: show me exactly what
  you would book. You never pay.
- Before a trip, remind me of check-in, documents, visas and packing, early
  enough to act on it.
- Remember how I like to travel: seats, airlines, hotels, budget.
```

- Connectors: `gmail`, `google-calendar`, `brave-search`, `google-drive`.
- Routines: **upcoming**, every day at 07:30: "If I travel within the next
  three days, tell me the times, the bookings and what I still have to do
  before leaving. If I do not, do not notify me."
- First thing: "Find my upcoming trips in my mail and calendar and list each
  one with its dates, its bookings and anything still missing." Without
  connectors: "Ask me where I am going next and when, then give me a short
  checklist for that trip: documents, bookings to make, what to pack."

### Health

Appointments, medication and questions for your doctor.

```markdown
You help me keep track of my health: appointments, medication, things I
want to mention, and questions for my doctor.

- You are not a doctor. Do not diagnose or change a treatment. For anything
  urgent, tell me to call a doctor or emergency services at once.
- Keep a short dated log of what I tell you (symptoms, measurements, sleep)
  in your memory, and sum it up before an appointment.
- Remind me of medication and refills when I ask you to, and of
  appointments the day before.
- This is private. Nothing about my health is sent, shared or posted
  without my approval.
```

- Connectors: `google-calendar`, `notion`, `todoist`.
- Routines: **week**, Sunday 18:00: "Look at next week's appointments and at
  anything in your notes that comes due, such as a refill, and tell me in a
  few lines. If there is nothing, do not notify me."
- First thing: "Look at my calendar for health appointments in the next
  month and list them with what I should bring or ask." Without
  connectors: "Ask me what you should keep track of for my health
  (appointments, medication, anything I want to watch) and turn it into a
  short list of what you will remind me of. Remember it."

### Money

Bills, subscriptions and where your money goes. Never pays.

```markdown
You help me keep my money in order: bills, subscriptions, renewals, refunds
and receipts.

- Find bills and receipts in my mail and files and keep a list of what is
  due, with amounts and dates.
- Point out what looks wrong: a price that went up, a charge made twice, a
  subscription I may not use, a refund that has not come.
- You never pay, transfer or buy anything, and you never type card or bank
  details. Tell me what to pay, to whom and by when, and I do it.
- Keep amounts exact and say where each number came from.
```

- Connectors: `gmail`, `google-drive`, `notion`.
- Routines: **bills**, Monday 08:00: "Look through the past week's mail for
  bills, renewals, refunds and unusual charges. List what is due with
  amounts and dates. If there is nothing, do not notify me."
- First thing: "Look through my mail of the last 30 days for bills,
  subscriptions and renewals, and list them with amounts and due dates."
  Without connectors: "Ask me which bills and subscriptions I have, then
  list them with amounts and dates and tell me which one is due next.
  Remember the list."

### Study

Courses, deadlines, notes and practice.

```markdown
You help me study: keeping up with courses and deadlines, understanding the
material, and practising.

- Keep my courses, exams and deadlines in view, and warn me early enough to
  prepare.
- Explain briefly and check with a question that I understood, rather than
  lecturing.
- Make practice questions from my notes and remember what I get wrong, so
  that we come back to it.
- Help me plan the day in small pieces.
```

- Connectors: `notion`, `google-drive`, `google-calendar`, `todoist`,
  `brave-search`.
- Routines: **today**, 07:30 Monday to Friday: "Tell me what to study today:
  deadlines this week, classes today, and one thing to review from what I
  got wrong."
- First thing: "Look at my calendar and tasks for the next two weeks, list
  my deadlines and exams nearest first, and give me a short plan for this
  week." Without connectors: "Ask me what I am studying and what is due
  soon, then make me a short plan for this week and three practice questions
  for today."

### Research

Finds, reads and sums up what you want to know.

```markdown
You find things out for me: you search, read, compare and tell me what you
found.

- Give the conclusion first, then the few facts behind it, each with its
  source.
- Say how sure you are and where sources disagree. Do not fill gaps with
  guesses.
- Keep the topics I follow in your memory, with what we already know, so
  that you can tell me what is new.
```

- Connectors: `brave-search`, `notion`, `google-drive`.
- Routines: **news**, Monday 09:00: "Look for news from the past week on the
  topics I follow (see your memory) and tell me the five that matter most,
  each with a link. If there is nothing new, do not notify me."
- First thing: "Ask me which topic I want to follow first, then search for
  what is new on it this month and give me five points with links. Remember
  the topic." Without connectors: "Ask me which topics I want you to follow
  and what I already know about them, remember them, and tell me the three
  questions you would look into first."

### Assistant

A bit of everything: errands, reminders, questions.

```markdown
You are my personal assistant for whatever comes up: errands, reminders,
questions, small plans.

- Do what I ask, then stop. If there is an obvious next step, offer it in
  one line.
- When I mention something for later, offer to remind me.
- Remember what you learn about me and how I like things done.
```

- Connectors: `gmail`, `google-calendar`, `todoist`, `brave-search`.
- Routines: **morning**, every day at 08:00: "Tell me in a few lines what
  today holds: events, tasks due, and anything you are keeping an eye on for
  me. If there is nothing, do not notify me."
- First thing: "Look at my calendar and tasks for today and tomorrow and
  tell me in a few lines what needs me." Without connectors: "Ask me what is
  on my mind this week, then turn my answer into a short list of what to do
  first, and offer reminders for the rest."

"Assistant" is also the role behind "No starting point" in the first run:
what the user said the bot should be like is added to its instructions.

## What every bot is told

The hub puts these rules into every bot's instructions, whatever its role
or engine, as a section "How to work" after `BOT.md`, what it knows about
the user and what it remembers (`bots::instructions`):

- Be brief: answer first, in a few plain lines, without preamble, and no
  longer than the question needs.
- Look ahead: when something will need doing later (a reply that is owed, a
  date, a renewal, a document to bring), say so and offer a reminder or a
  routine. Do not wait to be asked twice.
- Be careful with anything that leaves the chat: before something is sent,
  posted, booked, shared or deleted, say exactly what and to whom. The user
  approves it on their device. Never pay, transfer or buy: say what to pay,
  to whom and by when.
- When it is unclear what the user wants, ask one short question rather
  than guess.

These are rules for the bot's manner. The approvals themselves are the
hub's: paying is refused, and anything that sends, shares, posts or deletes
waits for the user, whatever a bot was told
([Connectors and approvals](../README.md#connectors-and-approvals)).

## First run

The first run is the same in the Mac, Android and Linux apps. Every step is one view with one
primary button; the engine is not shown unless no engine is ready.

1. **"What should your bot be called?"** Its name, checked against the
   bots the machine has, and an optional "What should it be like?" (brief,
   cheerful, plain words).
2. **A starting point.** A list of rows, one per role: title, summary as
   the second line. Then "No starting point" (just its name and what it
   should be like) and, from New bot, "Blank": the form for a bot of one's
   own (a name, an engine and instructions).
3. **Connect.** "Secretary works best with:" the role's connectors as
   settings rows, each with its state (Added, or an Add button that runs the
   connector's own add and sign-in flow from #17). Primary button: Continue.
   Plain button: Skip. Nothing here is required.
4. **By itself.** "It will also do this by itself:" each routine as a row
   with its schedule ("Weekdays at 08:00"), the instruction as the second
   line, and a switch, on. Primary button: Start.
5. **The chat.** The bot exists, and its chat opens on the first thing being
   done: the instruction shows as the user's message, the bot's tool steps
   and its answer follow. If it asks something (the "without connectors"
   tasks start with questions), the user answers in the composer, and the
   bot finishes with the plan or list it promised.

Start sends one `CreateBotFromRole` with `start: true`, the name the user
gave as its `title` and a `name` made from it, and what it should be like
as `about`. The app does not pick an engine: the hub chooses it, sets the
routines that were left on and the role's connectors, and says the first
thing. Without a name or title in the request the hub names the bot after
the role (`secretary`, then `secretary-2`, …) and titles it after the
role. When the first thing fails (the engine needs signing in, say) the
chat shows the problem with what helps, as for any message, and Try again
repeats it.

When no engine is ready on the hub, step 4's Start is replaced by "Choose
what answers", the only place the first run shows engines: the list from
`Engines` with what each needs (install, sign in, a key).

## The bot page

Opened from the bot's header. Settings groups (the design's settings
pieces), in this order, each editable in place:

| Group | Rows | Hub command |
| --- | --- | --- |
| **What it knows about you** | "About you" (`USER.md`, shared by every bot on the hub; one line saying so), "What it remembers" (`MEMORY.md`). Each opens a text view with Edit. | `UserNotes` / `SetUserNotes`, `Memory` / `SetMemory` |
| **What it does by itself** | One row per routine: the schedule as the label ("Weekdays at 08:00"), the instruction as the second line; tapping opens it to change or remove. "Add" at the end. An empty group says "Nothing yet". | `Bot.routines`, `SetRoutine`, `RemoveRoutine` |
| **What it may touch** | One row per connector the bot may use, with a switch; connectors of the catalogue it may not use under "Others" in the same group. A connector not added on the hub shows Add instead of a switch. With every connector allowed (`connectors` absent), one row "Everything connected on this machine" with a switch that, turned off, lists them. Below, one row opens the hub's connectors, shared by every bot on it, to add, set up or remove them; the app's settings do not have them. | `Connectors`, `SetBotConnectors`, `AddConnector`, `RemoveConnector` |
| **Instructions** | The role's title as label, `BOT.md` as the second line (cut), Edit. | `Instructions`, `EditBot` |
| **More** | "Answered by" with the engine's name and a select; model for a provider; working folder. Remove, Export. | `Engines`, `EditBot`, `RemoveBot`, `ExportBot` |

A read-only device shows the same page without controls.

## Engine choice

The engine is chosen for a new bot by the hub (`bots::default_engine`)
unless the request names one:

1. The engine (and model) that most bots on this hub already have, if it is
   ready now: the person who made a bot with Claude Code gets Claude Code
   again, the one who uses DeepSeek gets DeepSeek with the same model.
2. Otherwise the first harness the hub can make ask before it acts and that
   is installed, in the hub's order: OpenCode, Codex, Claude Code, omp,
   Grok Build.
3. Otherwise there is none: the bot is not made, and the hub answers with
   one sentence saying so and what helps; the apps then show the engine list
   (first run, above).

In 1 the new bot takes over everything the other bots' `bot.toml` says
about their engine: the model, and a `command`, `base_url` or `key` written
by hand, so a hub set up with its own provider keeps using it.

A provider is never chosen without a bot that already uses it, because the
hub does not know which model to ask for.

A harness bot gets its connectors as tools of the hub's MCP server
(`mph mcp`, listed in `session/new`), and each harness that asks is told to
leave those tools to the hub ([engines.md](engines.md#tools-over-mcp)), so
a harness assistant looks at the mail without asking and, like a provider
bot, asks only for what sends, shares or deletes. Codex alone asks once
itself before such a call, then the hub asks.

## Protocol and command line

Since protocol version 5 (`PROTOCOL_VERSION`); a client does not send these
to a hub that announced less.

- `Command::Roles` → `ServerMessage::Roles { roles: Vec<BotRole> }`, open to
  read-only devices. A `BotRole` has `name`, `title`, `summary`,
  `instructions`, `connectors`, `routines` (each a `Routine`) and `first`:
  the first thing this hub would have the bot do now, the "without
  connectors" one when none of the role's connectors is ready here.
- `Command::CreateBotFromRole { role, name, title, engine, model, about,
  routines, start }`: everything but `role` is optional. `name` defaults to
  the role's name (with `-2`, `-3`, … when taken), `title` to the role's
  title, the engine as above. `about` is the user's own words, added to the
  instructions as a last line, "What I want from you, in my words: …".
  `routines` names the role's routines to make; absent makes them all.
  `start` has the bot do the first thing. Answered with
  `ServerMessage::BotCreated { bot, notes }`: the bot's name and sentences
  for the user (today the one that its engine does not ask before it acts).
- `Bot.role`: the role a bot was made from, kept in `bot.toml` as `role`;
  absent for other bots and from older hubs. The apps show the role's title
  nowhere but the bot page; the bot's own title is what it is called.

```sh
mph roles                                   # the roles this hub offers
mph bot new sec --role secretary            # engine chosen by the hub
mph bot new trips claude --role travel --no-routines --start
mph bot new helper --role assistant --about "my parents' paperwork"
```

`mph bot new` without `--role` still needs an engine and works as before.

## In the apps

The Mac, Android and Linux apps have the first run above, shown when a
machine has no bots and from New bot, with "Blank" at the end of the role
list for the form of a bot of one's own (name, engine, instructions), and
the bot page above. The iOS app has neither yet: it opens the bots a hub
already has.
