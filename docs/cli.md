# The command line

## `mph`

It does from any terminal, and from scripts, what the apps do. Agents use it, too: one
can start another, or read what it did.

```sh
mph login                             # once: the hub on this machine
mph login <link>                      # or another one, with a link from `mphd pair`
```

When the hub on this machine does not know `mph` any more, e.g. since you removed it from
the devices, the next command logs in again by itself.

**Start and find**

```sh
mph new claude ~/src/api --text "Fix the failing test"
mph new codex . --model gpt-6-luna --effort high         # for this session only
mph new claude . --worktree           # in a working tree of its own, on a new branch
mph agents                            # which agents there are, with their models
mph sessions --watch
mph history login page                # earlier conversations in which that was said
mph new --resume <id>                 # go on with one
```

**Talk and answer**

```sh
mph inbox                             # what waits for an answer
mph keys 3 1                          # answer it
mph prompt 3 now run all tests
mph prompt 4 'Review @session:3'      # have one agent read what another changed and said
mph stop 3                            # stop what it does
mph model 3 gpt-6-sol --effort high   # go on with others
```

**Look**

```sh
mph attach 3                          # its terminal, here; Ctrl-\ Ctrl-n leaves it
mph diff 3                            # what it changed, as a patch
mph subagents 3                       # the agents it started, and what each does
mph commands 3                        # what it offers under /
mph pages 3                           # the web pages it serves, by address and title
mph usage                             # what is left of the limits of each account
```

**End and tell**

```sh
mph close 3 --remove-worktree         # end it, and remove that tree if all is committed
mph notify "Build" "It is done"       # on every device
```

`mph --help` has the rest, and `mph --version` tells which one you have, as
`mphd --version` does for the hub.

**In scripts**: `status`, `sessions`, `agents`, `history`, `inbox`, `read`, `subagents`,
`commands`, `model`, `files`, `diff`, `pages`, `notify`, `notices`, `doctor` and `usage` take
`--json`; the shapes are in the help. `mph` exits 0 when it did what was asked, 1 when it
could not, and 2 for a command it does not take, with the reason on standard error.

The number of a session is the one `mph sessions` shows, which counts that machine's own.
The desktop apps count over all machines, so theirs can be another.

## `mphd`

The hub, for its own machine:

| | |
| --- | --- |
| `mphd pair` | Shows a code and a link that let one device in; `--read-only` for one that only watches |
| `mphd devices` | Who is let in, and when each was last there |
| `mphd rename`, `mphd revoke` | Name one, or take its access away |
| `mphd distrust` | Forget [your devices](install.md#your-devices) here |
| `mphd awake` | When this computer is kept awake: `agents`, `plugged-in` or `never` ([more](install.md#a-computer-that-sleeps)) |
| `mphd reach` | Where other machines find this one ([more](reach.md#mphd-reach)) |
| `mphd doctor` | Which agents it can start, and what is in the way ([more](install.md#checking-a-machine)) |
| `mphd terminals stop` | End every session, also those that would come back after a restart |
