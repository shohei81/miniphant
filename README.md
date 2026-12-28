<p align="center"><img src="design/icon/rounded.png" width="96" alt="Miniphant's icon: a small elephant"></p>

<h1 align="center">Miniphant</h1>

<p align="center">A home for coding agents, worked like Neovim, on every machine you own.</p>

<p align="center">
<a href="#install"><strong>Install</strong></a> ·
<a href="docs/tour.md">Tour</a> ·
<a href="docs/keys.md">Keys</a> ·
<a href="docs/README.md">Docs</a> ·
<a href="https://github.com/shohei81/miniphant/releases">Releases</a>
</p>

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/images/both-dark.webp">
<img src="docs/images/both-light.webp" width="900" alt="The Mac app with sessions of two machines, a conversation with Claude Code and its changes, and before it a phone that asks whether a command may run">
</picture>
</p>

Miniphant runs your coding agents in windows and tabs beside your shells. Start
one, split, read the diff, answer its question: each takes a few keys. When you
leave the desk, the same sessions are on your phone.

## What you get

- **The hands you have.** Modes, splits, `:`, a leader key, jumps and marks work
  as in Neovim. Every key can be yours, and the ones that count now are always
  on show.
- **Every agent in one place.** You write to all of them in the same text field.
  Each still runs in its own interface, in a real terminal, one key away.
- **Sessions that go on.** A small hub on each machine keeps them. Close the app,
  update it, restart the hub: nothing stops.
- **All your machines in one window.** Nearby, over Tailscale or over SSH. Add one
  once, and all your devices have it.
- **Your phone.** Read a session as a conversation, answer from the notification,
  start the next one.
- **Your subscriptions.** It drives the agents you are signed in to, and shows what
  is left of each limit.
- **Nobody in between.** No account, no server of ours: your devices talk to your
  machines directly, [encrypted from end to end](docs/security.md).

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

Open Miniphant, turn on **Run agents on this Mac**, press `Space` `a` `n` and type
a folder's name.

| Or | |
| --- | --- |
| With Homebrew | `brew trust --tap shohei81/tap`<br>`brew install --cask shohei81/tap/miniphant-app` |
| On a server, the hub alone | `curl -fsSL https://shohei81.github.io/miniphant/install.sh \| sh -s -- --no-app` |
| Android 8 or later | [Download the APK](https://shohei81.github.io/miniphant/#download) |
| iPhone | [Build it with Xcode](ios/README.md) |

`Space` `m` `d` shows a code that lets your phone in, `Space` `m` `a` adds another
computer. [docs/install.md](docs/install.md) goes step by step.

Miniphant is young, and its releases are pre-releases.
[Say what breaks](https://github.com/shohei81/miniphant/issues); `mph doctor` writes
the report.

## The first ten keys

| Keys | |
| --- | --- |
| `Space` `a` `n` | Start an agent in a folder |
| `Esc`, `i` | Read and move, write again |
| `Ctrl-w` `v`, then `Enter` | The last two sessions side by side |
| `Ctrl-h` `Ctrl-j` `Ctrl-k` `Ctrl-l` | Go to the window there |
| `Space` `a` `a` | The next session that waits for you |
| `Space` `g` `d` | What the agent changed |
| `q`, `Ctrl-o` | Up to where this belongs, back to where you were |
| `Space` `t` `t` | A shell in the same folder |
| `Space` `b` `d`, `Space` `b` `u` | End a session, bring it back |
| `g?`, `:` | The keys of this place, every command |

## Documentation

- [A tour by keyboard](docs/tour.md)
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
