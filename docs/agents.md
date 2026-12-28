# Agents

Whatever runs in a terminal runs in Miniphant, from a shell. The ones below it can
also start from *New session*, find when you started them yourself, and tell whether
they work, wait for you or are done.

| | Opens as | Vim in its text field | Goes on with an earlier conversation | Model and effort |
| --- | --- | --- | --- | --- |
| Claude Code | a conversation | on | yes | yes |
| Codex | a conversation | on | yes | yes |
| omp | a conversation | on | yes | yes |
| Antigravity | a conversation | on | yes | yes |
| OpenCode | a conversation | as you configured it | yes | yes, in version 1 |
| Grok Build | a conversation | as you configured it | yes | yes |
| Pi | a conversation | it has none | yes | yes |
| Gemini CLI, GitHub Copilot, Cursor, Amp | its terminal | as you configured it | in the agent | in the agent |

- **As a conversation** you write to every agent in the app's own text field; with
  [Vim's keyboard](keys.md) it has Vim's modes, whether the agent has them or not. The agent runs in its terminal all the
  same, and *Conversation or terminal* shows it (`⌘E`, `Ctrl+Alt+E`, or `Space` `a` `c` with Vim's keys).
- **In its terminal** those with *on* get their Vim mode for that start only. No setting
  of theirs is changed, and with the standard keyboard they start as you have them.
- **Installing and signing in** go by the agent's own commands, which *Install* and *Sign
  in* in the list of agents run in a terminal. `mphd doctor` says what is in the way
  of one.
- **What is left of your limits** stands in the sidebar for each account, once,
  however many machines and agents use it, and what you pay by key beside it.

What the hub reads of each agent, and from where, is in
[session-view.md](session-view.md). An agent's new version may draw things in another
way; until Miniphant knows it, some of it can be missing in the conversation, and its
terminal has it.

The agents' names and marks belong to their owners, who neither made nor endorse
Miniphant.
