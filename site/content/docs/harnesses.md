# Harnesses

A harness is an ACP agent the daemon runs on the person's behalf: Claude Code's adapter, Codex's,
or any other program that speaks ACP v1 or v2 on stdio. The daemon has none of its own. Every
harness is data the person gave: an agent added from the ACP registry, an entry of
`~/.localixd/harnesses.toml`, or a registry agent found already installed on PATH. No crate of the
daemon names a harness, so adding one never changes the daemon or a client (D1 in `AGENTS.md`).

A person adding agents and an author whose agent should run behind localixd both start here. Clients
see a harness only as an id, a name and an icon
([protocol.md](protocol.md#ai-localix-harnesses-list)).

## Where harnesses come from

| Source       | How it gets there                                                                                            | `source` in the list |
| ------------ | ------------------------------------------------------------------------------------------------------------ | -------------------- |
| the registry | `localixd harness add <id>`, recorded in `harnesses.installed.json`                                          | `installed`          |
| this machine | a registry agent already on PATH, found at start from `registry.cache.json`, with no download and no network; an adapter the daemon installed for an agent on PATH (below) is found so | `detected`           |
| the person   | an entry of `harnesses.toml`                                                                                 | `config`             |

The registry the daemon reads also holds a few entries of its own, in the registry's form
(`crates/registry/data/extra.json`): agents submitted to the registry and not listed by it yet
(today `localix-cli`). Each is added after the registry's entries when the fetched registry has
no entry of its id, so it is listed, added and checked against its SHA-256 like any other, and
the registry's own entry replaces it once the registry takes it. A build of one of these ids
already on PATH is found by its command's name alone: elsewhere a name under four characters, or
one plain word outside its maker's folder, is not taken as an agent, since it could be any
program's (the daemon starts what it finds, to learn what it offers).

The three are merged by id in that order: an installed harness, then one detected, then the
person's entry, each later one over the earlier. A harness that is none of these is unknown, and a
client that asks for it is refused (`-32602`, `no such harness`).

## Adapters installed on their own

Some registry agents are an ACP adapter for an agent the person installs on their own: the
adapter is a separate download, so having the agent does not make the adapter found. The daemon
knows which from one list of data (`crates/registry/data/adapters.json`: today `claude-acp` for
`claude`, `codex-acp` for `codex`, `amp-acp` for `amp`). Each check of the harnesses (below) first:

1. fetches the registry when none is kept (a fresh `~/.localixd`), when a client asked for the
   refresh, or when the kept one is over an hour old as the check reads it; it is never fetched on
   a timer;
2. for each adapter whose agent's command is on PATH, runs
   `npm install --global <package>@<the registry's version>`, as the adapter's own instructions
   install it: when it is not a harness yet, and when the npm package its command runs from is of
   another version than the registry's (an upgrade). Where npm's global folder cannot be written,
   it installs into `~/.localixd/npm`;
3. checks the harnesses and tells every client what changed (`_ai.localix/harnesses/changed`).

An adapter runs the agent the person installed and signed in to. The list gives each adapter
`bind`, the variable that names the agent's command as found on PATH (`CLAUDE_CODE_EXECUTABLE`
for `claude-acp`, `CODEX_PATH` for `codex-acp`), as its `bind` (below) unless its definition
binds its own; without the agent on PATH the harness reads `missing`. Left to itself, an adapter
would run its own copy of its agent, a build per platform npm installs beside it: npm on Android
installs none (Node names the system `android`), so there it would have nothing to start.

npm is the person's own; with none on PATH, the daemon downloads the newest long-term-support
Node.js from `https://nodejs.org/dist` (or `LOCALIXD_NODE_DIST`), checks it against the release's
`SHASUMS256.txt`, and keeps it in `~/.localixd/node`. `~/.localixd/npm/bin` and
`~/.localixd/node/bin` end the daemon's PATH, so the person's own Node.js always comes first.

Every step is told to clients as it moves (`_ai.localix/harnesses/preparing`, in the
[protocol](protocol.md)): the registry's first fetch, the Node.js download, each adapter, each
`waiting`, `running`, `done` or `failed` with why. A client that connects midway reads it in
`harnesses/list`. A check with nothing to install says nothing. A failure is also said in the log
(`adapter.not_installed`, `adapters.no_npm`) and changes nothing else. `daemon.toml` turns the
installs off:

```toml daemon
[harnesses]
adapters = false
```

## When the harnesses are checked again

There is no timer. The harnesses are checked as the daemon starts, when a client asks
(`_ai.localix/harnesses/refresh`), when the first client starts listening (what was installed
while nobody listened is found then), and, while a client listens, when something changes in a
folder of the daemon's PATH or where a harness was installed (an agent installed with npm, brew or
a script lands in one), a tenth of a second after the last change. One check runs at a time; a
change heard during one makes one more. The version each command prints is kept by its file (its
path, inode, size and modification time), so a check runs only the commands whose file changed.
An agent installed while a client listens is found by the check its change starts, and its
adapter, when it needs one, is installed by that same check.

## Adding one from the registry

```sh
localixd harness available            # every agent the registry lists, and how each would run here
localixd harness add claude-acp       # one agent, checked against its digest
localixd harness check claude-acp     # start it once, make a session, close it
localixd harness add claude-acp --force   # take the registry's newer version
localixd harness remove claude-acp    # the harness and its download, or a client's whole entry of harnesses.toml
localixd harnesses --json             # every harness and whether it can run here
```

The registry is read from `https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json`,
or `LOCALIXD_REGISTRY_URL`, and kept as `registry.cache.json`; it is fetched when a check of the
harnesses finds none kept or one over an hour old, and when a command or a client asks. `harness add` runs nothing it has not checked against a digest:

| The registry gives          | What `harness add` does                                                                                                                                                                                       |
| --------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| a build for this machine    | downloads it, checks its SHA-256 against the registry's, unpacks it into `~/.localixd/agents/<id>/<version>/` with nothing allowed outside, and runs that build with the registry's arguments and environment |
| an npm package              | downloads the tarball, checks it against the SHA-512 integrity npm gives for that version, and runs it as `node <its script>` with the person's own `node` (refused without `node` on PATH)                   |
| only a Python package (uvx) | refuses: uvx resolves dependencies at run time against ranges no one pinned a hash for                                                                                                                        |

Nothing runs through `npx` or `uvx`. When an npm package declares dependencies it does not
bundle, `harness add` installs them beside it with the person's own `npm` (`npm install
--ignore-scripts --omit=dev`, from the same registry, in a work folder): npm checks each tarball
against its integrity, no install script runs, and the `package-lock.json` it writes stays in the
package's folder as the record of what was installed. Without `npm` such a package is refused,
and a dependency npm refuses leaves nothing installed. The person's `npm_config_*` settings reach
that npm.
`LOCALIXD_NPM_REGISTRY` reads npm packages from another registry, whose tarballs must be under
it. A build for glibc is never taken on a musl machine.

A harness added this way takes the registry's id, name, description (cut at 400 characters),
icon, and the variables the registry sets for it. Of the daemon's own environment it sees only the
base set until the person passes it more (below).
Most adapters drive a CLI the person installed and signed in to; it is found on the PATH of the
shell `serve` was started from.

A client does the same over ACP, so a person never has to open a terminal for it:
`_ai.localix/harnesses/available` lists the registry's agents, `harnesses/add` installs one (its
step told to every client as it runs) and `harnesses/remove` takes one away, each with
`daemon.update`. A client adds an agent the registry does not list the same way, by its command
(`harnesses/add` with `command`): the daemon writes it into `harnesses.toml` as a whole entry
(below), and `harnesses/remove` takes such an entry out again. The list marks what
`harnesses/remove` may take away (`removable`). A harness signs in through the daemon too: its `authMethods` are in the list
once it has been started, and a client calls ACP's `auth/login`, `auth/status` and `providers/*`
naming it, with `agents.login` ([the protocol](protocol.md#signing-a-harness-in)). A harness
that signs in in a terminal lists that method with the command to run on this machine (its own
program and the method's arguments, with the variables its definition sets); one with no browser
of its own asks the client that called `auth/login` for a link and a code. The daemon keeps no
credential: the harness keeps its own sign-in, as it does when it runs alone.

## `harnesses.toml`

The file is the person's own. An entry is one of three things: a whole definition of an agent, a
change to a harness from another source (`extends`), or `disabled = true`. Unknown keys are
errors, so a typo is reported, and one id has at most one entry.

A client may write a whole definition here too, when the person adds an agent by its command
from it (`_ai.localix/harnesses/add` with `command`, in the [protocol](protocol.md)), and take one
out (`harnesses/remove`). The daemon edits the file in place: the new entry goes after the others,
a removed one takes only its own comments, and every other byte stays as the person wrote it. An
edit that could not keep the text is refused rather than the file written afresh. Its entry names
the command as the one it `requires`, so a command not found on PATH reads `missing`:

```toml harnesses
[[harness]]
id = "my-agent"
name = "My agent"
argv = ["my-agent", "--acp"]
env = { MY_AGENT_MODE = "acp" }
requires = [{ command = "my-agent" }]
```

An `extends` or `disabled` entry is never the daemon's to write or remove.

```toml harnesses
default = "claude-acp" # where a session starts when the client names no harness

[[harness]] # a whole definition
id = "my-agent"
name = "My agent"
argv = ["my-agent", "--acp"]

[[harness]] # a change to a harness the person added
id = "claude-acp"
extends = "claude-acp"
passEnv = ["ANTHROPIC_*", "CLAUDE_*"]
bind = { CLAUDE_CODE_EXECUTABLE = "claude" } # the absolute path of `claude` on PATH
unguardedModes = ["bypassPermissions"] # its modes that run every tool without asking
sessionsAt = { env = "CLAUDE_CONFIG_DIR", home = "~/.claude", under = "projects" }

[[harness]] # hidden
id = "codex-acp"
disabled = true
```

### Every key

| Key              | Takes                                                                                                     | What it does                                                                                    |
| ---------------- | --------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------- |
| `id`             | lowercase letters, digits and dashes, starting with a letter                                              | the harness's id, opaque to clients                                                             |
| `name`           | 1 to 80 characters                                                                                        | what a person reads                                                                             |
| `description`    | at most 400 characters                                                                                    | a line about it                                                                                 |
| `icon`           | a standalone SVG, at most 16 KiB                                                                          | drawn beside the name, in `currentColor` at 16x16                                               |
| `argv`           | at least one argument; the first an absolute path or a bare name looked up on PATH, never a relative path | the literal command, never run through a shell                                                  |
| `env`            | a table of `NAME = "value"`, names `[A-Z_][A-Z0-9_]*`                                                     | variables set for it                                                                            |
| `passEnv`        | names, or prefixes ending in `*` (`MY_AGENT_*`)                                                           | variables of the daemon's environment it may see beyond the base set                            |
| `bind`           | a table of `NAME = "command"`                                                                             | each variable gets the absolute path of that command as found on PATH                           |
| `requires`       | a list of tables (below)                                                                                  | the commands it needs; decides `missing` and `outdated`                                         |
| `covers`         | a list of registry ids                                                                                    | an agent found on PATH under one of them is this harness, not a second one                      |
| `limits`         | a table (below)                                                                                           | where its plan usage sits: in the `_meta` it sends, or in its own program's answer              |
| `subagents`      | a table (below)                                                                                           | how it marks its subagents' work                                                                |
| `unguardedModes` | at most 50 values of its `mode` option                                                                    | the modes in which it runs every tool without asking                                            |
| `sessionsAt`     | a table (below)                                                                                           | where it keeps its sessions on disk                                                             |
| `extends`        | the id of any harness the person has: one added, one found on PATH, or another entry                      | makes the entry a change: each key it sets replaces the base's, `env` is merged over the base's |
| `disabled`       | `true`                                                                                                    | with `id` alone: hides that harness                                                             |

Top level, `default` names the harness a session starts in when `session/new` names none.

The base environment every harness gets is `PATH`, `HOME`, `USER`, `LOGNAME`, `SHELL`, `LANG`,
`LC_*`, `TMPDIR`, `TERM`, `XDG_*`, the proxy variables (`HTTP_PROXY`, `HTTPS_PROXY`, `NO_PROXY`
and their lower-case forms) and `SSL_CERT_FILE`, `SSL_CERT_DIR`, `NODE_EXTRA_CA_CERTS`. Nothing
else reaches a harness unless `passEnv` names it, so a harness someone added does not see another
vendor's keys.

A whole definition with every key but `limits` and `subagents`:

```toml harnesses
[[harness]]
id = "my-agent"
name = "My agent"
description = "An agent that speaks ACP on stdio."
icon = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="8" cy="8" r="6" fill="currentColor"/></svg>'
argv = ["my-agent", "--acp", "--quiet"]
env = { MY_AGENT_LOG = "warn" }
passEnv = ["MY_AGENT_*", "OPENROUTER_API_KEY"]
bind = { MY_AGENT_GIT = "git" }
covers = ["my-agent-acp"]
unguardedModes = ["yolo"]
sessionsAt = { env = "MY_AGENT_HOME", home = "~/.my-agent", under = "sessions" }

[[harness.requires]]
command = "my-agent"
versionArgs = ["--version"]
tested = "1.4.0"
install = "npm install -g my-agent"
upgrade = "npm install -g my-agent@latest"
url = "https://example.com/my-agent"
```

### `requires`, states and versions

Each `requires` entry names a command (a bare name or an absolute path) and, optionally, the
arguments that print its version (`--version` when absent), the version it was tested with
(`major.minor.patch`), lines to install and upgrade it, and an `https://` page. The daemon only
shows the lines; it never runs them. A harness's `state`:

| State         | When                                                                                                        |
| ------------- | ----------------------------------------------------------------------------------------------------------- |
| `ready`       | it runs                                                                                                     |
| `outdated`    | it runs, but a required command is older than `tested`                                                      |
| `missing`     | a required command is not found; a session asked of it is `-32602` with `data.missing` and the install line |
| `unsupported` | it answered `initialize` with an ACP version other than 1 or 2                                              |

`_ai.localix/harnesses/refresh` (or `localixd harnesses`) checks again; nothing checks on a timer.

### `limits`: usage from the harness

A harness's usage is what the harness itself says: in the `_meta` of its session updates and
answers while it works, or in the answer of its own program asked over stdio. The daemon reads no
credential, keychain, auth file or provider endpoint to learn it (S8). `limits` says where the
harness's word on its plan windows sits:

| Key        | What                                                                                                   |
| ---------- | ------------------------------------------------------------------------------------------------------ |
| `at`       | the path to that word: from the update, beginning with `_meta`; with `ask`, beginning with `result`    |
| `window`   | inside it, the path to the one window's name (the word speaks of one window)                           |
| `each`     | inside it, the path to an object keyed by window names, each value a window's word (instead of `window`) |
| `used`     | inside a window's word, the path to how much is used                                                   |
| `usedOf`   | `1` when `used` is a fraction, `100` when it is a percent                                              |
| `resets`   | inside a window's word, the path to when the window resets (optional)                                  |
| `resetsIn` | `seconds` or `milliseconds` since the epoch                                                            |
| `windows`  | the harness's window names mapped to the daemon's: an `id` (`[a-z][a-z0-9_]*`) and a `label`           |
| `ask`      | the harness's own program to ask (optional, below)                                                     |

Exactly one of `window` and `each` is given. A name not in `windows` is not read (an `each`
object's other keys, such as credits, are passed over).

The adapters of Claude Code and Codex have their `limits` built in (from
`crates/registry/data/adapters.json`, given to the installed or found harness of that id when its
definition has none); an entry in `harnesses.toml` that `extends` one changes them, one that
defines the id anew replaces them. Claude Code's adapter, for one, sends its rate-limit events in
`_meta`, every window's percent inside `unifiedWindows`:

```toml harnesses
[[harness]]
id = "claude-acp"
extends = "claude-acp"

[harness.limits]
at = ["_meta", "_claude/rateLimit"]
each = ["unifiedWindows"]
used = ["utilization"]
usedOf = 1
resets = ["resetsAt"]
resetsIn = "seconds"
windows = { five_hour = { id = "five_hour", label = "5-hour" }, seven_day = { id = "weekly", label = "Weekly" } }
```

So an update whose `_meta` holds `"_claude/rateLimit": {"rateLimitType": "seven_day",
"unifiedWindows": {"seven_day": {"utilization": 0.69, "resetsAt": 1796670000}}}` reads as the
window `weekly`, 69 % used, resetting at that moment. A word that names its one window at a path
(`{"kind": "five_hour", "used": 42}`) takes `window = ["kind"]` instead of `each`.

#### `ask`: the harness's own program

A harness whose adapter passes no figures on may have a program of its own that answers them over
stdio, signed in as the person already is. `ask` names it and what to say:

| Key       | What                                                                                                      |
| --------- | --------------------------------------------------------------------------------------------------------- |
| `command` | its literal argv: an absolute path or a bare command looked up on PATH, never a shell                     |
| `calls`   | 1 to 8 JSON-RPC messages, in order: a `method`, its `params` (a table), and `notification = true` for one not answered; the last is a request |

The daemon starts the program in a process group of its own with the base environment alone, writes
each message on its own line (requests numbered from 1 by their place), waits for each request's
answer before the next, and reads the last answer's `result` with the paths above (`at` begins with
`result`). Lines are bounded (1 MiB each, 256 before the answer) and the whole ask has 20 seconds;
then the program's group is stopped. Nothing else it says is kept or passed on. Codex's is built
in so:

```toml harnesses
[[harness]]
id = "codex-acp"
extends = "codex-acp"

[harness.limits]
at = ["result"]
each = ["rateLimits"]
used = ["usedPercent"]
usedOf = 100
resets = ["resetsAt"]
resetsIn = "seconds"
windows = { primary = { id = "five_hour", label = "5-hour" }, secondary = { id = "weekly", label = "Weekly" } }

[harness.limits.ask]
command = ["codex", "app-server"]
calls = [
  { method = "initialize", params = { clientInfo = { name = "localixd", version = "0" } } },
  { method = "initialized", notification = true },
  { method = "account/rateLimits/read" },
]
```

A program is asked only when a client wants the figure, never on a timer: on
`_ai.localix/usage/refresh`, and on `usage/list` or `usage/watch` when the figure is missing, past
a reset or older than five minutes, one ask at a time per harness. The call is answered at once
with what the daemon holds; watchers hear the answer when it comes.

Clients read usage with `_ai.localix/usage/list` and `usage/watch`. What a harness last said is
kept in `daemon.db` and listed at once after a restart, with its age. A harness without `limits`
has no usage (`unavailable`, `not-supported`). An agent author who wants usage shown only has to
put it in `_meta` somewhere stable, or answer it from a program, and document the path.

### `subagents`

How a harness that runs subagents inside its session marks their work, as paths into a
`session/update`'s `update`: `parent` (where the id of the launching tool call is), `launch` (a
tool call that launches one: `field` and the values `is` it takes, and where its `name` is),
`report` (a call that hands a report back: `field`, `is`, and where the `text` is) and
`background` (a launch that went on in the background: `field`, `is`).

```toml harnesses
[[harness]]
id = "my-agent"
name = "My agent"
argv = ["my-agent", "--acp"]

[harness.subagents]
parent = ["_meta", "myAgent", "parentToolCallId"]
launch = { field = ["rawInput", "tool"], is = ["spawn_agent"], name = ["rawInput", "agent"] }
report = { field = ["rawInput", "tool"], is = ["agent_report"], text = ["rawInput", "report"] }
background = { field = ["rawOutput", "status"], is = ["running_in_background"] }
```

Each update these rules match carries `ai.localix/subagent` in its own `_meta`
([protocol.md](protocol.md#meta-keys)); `unguardedModes` puts `ai.localix/approvals: false` on
those values of the harness's `mode` option wherever the daemon presents a session's options.

### `sessionsAt`

Where the harness keeps its sessions: the folder the variable `env` names when it is set, else
`home` (`~` is the person's home), then `under` inside it. The daemon watches that folder, so a
session the person continues in the agent's own CLI shows up in every client's list
(`_ai.localix/sessions/changed`), and an idle session changed outside is closed in the harness so
its next opening replays from the agent's files. A harness without `sessionsAt` is listed only by
asking it (`session/list`).

### Icons

A harness's icon is checked before it is kept (S5): a standalone SVG with no script, no style, no
foreign object, no event attribute, no `href` or `url()` to anything but a `#fragment`, at most
16 KiB. An icon that fails is dropped, never the harness. An added harness takes the registry's
icon. Clients draw it as an image, in `currentColor`.

## What each agent offers, learned before any session

A client's model menu lists every agent with its models from the start, not only the one a session
runs in. After each check of the harnesses (above), the daemon takes each harness that can run
here whose options it has not learned, or learned of another version of it, two at a time: it
starts its process and, when the harness advertises `session.options` (the ACP adapters of
Claude Code and Codex do), asks it once what a new session would start with. The answer (its
models, modes, reasoning levels, switches and slash commands) is kept in `daemon.db` with the
version it was learned at, so the next run asks nothing until the agent is upgraded. Every
picker (`session/new`, `session/options`, a session with no turn yet) then lists that agent's
models, and a session with no turn yet is sent its picker again (`config_option_update`) as each
answer comes, so a menu already drawn fills in. The agent's own modes and switches are read with
`session/options` and the agent named in `_meta` `ai.localix/harness`, without a session.

- It is asked in your home folder (its real path): a folder that is always there and holds no
  project, so no project's settings or hooks take part. `session/options` makes no session and
  keeps nothing of the question in the agent's history; an agent may still run its own start
  hooks (Claude Code's `SessionStart`) for it.
- A harness that does not advertise `session.options` (OpenCode today) is learned at its first
  session, as before; that is kept in `daemon.db` with its version and command, so it is not
  started for this again until either changes.
- One that does not answer within two minutes, fails or does not start is not asked again until
  its version changes; the log says `harness.learned`, `harness.not_learned` or
  `harness.learned_at_use`.
- A process started only to learn is stopped as soon as its learning ends
  (`harness.learned_stopped`). One a client warmed meanwhile for a new chat
  (`session/options`), or that a session or another request uses, keeps running under the idle
  rule (below).
- `daemon.toml` turns it off; then each agent is learned at its first session:

```toml daemon
[harnesses]
learn = false
```

## How a harness runs

- The daemon starts a harness when a session needs it, or when a client asks `session/options`
  for a new chat in it, with `argv` as given and the environment above. The harness leads a
  process group of its own and is stopped as a group with everything it started. The daemon
  offers it no file system and no terminal of a client.
- A start Linux calls busy (ETXTBSY: a program written a moment ago, while the daemon starts
  another process) is tried again up to three times within 200 ms. A harness that crashes is
  restarted with a cooldown.
- After ten idle minutes (`[harnesses] idle_minutes` in `daemon.toml`,
  [running.md](running.md#running-it)) it is stopped: SIGTERM to the group, then SIGKILL to what
  is left once the harness has ended, or 3 s later if it has not. A daemon killed with SIGKILL leaves the groups
  it started to the next one on the same folder, which stops them (`harness-groups/` in the
  daemon's folder).
- Every wait on a harness but a turn has a deadline, and a message from a harness is at most
  64 MiB.

### What the daemon asks of an agent

The daemon is a v2 client of each harness. To run well behind it, an agent:

- answers `initialize` with `protocolVersion` 2, or 1 (then the daemon speaks to it through its
  translator);
- serves `session/new`, `session/prompt` and `session/cancel`, and if it can, `session/list`,
  `session/resume` (or v1's `session/load`) and `session/close`;
- offers its models as a select config option of category `model` (or with `configId` `model`
  and no category); the daemon folds it into its own model select, each value prefixed with the
  harness id;
- reports its turn with `state_update` (v2) or answers the prompt with its stop reason (v1);
- asks permission with `session/request_permission`, which the daemon puts to the clients;
- keeps a session once it has a message, so `session/resume` finds it later.

A harness that asks the client for files or a terminal (`fs/*`, `terminal/*`) is answered
`-32601`. A read of `session/list` answered `-32601` is not asked again while the harness is
launched the same way.

### v1 harnesses

The daemon asks every harness for version 2. One that answers 1 is driven through the translator
(`crates/acp1`), one per connection; one that answers anything else is not started and reads
`unsupported`. A v1 harness loses what v1 cannot say: state and replay updates, idempotent
prompts (the key never reaches it), structured diffs, display terminals, boolean options for a
client that cannot show them, and the client capabilities (the daemon's `initialize` carries none
it would gate on). A v1 harness without `loadSession` cannot be opened with a replay, and one
without `session/list` is not listed. [versions.md](versions.md) has the full mapping.

## Your own harness, end to end

```sh
localixd harnesses                         # is it there, and can it run?
localixd harness check my-agent            # start it, make a session, close it
```

Then from any client, `session/new` with `_meta` `{"ai.localix/harness": {"id": "my-agent"}}`, or
pick one of its models from the select of an empty session.
[quickstart.md](quickstart.md#add-your-own-harness) has the short version.
