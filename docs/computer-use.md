# Computer use for bots (#10)

Many things a personal assistant should do have no API: a form on a
website, a booking page, a desktop app. A bot has to see a screen and act
on it. This is the design. Milestone 1 is built in the hub, `mph` and the
client core ([as built](#milestone-1-as-built), #37); the apps and the
later milestones are not.

## What it has to do

From the issue, and from how Miniphant already works:

1. **One tool interface for every engine.** A harness (OpenCode, Codex,
   Claude Code, omp, …, reached over ACP) and a provider (a model behind an
   OpenAI-compatible chat completions API, with the hub running the tool
   loop) get the same tools. A text-only model (DeepSeek, GLM) must be able
   to use them too: the provider engine sends no images today
   (`Capabilities::images` is false, [engines.md](engines.md#capabilities)).
2. **The hub's approvals hold.** Paying is refused; sending, sharing,
   posting, publishing and deleting wait for the user; everything passes the
   one place in the hub where app calls are judged (`Hub::app_call`). A
   bot cannot answer an approval.
3. **Watch, take over, stop, from any device.** Devices talk only to the
   hub, over the pinned TLS connection they already have. The hub may run
   on a Linux machine with no screen.
4. **Isolation.** The bot works in a browser profile of its own, not the
   user's, unless the user chooses otherwise. Credentials stay out of the
   bot's reach: the user signs in to a site; the bot does not type the
   password.

## Candidates

### A browser over CDP, driven through Playwright MCP

[Playwright MCP](https://github.com/microsoft/playwright-mcp) (Microsoft,
Apache-2.0; `@playwright/mcp` 0.0.87 on npm on 2026-12-11) is an MCP server
whose tools drive a Chromium, Firefox or WebKit browser.

- **Text first.** It works from accessibility snapshots, not pixels: every
  action returns a tree of the page's elements with refs (`- textbox "What
  needs to be done?" [ref=e5]`), and tools act on a ref
  ([Snapshots](https://playwright.dev/mcp/snapshots)). "Vision model: not
  required". Coordinate tools exist as an opt-in capability (`--caps=vision`:
  `browser_mouse_click_xy` and others,
  [Capabilities](https://playwright.dev/mcp/capabilities)).
  `--snapshot-boxes` adds each element's box to the snapshot.
- **Tools.** The always-on core: `browser_navigate`, `browser_snapshot`,
  `browser_find`, `browser_click`, `browser_type`, `browser_fill_form`,
  `browser_select_option`, `browser_press_key`, `browser_file_upload`,
  `browser_take_screenshot`, `browser_tabs`, `browser_handle_dialog`, and
  also `browser_evaluate` and `browser_run_code_unsafe`, which run arbitrary
  JavaScript or Playwright code and "cannot be disabled" as part of core
  ([Capabilities](https://playwright.dev/mcp/capabilities)). Cookie and
  storage tools are a separate capability, off by default.
- **Profiles.** Persistent by default (a profile directory per workspace),
  `--user-data-dir` to choose it, `--isolated` for an in-memory profile,
  `--storage-state` to load saved cookies
  ([Profile & State](https://playwright.dev/mcp/configuration/user-profile)).
  `--cdp-endpoint` attaches to a browser someone else started; `--extension`
  attaches to the user's own running Chrome or Edge through the "Playwright
  Extension", limited to the tabs the user hands it
  ([README](https://github.com/microsoft/playwright-mcp/blob/main/README.md)).
- **Secrets.** `--secrets` replaces known values in tool responses, "a
  convenience and not a security feature" (README).
- **Gaps.** It does not stream the screen to anyone, has no notion of
  approvals, and cannot hand control to a person. `--allowed-origins` and
  `--blocked-origins` "do not serve as a security boundary" (README). It is
  0.0.x: tool names and flags still change.

Close relative: [Chrome DevTools MCP](https://github.com/ChromeDevTools/chrome-devtools-mcp)
(Google, Apache-2.0, 1.16.0), the same idea with debugging tools first. Its
interaction tools are a subset of Playwright MCP's, so it adds nothing here.

What CDP itself gives the hub, beside any MCP server: `Page.startScreencast`
sends compressed frames of the page as it changes, each acknowledged with
`Page.screencastFrameAck` before the next comes, in headless Chrome too;
`Input.dispatchMouseEvent`, `Input.dispatchKeyEvent` and `Input.insertText`
put input into the page ([Page](https://chromedevtools.github.io/devtools-protocol/tot/Page/),
[Input](https://chromedevtools.github.io/devtools-protocol/tot/Input/)).
Chrome takes several CDP clients on one browser at once.

### cua-driver

[Cua Driver](https://cua.ai/docs/cua-driver) (trycua, MIT, pre-release) is
a computer-use driver for the desktop: "background computer-use driver for
any agent on macOS, Windows, and Linux". It speaks MCP over stdio
(`cua-driver mcp`), a CLI (`cua-driver call <tool>`) and an SDK
([How Cua Driver works](https://cua.ai/docs/cua-driver/concepts/how-cua-driver-works)).

- **Observation.** `get_window_state` returns a window's accessibility tree
  and a screenshot in one call; actions name an element token from that
  tree, or a pixel in that screenshot.
- **Background input.** By default it does not raise the window, move the
  real pointer or change the frontmost app; the agent gets its own cursor.
  It reports whether an action was confirmed (read back through
  accessibility) or only delivered. "All sessions still share one screen,
  keyboard, and focus, and native input is admitted one action at a time."
- **Browsers.** Its `browser_*` tools act on Chromium pages over CDP, bound
  to a native window. `browser_prepare` with `isolated_new` starts a
  driver-owned Chromium profile that "never touches the person's profile";
  attaching to a logged-in profile needs an explicit grant
  ([Drive a browser](https://cua.ai/docs/cua-driver/guides/browsers),
  [Set permissions](https://cua.ai/docs/cua-driver/guides/permissions)).
- **Permissions.** Modes fixed by whoever starts it, which an agent cannot
  widen: `standard`, `bounded` (deny by default outside a capability
  manifest that lists apps by bundle id, file roots and clipboard use) and
  `unrestricted`. Input that would land on a macOS security prompt is
  refused ([Set permissions](https://cua.ai/docs/cua-driver/guides/permissions)).
- **Platforms.** Supported on Windows and macOS, on Linux X11 with toolkit
  limits, on Wayland compositor by compositor
  ([Platform support](https://cua.ai/docs/cua-driver/concepts/platform-support)).
  On macOS it needs Accessibility and Screen Recording granted to
  `CuaDriver.app`, and a logged-in desktop session everywhere
  ([Quickstart](https://cua.ai/docs/cua-driver/quickstart)).
- **Gaps for us.** It drives the user's own desktop: the screen, the
  keyboard focus and every app the user has open. A hub on a server has no
  desktop. It streams nothing to other devices. Its optional perception
  extension is AGPL-3.0 (we would not use it).

### The models' own computer-use tools

Three vendors ship a computer-use tool in their own API. In all three the
model only proposes actions; the application runs them in an environment it
provides, and returns screenshots.

| Vendor | Tool | API | What the app must still do |
| --- | --- | --- | --- |
| Anthropic | `computer_toolset_20260801` (17 member tools: `screenshot`, `left_click`, `type`, `zoom`, …), and `browser_toolset_20260801` (27 members: `navigate`, `read_page`, `left_click`, …, from the accessibility tree and screenshots) | Messages API, client tools ([computer use](https://platform.claude.com/docs/en/agents-and-tools/tool-use/computer-use-tool), [browser use](https://platform.claude.com/docs/en/agents-and-tools/tool-use/browser-use-tool)) | Run every action; run batches in order and stop at the first failure; confirm consequential actions "before each block runs, because a batch can complete a multistep action within one turn". Classifiers flag prompt injection in screenshots. |
| OpenAI | `{"type": "computer"}` | Responses API, `computer_call` items with `pending_safety_checks` the app must acknowledge ([computer use](https://developers.openai.com/api/docs/guides/tools-computer-use)) | Provide the browser or desktop; handle the safety checks with a human. |
| Google | Computer Use tool | Gemini API, function calls in a 1000 × 1000 normalized grid, each with an optional `safety_decision` of `require_confirmation` ([computer use](https://ai.google.dev/gemini-api/docs/computer-use)) | Scale coordinates, run the action (their sample uses Playwright), ask the user where required. |

- **Fit.** None of them is reachable through the API every provider bot
  uses today (OpenAI-compatible chat completions), and none through ACP,
  so a harness bot cannot be offered them. Each is shaped differently.
  They need a vision model and send a screenshot after most steps.
- **What they bring.** Models trained for exactly this loop, and vendor
  safety signals that map naturally onto approvals.

## Comparison

| | Playwright MCP on a hub-owned browser | cua-driver | Models' own tools |
| --- | --- | --- | --- |
| Every engine through one interface | yes: it is an MCP server, which the hub already proxies for connectors | yes for the same reason, but needs a desktop | no: one per vendor, none over chat completions or ACP |
| Text-only models | yes (snapshots) | partly (accessibility tree; pixels for the rest) | no |
| Hub on a server without a screen | yes (headless Chromium) | no | the environment is ours either way |
| Watch and take over from a phone | through the hub's own CDP connection: screencast and input | nothing built in; the desktop is the user's own | ours to build either way |
| Isolation from the user's profile | own profile directory per bot | `isolated_new` browser; the desktop itself is shared | ours to build |
| What each action is, for approvals | element role and name from the snapshot | element role and name from the tree | pixel coordinates; the vendor's safety flag |
| Desktop apps | no | yes | yes, given a desktop |
| Maturity | 0.0.x, Microsoft, widely used | pre-release | stable APIs, differing per vendor |

## Choice for the first milestone

**A Chromium that the hub starts and owns per bot, driven by Playwright MCP
over CDP, offered as a built-in connector named `browser`.**

- It is the only candidate every engine can use today, text-only models
  included, because it is an MCP server and the hub already runs MCP
  servers for connectors and judges every call to them.
- The hub holds its own CDP connection to the same browser, which is what
  makes watching and taking over from any device possible, and works on a
  headless Linux hub.
- A profile per bot that the hub created is isolation by construction.
- The web is where most no-API tasks are (forms, bookings, accounts).

cua-driver is the desktop step (milestone 4); the models' own tools are a
later optimisation for providers whose native API the hub speaks
(milestone 5). Both reuse what milestone 1 builds: the approval rules for
screen actions, the watch and takeover protocol, and the isolation rules.

## Milestone 1 in detail

### The browser

- Started by the hub when a bot first calls a `browser` tool, and stopped
  after 15 idle minutes like an engine. Chrome, Edge or Chromium found on the
  hub's machine, else Playwright's Chromium (`npx playwright install
  chromium`), named in `mph connectors` as what `browser` requires.
  Headless unless the hub's machine has a display and the user asked to see
  it there.
- Profile: `<home>/browsers/<bot>/`, owner-only, created by the hub. It is
  outside the bot's own directory, so an export never contains it and a
  harness does not work in it. Kept between runs, so a site the user signed
  in to stays signed in; `mph bot browser <bot> --forget` deletes it.
  Started with `--use-mock-keychain` on macOS and `--password-store=basic`
  on Linux so it never touches the system keychain, with extensions,
  sync and background networking off.
- CDP: the hub starts the browser with `--remote-debugging-pipe` and keeps
  the pipe. Playwright MCP gets `--cdp-endpoint ws://127.0.0.1:<port>/<token>`,
  a WebSocket the hub serves on a random loopback port with a 256-bit token
  in the path, which forwards to the pipe and refuses any other path. A
  plain `--remote-debugging-port` would let any local user who finds the
  port drive a browser that is signed in to the user's sites.
- Playwright MCP is pinned to a version the hub was tested with, started
  with `--cdp-endpoint`, `--snapshot-boxes` and `--image-responses omit`
  for every engine (the hub's tool path carries text only). `--caps=vision`
  is never given (Server flags, below).

### One interface

- **Provider bots** get the tools like any connector's, `browser__<tool>`,
  from `Hub::tools_for_models`.
- **Harness bots** get them as MCP tools of their own: the hub lists
  `mph mcp` as a stdio MCP server in `session/new` (ACP requires every
  agent to support stdio MCP servers,
  [session setup](https://agentclientprotocol.com/protocol/session-setup)).
  `mph mcp`, run as the bot's device, serves the tools of the connectors
  the bot may use and forwards each call to the hub, where it is judged
  like `mph app call`. This part is built (#36): harness bots have their
  connectors and the hub's own tools as real tools, and how each harness
  takes them, and is told not to ask again, is in
  [engines.md](engines.md#tools-over-mcp). A `browser` connector's tools
  arrive the same way.
- `mph app call browser <tool> '<json>'` keeps working for a harness that
  takes no MCP servers.
- The bot's per-bot connector list decides whether it has `browser` at
  all; a new bot made from a role that needs it lists it (see
  [assistant.md](assistant.md)).

### Approvals for screen actions

A browser tool's name says nothing about what a click does, so the rule
"sends, shares, posts, publishes, deletes: ask" is applied to the element
acted on, which the hub knows: it sees every snapshot pass through on its
way to the bot and keeps the latest per tab, with each ref's role, name,
form and box. Coordinate tools (`browser_mouse_click_xy` and the others of
`--caps=vision`) are not given and, like any tool the hub does not know,
refused.

| Action | What happens |
| --- | --- |
| `browser_evaluate`, `browser_run_code_unsafe`, cookie and storage tools, any tool the hub does not know | Refused: arbitrary code or state would go around every rule below. |
| Typing into a password field, or a field for a card number, security code or bank account (`autocomplete="cc-*"`, `type="password"`, IBAN patterns) | Refused. The user types those during a takeover. |
| A click or Enter on an element named like paying (`pay`, `buy`, `purchase`, `checkout`, `place order`, `subscribe`, `donate`, `top up`, in the languages the hub knows), or any action on a known payment page (card forms of payment providers, a page that asks for a card) | Refused. The bot is told to hand it to the user. No setting changes this. |
| Submitting a form (a click on its submit button, Enter in one of its fields), a click on an element named like sending, posting, sharing, booking, signing, deleting or cancelling, `browser_file_upload` | Waits for the user's approval: the page's address, the element's name, what was typed into the form (password fields as `•••`), and a picture of the page with the element marked. |
| Navigating, reading, scrolling, typing into a field, choosing an option, a click on anything else | Runs at once. |

A refused or denied action is final for the turn, as with connectors. The
words lists are data in the hub, tested against real pages. What this does
not catch: an outward action behind an element whose name says nothing and
that is not a form submission (a "Continue" link that books). The bot is
told the rule so it says what such a step does, and the user can watch;
milestone 2 lets the user mark a site "ask before every click".

### Watching, taking over, stopping

New commands, gated by protocol version like any other:

| Command | What it does | Who may |
| --- | --- | --- |
| `WatchBrowser { bot }` | The hub starts `Page.startScreencast` on the bot's active tab (JPEG, at most 1280 px wide) and sends each frame as one binary message after a `BrowserFrame { bot, seq, width, height, url, title }`, as call audio and archive pieces are sent today. The next frame is taken only after the device's `FrameSeen { bot, seq }`, so a slow phone gets fewer frames, never a queue. | any device, read-only ones too |
| `LeaveBrowser { bot }` | Stops the frames for this connection. The screencast stops when nobody watches. | any device |
| `TakeOver { bot }` | The user has the browser: the bot's browser calls wait (the bot is told the user is using the browser) until `HandBack`, the device's connection ends, or 15 minutes pass. The chat gets one line naming the device, such as "pixel took over the browser", which reads right on every device, the one that took over included. | control devices |
| `BrowserInput { bot, input }` | Pointer, wheel, key and text input in frame coordinates, put into the page with CDP `Input.*`. Only from the device that took over. | that device |
| `HandBack { bot }` | The bot may go on; its next snapshot shows what the user did. | that device |
| `Stop { bot }` (exists) | Ends the turn; a takeover stays until handed back. | control devices |

The chat shows browser steps as tool steps (`browser: open
booking.example`); while a bot uses the browser, its chat offers Watch.
Taking over is how the user signs in to a site for the bot, enters a card
number, or solves a captcha. Frames are not stored.

### Done when (milestone 1)

- A provider bot and a harness bot each complete the same scripted task on
  a local test site (find an item, fill a form, stop at the submit) through
  the same tools; a text-only scripted model does it from snapshots alone.
- Submitting the form waits for approval with the page, element and typed
  values; a pay button and a card field are refused; `browser_evaluate` is
  refused.
- `mph` can watch (frames saved as files) and take over a running browser;
  a read-only device can watch and not take over.
- The bot's profile is under `<home>/browsers/<bot>/`, is not in an export,
  and the CDP endpoint refuses a connection without the token.

## Milestone 1 as built

Where the build differs from the plan above, or settles what it left open.

- **Pieces.** `crates/mphantd/src/browser.rs` runs each bot's browser and
  its server, `cdp.rs` the pipe and the endpoint, `screen.rs` the rules;
  the word lists and payment sites are data in
  `crates/mphantd/screen.toml`. The connector is in the built-in catalogue
  as `browser`, pinned to `@playwright/mcp@0.0.87`, and added like any
  other (`mph connector add browser`).
- **Finding the browser.** `MPHANT_BROWSER` if set, else Chrome, Chromium
  or Edge where they are installed (`/Applications` and `~/Applications`
  on macOS, `PATH` elsewhere), else the newest Chromium in Playwright's
  cache (`PLAYWRIGHT_BROWSERS_PATH`, `~/Library/Caches/ms-playwright`,
  `~/.cache/ms-playwright`). The hub downloads nothing itself: a missing
  browser makes `mph connector check browser` and every call say "Browser
  needs Chrome, Edge or Chromium on the machine Miniphant runs on. Install
  one there, or run `npx playwright install chromium`." A missing Node.js
  shows as "`npx` is not installed", as for any connector. The catalogue's
  `requires` names both.
- **When it runs.** Playwright MCP starts per bot when the bot's tools are
  listed (a provider's turn, `mph mcp`); it does not touch the browser
  until a call. The browser starts at the bot's first browser call, or when
  a device takes it over. Both close after 15 minutes without a call,
  unless watched or held, and with the bot (removal, replacement by an
  import, `ForgetBrowser`). A browser that dies takes its server along; the
  next call starts both.
- **Profile.** `<home>/browsers/<bot>/profile` is Chromium's user data
  directory and `<home>/browsers/<bot>/files` is Playwright MCP's working
  and output directory (snapshots, at most 50 MB). Both are owner-only.
  Playwright MCP uses the browser's default context, so cookies persist.
  Always headless: showing it on the hub's screen is not built.
- **Server flags.** `--cdp-endpoint`, `--snapshot-boxes`, `--image-responses
  omit` (the hub's tool path carries text only, for every engine), and
  also `--no-webmcp` (0.0.87 exposes tools that pages register, which would
  go around the rules), `--codegen none`, `--output-dir`. `--caps=vision`
  is never given, so coordinate tools do not exist.
- **Snapshots.** In 0.0.87 only `browser_snapshot` answers with the
  snapshot inline; other actions write it to a file in the output
  directory and link it. The hub reads that file (only inside the bot's
  files directory) to keep its view of the page.
- **Elements.** A tool must name its element by a ref of the snapshot
  (`e5`, `f1e5`); a selector is refused, since the hub could not tell what
  it matches. Besides the snapshot's role and name, the hub asks the page
  itself through its own session, in an isolated world the page's scripts
  cannot change: it finds the elements with that role and name
  (`Accessibility.queryAXTree`) and reads their type, `autocomplete`,
  form, whether they submit it, and what the form holds. Where that fails
  the rules go by the snapshot alone and are stricter (Enter in any text
  field asks).
- **Rules, settled.** A field is secret by its name, `type="password"`,
  an `autocomplete` of `cc-*` or `*-password`, or its attributes; text that
  is a card number (Luhn) or an IBAN (mod 97) is refused in any field. A
  page whose snapshot has a card or bank field, whose host or any frame's
  host is a payment site, is not acted on, but may be read and left. A
  form sent with GET that is a search, or has one text field, is a lookup
  and is not asked about. `javascript:` and other non-web addresses are
  refused, as are `browser_network_request` (it shows request headers,
  cookies included) and every tool the hub does not know; those are not
  even listed to the bot. Accepting a page's dialog and uploading files
  ask. The connector's own `ask` and `refuse` lists apply on top. The bot's
  instructions state the rules.
- **Approvals.** Title `browser: Submit "Request a quote" on <host>`; the
  detail has the page's address, the element and the form's fields
  (password and card fields as `•••`).
- **Approval pictures.** A browser approval also carries
  `Approval::picture` (`ApprovalPicture { jpeg, width, height }`, the JPEG
  in base64): the bot's tab as it is when the hub asks, with the element
  the action decides on marked by a red box. That element is the one of the
  last click or Enter (what sends), else of the last act; the hub finds it
  by role and name (`Accessibility.queryAXTree`), and of several alike
  takes the one nearest the box the snapshot gave its ref, else the first
  in view, scrolling it into view if none is. The mark is drawn by the
  browser's own overlay (`Overlay.highlightRect`, 4 px around the
  element's border box), which the page's scripts can neither see nor
  change, and taken off right after `Page.captureScreenshot`. The picture
  is the viewport only, at most 800 px wide, JPEG at quality 70, then 45,
  then smaller at 40, and at most 96 KiB (`MAX_APPROVAL_PICTURE_BYTES`);
  one that does not fit is left out. A list of approvals carries at most
  512 KiB of pictures: the oldest keep theirs, newer ones go without until
  some are answered. An action with no element (uploading, accepting a
  dialog) shows the page unmarked.
- **Never pictured.** A page whose host or any frame's host is a payment
  site, or whose snapshot has a card or bank field (such a page is not
  acted on anyway, so it never asks); a tab that no longer shows the page
  the bot was judged on; and anything when the picture fails or takes over
  5 seconds. The approval then goes out without a picture, with the same
  title and detail. Pictures are not stored: they live only as long as the
  approval waits. The field is optional both ways, so older devices ignore
  it and older hubs send none; it needs no new protocol version.
- **Endpoint.** One client at a time; a new one replaces the old, whose
  sessions are detached. A client only sees and uses its own sessions; the
  hub's session is refused to it.
- **Protocol 9.** `WatchBrowser`, `LeaveBrowser`, `FrameSeen`, `TakeOver`,
  `BrowserInput` (pointer, wheel, key, text, and `navigate` to an http(s)
  address, which a sign-in needs), `HandBack`, `ForgetBrowser`;
  `BrowserFrame { bot, seq, width, height, url, title, bytes }` before each
  JPEG, `BrowserClosed { bot }`, and `Bot::browser` while it is open. A
  connection watches one browser at a time. The hub acknowledges the
  browser's frames at once and keeps the newest; each connection gets the
  newest after its `FrameSeen`. The client core reports frames and their
  end to its observer, and the FFI has `watch_browser` with a
  `BrowserListener`, `frame_seen`, `leave_browser`, `take_over`,
  `browser_input`, `hand_back` and `forget_browser`.
- **`mph`.** `mph bot browser <bot> --watch <dir> [--frames N]` saves each
  frame as a file; `--take-over` reads `click X Y`, `type TEXT`, `key
  KEY`, `scroll X Y DY` and `open URL` lines and hands back at the end of
  its input; `--forget` deletes the profile.
- **Tests.** `cargo test -p mphantd --test hub browser::` runs the rules,
  the approval picture (marked before the screenshot and unmarked after,
  scaled to 800 px, left out when the screenshot fails), the endpoint,
  watching and taking over against a scripted Playwright MCP
  and a scripted Chromium (the stand-ins `playwright` and `chrome` in
  `crates/mphantd/tests/fakes`), and
  the scripted task: a text-only scripted model behind chat completions
  reads the page, types a name and clicks "Request a quote", which waits
  for approval. `cargo test -p mphant --test mcp` has a scripted harness do
  the same through the real `mph mcp`. `browser::real` (ignored; run with
  `--ignored`) runs the real Playwright MCP 0.0.87 and a headless Chrome
  against a local page: a read, a refusal on a field marked `cc-csc`, an
  approval on submit with the typed name, a refusal on a card field and a
  pay button, a frame to a watching device, and a take-over whose typing
  the bot then sees.
- **Export.** The profile is outside the bot's directory, so an export
  cannot contain it; no test checks an archive for it.

### What the apps do (milestone 2)

- Show Watch in a bot's chat while `Bot::browser` is true; on Watch, call
  `watch_browser` with a listener, draw each JPEG, call `frame_seen` with
  its `seq` once drawn, and `leave_browser` when the view closes. Watch
  again after a reconnection (`closed` is called when it is lost).
- Offer Take over on control devices only (`Machine::control`), call
  `take_over`, then turn taps, drags, scrolls and the keyboard into
  `browser_input` in the frame's pixel coordinates (scale from the view
  to `BrowserFrame::width`/`height`), with an address field for
  `Navigate`; Hand back calls `hand_back`. Show the chat line "You took
  over the browser."
- Show browser approvals like other approvals, with `Approval::picture`
  when there is one (the mark is already drawn in it). Built on Mac,
  iPhone, Linux and Android: the card draws the JPEG when it decodes and
  shows nothing in its place when it does not.
- Offer "Forget this browser" (`forget_browser`) in a bot's settings, and
  "Sign in to a site for this bot" as a take-over started by the user.
- Check the hub's protocol (9) before offering any of it; older hubs refuse
  these commands with "too old".

## Later milestones

2. **Apps.** Watch, take over, hand back and stop on Mac, Android and Linux;
   the approval card with the page picture; per site "ask before every
   click"; "sign in to a site for this bot" as a takeover started by the
   user.
3. **The user's own browser, by choice.** Playwright MCP's `--extension`
   with the Playwright Extension in the user's Chrome or Edge: the bot gets
   only the tabs the user hands it, on the machine the hub runs on. Off by
   default, per bot, said plainly where it is switched on.
4. **Desktop apps through cua-driver**, on a hub whose machine has a desktop
   and where the user installed and granted it. The hub starts `cua-driver
   mcp` in `bounded` mode with a capability manifest made from the apps the
   user chose for the bot, so the driver itself refuses everything else;
   approvals use the same element rules (the accessibility tree has roles
   and names); watching streams the bot's window from `get_window_state`
   screenshots through the same frames protocol. The desktop is the user's
   own, so it is off by default and the app says so. A virtual machine per
   bot (cua's Lume on macOS) is the isolated variant.
5. **The models' own tools** for providers whose native API the hub speaks
   (Anthropic Messages, OpenAI Responses, Gemini): their actions are run
   against the same browser through CDP input, every action passes the same
   rules, and `pending_safety_checks` or `require_confirmation` becomes an
   approval as well.

## Open questions

- How often the element rules ask on ordinary sites, and how often they
  miss; to be measured on real tasks before milestone 2.
- Whether a harness asks a second time for MCP tools in its asking mode,
  per harness; if it does, the hub can tell it the hub's tools are allowed
  where the harness has a setting for that (Claude Code's
  `permissions.allow` for `mcp__mph__*`), never more.
- A harness runs with the user's rights on the hub's machine: it can read
  the bot's browser profile, like any other file of the user's. Isolation
  here keeps the bot out of the user's own signed-in browser, not a harness
  out of the user's files ([Security](../README.md#security)).
