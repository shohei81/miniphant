<p align="center"><img src="design/icon/rounded.png" width="96" alt="Miniphant's icon: a small elephant"></p>

<h1 align="center">Miniphant</h1>

<p align="center">Claude Code, Codex and the others in one app, on every computer you own and on your phone.</p>

<p align="center">
<a href="#install"><strong>Install</strong></a> ·
<a href="docs/tour.md">Tour</a> ·
<a href="docs/keys.md">Keys</a> ·
<a href="docs/README.md">Docs</a> ·
<a href="https://github.com/shohei81/miniphant/releases">Releases</a> ·
<a href="https://shohei81.github.io/miniphant/ja/">日本語</a>
</p>

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/images/both-dark.webp">
<img src="docs/images/both-light.webp" width="900" alt="The Mac app with sessions of two machines, a conversation with Claude Code and its changes, and before it a phone that asks whether a command may run">
</picture>
</p>

You use Claude Code or Codex in a terminal. Then there are three of them, one waits
for a yes you have not seen, and you have to leave the desk. Miniphant is the app for
that: every session in one list, those that wait for you marked, and the same sessions
on your phone.

**You need** a Mac (Apple silicon) or a Linux computer that is on, with the agents and
subscriptions you have already. The computer stays awake by itself while an agent works.
At home the phone finds it on the same network; from anywhere else that takes
[Tailscale](docs/reach.md) on both, for now.

**You need not learn it.** Write, press `Enter`, answer with a click or a number; the
keys are those of any other app. If your hands know Vim, choose
[its keyboard](docs/keys.md#vims-keyboard) at the first start, and all of Miniphant works
like Neovim.

## What you get

- **You see who waits.** A question of an agent comes up as a card with the whole
  command it is about, on the computer and as a notification on the phone.
- **Every agent in one place.** You write to all of them in the same text field, and
  replies have their formulas, tables and pictures drawn. Each still runs in its own
  interface, in a real terminal, one key away.
- **You see what they make.** A page an agent serves, or slides it wrote, open beside the
  conversation: on the Mac, and on a phone with Android, whichever computer they run on.
  One click puts the page's picture into your message, to say what should change.
- **Sessions that go on.** A small hub on each computer keeps them. Close the app,
  update it, restart the hub: nothing stops. Restart the computer: they come back where
  they stood, each agent with its conversation.
- **All your computers in one window.** Nearby, over Tailscale or over SSH. Add one
  once, and all your devices have it.
- **Your phone.** Read a session as a conversation, answer from the notification,
  start the next one.
- **Your subscriptions.** It drives the agents you are signed in to, and shows what
  is left of each limit.
- **Nobody in between.** No account, no server of ours: your devices talk to your
  computers directly, [encrypted from end to end](docs/security.md).
- **Keys as you like them.** The standard ones or Vim's, with modes, splits, `:`, a
  leader key, jumps and marks. Every key can be yours.

## Supported agents

Whatever runs in a terminal runs in Miniphant. These also open as conversations:

<p>
<a href="https://claude.com/product/claude-code"><kbd><img src="docs/images/agents/claude.svg" width="16" valign="middle" alt=""> Claude Code</kbd></a> &nbsp;
<a href="https://developers.openai.com/codex/cli"><kbd><img src="docs/images/agents/codex.svg" width="16" valign="middle" alt=""> Codex</kbd></a> &nbsp;
<a href="https://omp.sh"><kbd><img src="docs/images/agents/omp.svg" width="16" valign="middle" alt=""> omp</kbd></a> &nbsp;
<a href="https://opencode.ai"><kbd><img src="docs/images/agents/opencode.svg" width="16" valign="middle" alt=""> OpenCode</kbd></a> &nbsp;
<a href="https://pi.dev"><kbd><img src="docs/images/agents/pi.svg" width="16" valign="middle" alt=""> Pi</kbd></a> &nbsp;
<a href="https://x.ai/cli"><kbd><img src="docs/images/agents/grok.svg" width="16" valign="middle" alt=""> Grok Build</kbd></a> &nbsp;
<a href="https://antigravity.google"><kbd><img src="docs/images/agents/agy.svg" width="16" valign="middle" alt=""> Antigravity</kbd></a>
</p>

and these start with a key, in their own terminal:

<p>
<a href="https://github.com/google-gemini/gemini-cli"><kbd><img src="docs/images/agents/gemini.svg" width="16" valign="middle" alt=""> Gemini CLI</kbd></a> &nbsp;
<a href="https://docs.github.com/en/copilot/how-tos/set-up/install-copilot-cli"><kbd><img src="docs/images/agents/copilot.svg" width="16" valign="middle" alt=""> GitHub Copilot</kbd></a> &nbsp;
<a href="https://cursor.com/cli"><kbd><img src="docs/images/agents/cursor.svg" width="16" valign="middle" alt=""> Cursor</kbd></a> &nbsp;
<a href="https://ampcode.com"><kbd><img src="docs/images/agents/amp.svg" width="16" valign="middle" alt=""> Amp</kbd></a>
</p>

[What works with which](docs/agents.md).

## Install

On a **Mac** (Apple silicon, macOS 14 or later) or **Linux** (x86_64, arm64):

```sh
curl -fsSL https://shohei81.github.io/miniphant/install.sh | sh
```

Open Miniphant, turn on **Run agents on this Mac**, click **Start** and choose a
folder.

| Or | |
| --- | --- |
| With Homebrew | `brew trust --tap shohei81/tap`<br>`brew install --cask shohei81/tap/miniphant-app` |
| On a server, the hub alone | `curl -fsSL https://shohei81.github.io/miniphant/install.sh \| sh -s -- --no-app` |
| Android 8 or later | [Google Play, as a tester, or the APK](https://shohei81.github.io/miniphant/#phone) |
| iPhone or iPad, iOS 17 or later | [Through AltStore](https://shohei81.github.io/miniphant/#iphone), with a free Apple account |

**Add a phone** in the sidebar shows a code that lets your phone in, and *Add a machine*
in the menu another computer. [docs/install.md](docs/install.md) goes step by step.

Miniphant is young, and its releases are pre-releases.
[Say what breaks](https://github.com/shohei81/miniphant/issues); `mph doctor` writes
the report.

## The first ten keys

`Enter` sends, `Esc` stops the agent, and letters are always text.

| | On a Mac | On Linux | With Vim's keyboard |
| --- | --- | --- | --- |
| Start an agent in a folder | `⌘N` | `Ctrl+Shift+N` | `Space` `a` `n` |
| The next session that waits for you | `⌘J` | `Ctrl+Shift+J` | `Space` `a` `a` |
| Find a session | `⌘K` | `Ctrl+Shift+K` | `Space` `f` `b` |
| What the agent changed | `⇧⌘G` | `Ctrl+Shift+G` | `Space` `g` `d` |
| Out of what you opened | `Esc` | `Esc` | `q`, `Ctrl-o` |
| Another window to the right | `⌘D` | `Ctrl+Shift+O` | `Ctrl-w` `v` |
| Go to a window | `⌥⌘` and an arrow | `Alt+Shift` and an arrow | `Ctrl-h` `Ctrl-j` `Ctrl-k` `Ctrl-l` |
| A shell in the same folder | `⌥⌘N` | `Ctrl+Alt+N` | `Space` `t` `t` |
| Every command | `⇧⌘P` | `Ctrl+Shift+P` | `:` |
| Every key | `F1` | `F1` | `g?` |

## Documentation

- [A tour](docs/tour.md)
- [Installing and connecting](docs/install.md)
- [Keys, commands and the configuration file](docs/keys.md)
- [On the phone](docs/phone.md)
- [The command line, `mph`](docs/cli.md)
- [Security](docs/security.md)

[All of it](docs/README.md), with how Miniphant is made.

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) says how to build it from source and what a
change has to pass.

## License

[Apache-2.0](LICENSE). The agents' names and marks belong to their owners, who
neither made nor endorse Miniphant.
