# Changelog

Every change a person who runs localixd would notice. The format is
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.6.1] - 2026-12-05

### Fixed

- A harness that lists its sign-in methods without a `type` (each written as ACP's first version
  wrote an agent method) can be signed in: such a method is read as the agent kind, its `id` as
  its `methodId`, where before every one was left out and clients were told it names no way to
  sign in.

## [0.6.0] - 2026-12-05

### Added

- `_ai.localix/files/write` writes any file, not only text: its params take `data`, the file's
  bytes in base64 (standard alphabet, padded), in place of `text`. Exactly one of the two is
  given; both, neither or `data` that is not base64 is refused with `-32602` saying why. `data`
  is at most 32 MiB of base64, a file of 24 MiB, what a client's 32 MiB message can carry.
  Everything else is as for text: `base` and `-32010`, the atomic replace, `files.write`, and the
  answer's `hash` is the one `files/read` gives. A phone can now attach a PDF, an archive or a
  large image by writing it onto the machine and giving the agent its path. The SDK's
  `FilesWriteParams` is `text` or `data`.

- `serve` flags for where it listens, each over its key in `daemon.toml`'s `[listen]`, which goes
  over the default: `--listen <host:port>` (over `tcp`), `--allow <list>` (over the new `allow`:
  addresses and blocks such as `192.168.1.0/24`, comma separated), `--origin <list>` (added to
  `allowed_origins`) and `--insecure` (over the new `insecure`). A TCP connection from an address
  the allow list does not name is closed before its request is read, and said in the log with its
  address; this machine is always let in. The start's log line `tcp.listening` says what is
  listened on and where each value came from (flag, `daemon.toml`, default).

- Every agent signs in by ACP's own means, the same from any client. The daemon tells each harness
  at `initialize` that its client runs terminal sign-ins (`auth.terminal`, and v1's marker beside
  it for a v1 harness), so an agent that signs in in a terminal (Claude Code's adapter) lists its
  methods; each `terminal` method in `_ai.localix/harnesses/list` carries `terminal`, what to run
  on the daemon's machine (`command`, `args`, `env`: the harness's program, the method's
  arguments, the variables its definition sets), told only to a device with `agents.login` on
  that harness. A harness's `elicitation/create` tied to a request (`requestId`) rather than a
  session, such as a link to open and a code to type during `auth/login`, now goes to the one
  client the request was made for, under that client's own id of its call, and the answer comes
  back; its `elicitation/complete` goes to that client too. Before, it was refused with `-32602`,
  so an agent with no browser could not hand a person its sign-in link.

### Changed

- `[listen] tcp` takes any IP address (`0.0.0.0`, `[::]`, a LAN address) or `localhost`; a host
  name to resolve is refused, and so is a `127.` text that is no address (`127.999.0.1`). A port
  other machines reach is refused at start (protected mode) unless both an allow list and
  `--insecure` or `insecure = true` are given, and the refusal says which to add: a device's token
  crosses such a port in plain `ws://` until the password login that encrypts the connection
  comes. A loopback port works as before.

## [0.5.1] - 2026-12-05

### Added

- Android, in Termux or in a Linux distribution under proot. `npm i -g localixd` installs there
  and runs the Linux executable (the Linux platform packages list `android` in `os`, and the
  launcher takes Node's `android` for Linux). `install.sh` installs as root there, where proot's
  root is only the app's own user; elsewhere it still refuses root.

- Localix CLI (`localix-cli`, the command `llx`) in the registry the daemon reads, until the ACP
  registry lists it: `localixd harness add localix-cli` and `_ai.localix/harnesses/add` install
  its release build checked against its SHA-256, as for any registry agent, and an `llx` already
  on PATH is found as it (its short name is taken for the daemon's own entries alone). The
  registry's own entry replaces it once the registry has one.

### Changed

- An adapter runs the agent the person installed and signed in to, on every system: `claude-acp`
  is given `CLAUDE_CODE_EXECUTABLE` (the path of `claude` on PATH) and `codex-acp` `CODEX_PATH`
  (of `codex`), unless the person's `harnesses.toml` binds its own. Before, each ran its own copy
  of the agent, which npm does not install on Android, so there Claude's adapter answered every
  new session `-32603 Internal error`. Without the agent on PATH the adapter now reads `missing`.

### Fixed

- `localixd harness remove <id>` takes out an agent a client added by its command: the whole entry
  of `harnesses.toml`, with the person's comments and other entries kept, as `harnesses/remove`
  does (one path for both). Before, it answered "was not added" for such an agent and left the
  file as it was; an `extends` or `disabled` entry is refused as it is over ACP.

## [0.5.0] - 2026-12-04

### Added

- A client adds any ACP agent by its command, even one the registry does not list:
  `_ai.localix/harnesses/add` takes an optional `command` (`name`, `argv`, `env`), with `id` the
  new harness's. The daemon writes it into `harnesses.toml` as a whole entry, after the person's
  other entries and with every comment kept, its command as the one it `requires`, so one not on
  PATH reads `missing` (and `notes` says so). An id another source or entry gives is refused
  (`-32602`); `force` replaces only a whole entry of `harnesses.toml`. `harnesses/remove` takes
  such an entry out of the file again; an `extends` or `disabled` entry is refused.
- `removable` in a harness's detail (`harnesses/list`, `refresh`, `changed`, the answers of
  `add` and `remove`): `true` for one `harnesses/remove` takes away (added from the registry, or
  a whole entry of `harnesses.toml`), absent otherwise.

## [0.4.0] - 2026-12-04

### Added

- Usage out of the box: the adapters of Claude Code and Codex have their `limits` built in
  (`crates/registry/data/adapters.json`), and Claude Code's adapter its `subagents`, given to the
  installed or found harness of that id when its definition has none; `harnesses.toml` still
  changes or replaces them.
- `limits` reads a word that holds many windows keyed by name: `each` (a path to that object)
  instead of `window`. Current Claude Code sends each window's percent only inside
  `unifiedWindows`, which the one-window form never read, so its Usage stayed empty.
- `limits.ask`: a harness's own program asked over stdio for its usage (a literal argv, JSON-RPC
  calls as data, the last answer's `result` read by the same paths), for an adapter that passes
  no figures on. Codex is asked with `codex app-server`'s `account/rateLimits/read`. A program
  runs only on `usage/refresh`, or on `usage/list` and `usage/watch` when the figure is missing,
  past a reset or older than five minutes, one at a time per harness, with the base environment,
  in its own process group, bounded and within 20 seconds; watchers hear the answer.
- Each harness's last plan windows are kept in `daemon.db` and listed at once after a restart,
  with their age (`checkedAt`, `ageMs`), `stale` past a reset.

## [0.3.0] - 2026-12-03

### Added

- Clients manage the harnesses: `_ai.localix/harnesses/available` lists the ACP registry's
  agents with how each would be installed here and whether it is added, `harnesses/add` installs
  one as `localixd harness add` does (its step told to every client as `harnesses/preparing`,
  kind `install`) and `harnesses/remove` takes one away; each needs `daemon.update`, and one
  change runs at a time between the checks. A harness a client removed leaves the list once none
  of its processes runs; one gone by itself still reads `missing`.
- A harness signs in through the daemon: its `authMethods` from its own `initialize` are in its
  detail, and ACP's `auth/login`, `auth/logout`, `auth/status` and `providers/*` are passed to the
  harness a client names in `_meta["ai.localix/harness"]` (else the default), with `agents.login`
  on that harness; its `auth/status_update` reaches every client whose device may sign it in. The
  daemon reads no credential and keeps nothing of what crosses.
- `localixd harness add` shows what it is doing in a terminal: each step with a spinner while it
  runs and the time it took once done, and a download's bar with its size and speed. Installing
  an adapter's npm dependencies can take half a minute; it no longer looks like a hang. Nothing
  is drawn when stderr is not a terminal, and `NO_COLOR` turns the colours off.

### Fixed

- An agent found already installed gets its icon. The icons of found agents were never fetched,
  so only one added with `localixd harness add` had one; now the icons still missing are fetched
  after each fetch of the registry and kept with it, and clients get them with the harness list.

## [0.2.1] - 2026-12-02

### Added

- `--help` ends with a line about who makes it and where to buy us a coffee.

### Fixed

- A question a subagent asked in its own session (permission to run a command, a form) was
  answered as cancelled at once, so the subagent's tool failed whenever the agent asks first. It
  now goes to the watchers of the session that started the subagent, under the subagent's
  session id, and waits for their answer.
- A subagent started by a subagent was not followed: its updates reached nobody.
- A `session_message` between a session and its subagent (the subagent's task and its report)
  named the session by the agent's own id, which no client knows; it now names it by the
  session id the client was given.

## [0.2.0] - 2026-12-01

### Added

- `@localix-ai/localixd-sdk` (`sdk/`), the daemon's client for TypeScript, at the daemon's
  version. Its types, method tables and decoders are generated from the two schemas the daemon is
  held to, ACP v2's and `ai.localix.schema.json`, so a client keeps no copy of the contract, and
  every message that arrives is checked against them before code sees it. `connect` sends
  `initialize` with the extension advertised and checks the answer: `localix` holds the
  `_ai.localix/*` methods, or is `null` for an ACP agent without the extension, and a daemon on
  another extension number is refused with both numbers named (`ConnectError`). `readMeta` reads
  an `ai.localix/*` key by the type that carries it, and `isKnown<Name>` narrows an open union to
  the variants the SDK knows. What the daemon sends reaches code in the order it was sent, so a
  `session/new` answer is handled before that session's first update. The core does no I/O and
  takes the host's transport, which it never closes; `checkInitialize` is the handshake's check
  on its own. For Node there are two transports: `localixd acp` on stdio (stopped in steps with
  `close({ killAfterMs })`, or left running with `detach()`) and the `serve` socket. It is on npm
  from this version, published with each release at the daemon's version.
- A subagent's own work reaches the clients. When an agent starts a subagent in a session of its
  own (`subagent_update`), the daemon follows that session and passes its updates (its tool
  calls, its text, its messages) to everyone watching the session that started it, under the
  subagent's session id, so a client can show each step as it happens. The subagent's turn never
  ends the parent's, and its model and options stay out of the parent's picker. At most 1024
  subagents are followed at once. A client watching that session can stop a subagent's work
  with `session/cancel` on the subagent's session id, when the subagent offers `cancel`; the
  session that started it goes on.
- A v1 client can show a command's output. One that puts `"ai.localix/terminals": {}` in its
  `clientCapabilities._meta` keeps a tool call's `terminal` item and gets each `terminal_update`
  and `terminal_output_chunk` unchanged as the notification `_ai.localix/session/terminal`
  (`sessionId`, `update`, the update's `_meta`). v1 has no update kind for them, so a client
  without the marker gets neither, as before.
- A v1 client can show what still runs in a session after its turn. One that puts
  `"ai.localix/state": {}` in its `clientCapabilities._meta` gets each `state_update` of the
  session, and of a subagent's own session when it took `subagents`, as the notification
  `_ai.localix/session/state` (`sessionId`, `state`, `stopReason`, `background` with its items
  as the agent sent them: a background command, a watcher or workflow, a subagent; the update's
  `_meta`). Its prompt is answered at `idle` as before, and a client without the marker hears
  nothing more than before.

### Changed

- `ai.localix.schema.json` has the form of ACP's own schema, so a generator reads both files the
  same way. `x-methods` lists each method under the side that handles it (`agent`: what a client
  calls; `client`: what the daemon sends), each method's shapes name it back (`x-side`,
  `x-method`), and each `_meta` key lists the types that carry it (`in` in `x-meta`). The session
  of `_ai.localix/sessions/changed` is a named shape, `SessionEntry`. Nothing on the wire changed.
- A new session enters the session list at its first turn, not when it is made. Until then it is
  not in `session/list`, not told in `_ai.localix/sessions/changed` and not given by
  `_ai.localix/sessions/since`; the client that made it uses it as before. When its first turn
  begins, every client that may list it hears `created`. A session made and left with no prompt
  (a chat tab opened and closed) no longer fills the list with empty, untitled chats, and one
  deleted before any turn is never told.
- Every folder the daemon follows (its own, each `PATH` folder, each harness's sessions, each
  root a client watches) is watched by one machine watcher, one `FSEvents` stream on macOS,
  where it was one watcher and one thread each, and each of those threads woke twice a second.
  At rest on macOS the daemon now spends 20 ms of CPU a minute in the bench, within its budget of
  60 (`benches/results/2026-12-01T1525-localixd.md`), where it was over it. A folder under one
  already watched is covered by it, so the machine never holds two watches of one tree. When
  events come faster than the daemon takes them, each listener is told everything may have
  changed, as the system says it when its own queue fills.

### Security

- snow 0.10.3 for the end-to-end link's Noise handshakes (RUSTSEC-2026-0626: a handshake's error
  rollback left its cipher state changed, so tampered input could end the handshake and, in a
  protocol that retried, disclose a sealed public key). The link's own cryptography moves to the
  RustCrypto line snow 0.10.3 links (aes-gcm 0.11, sha2 0.11, hkdf and pbkdf2 0.13,
  curve25519-dalek 5), so the daemon still holds one copy of each; the recorded Noise and frame
  vectors are unchanged byte for byte.

### Fixed

- Text of two sessions sent within the same moment is no longer merged into one update.
- A daemon at rest stays at rest when a folder of its `PATH` does not exist (macOS's own `PATH`
  names some). Each attempt to follow such a folder again used to check every harness anew, at
  1, 2, 4 seconds and on up to every minute, with a `_ai.localix/harnesses/preparing` report to
  every client each time; now the folder is checked once when it is found missing and again
  when it appears.

## [0.1.2] - 2026-11-30

### Added

- Every agent's models are in the model select from the first chat. After each check of the
  harnesses the daemon starts each agent it has not learned at its version, two at a time, and
  asks it once, in the person's home, what a new session would offer (`session/options`: models,
  modes, reasoning, switches and slash commands), keeping the answer with that version in
  `daemon.db`; a process started only for this is stopped as soon as it answers. A session with no
  turn yet hears its select again (`config_option_update`) as each answer comes. An agent without
  `session.options` is learned at its first session, as before, and is not started again for this
  until its version or command changes. `daemon.toml`'s `[harnesses] learn = false` turns it off.
- The daemon makes the agents ready by itself. Each check of the harnesses installs the ACP
  adapter of each agent on PATH that has none yet (`claude-acp` for `claude`, `codex-acp` for
  `codex`, `amp-acp` for `amp`) with `npm install -g` at the registry's version, and upgrades one
  whose npm package is behind it; into `~/.localixd/npm` when npm's global folder cannot be
  written. Without npm it downloads the newest long-term-support Node.js, checked against its
  `SHASUMS256.txt`, into `~/.localixd/node`. `[harnesses] adapters = false` in `daemon.toml`
  turns this off.
- `_ai.localix/harnesses/preparing` tells clients each step of that as it moves (the registry's
  first fetch, Node.js, each adapter: waiting, running, done or failed with why), and
  `harnesses/list` answers where it stands as `preparing`, so a client can show its progress.
- An agent installed while a client listens is found without a refresh: the daemon follows the
  folders of its PATH as it does the install folders, and checks the machine when the first
  client starts listening.

### Fixed

- A fresh `~/.localixd` found no agent at all, not even one on PATH, until something asked for
  the registry: a check of the harnesses now fetches the registry when none is kept, and when the
  kept one is over an hour old, never on a timer.
- Detection looks in the daemon's folder too, but for the builds `harness add` unpacked
  (`~/.localixd/agents`).
- A harness whose command prints no version lost the version its `initialize` said, and was told
  changed, at every check of the machine; it keeps it while it is started the same way.
- A check of the harnesses runs a command's version probe again only when its file changed.

### Changed

- The documentation is on the site, https://localixd.localix.ai/docs, with a menu and search;
  its pages moved from `docs/` to `site/content/docs/` and every example in them is still checked
  against the schemas. `docs/development.md` stays in the repository.

## [0.1.1] - 2026-11-30

### Added

- One shared daemon per folder. `localixd acp` starts `localixd serve` in the background when
  none runs (detached from the editor, its log in `~/.localixd/daemon.log`) and bridges to it, so
  every editor window and script shares the same sessions and agent processes, and closing a
  window no longer ends a turn running in it. When it cannot start one within 20 seconds it
  serves on its own as before, and says why in its log. Two `acp` started at once start one
  `serve`.
- `localixd stop` ends the folder's `serve`; with none running it says so and exits 0.
- A `serve` started by `acp` adds the login shell's `PATH` folders to its own, so it finds the
  agents' commands when an editor started from the Dock has a short `PATH`.
- A `serve` whose program is replaced (`install.sh`, npm) retires once no turn is in flight, and
  the next `acp` starts the new version.
- `acp` exits 0 when the `serve` it bridged to ended on purpose (an update, `localixd stop`) and
  1 when it failed or was killed, so a client knows whether to start it again at once.
- `session/options` for a new chat starts its agent's process when none runs, after answering, so
  the `session/new` that follows does not wait for the agent to start. Asked of an agent already
  running, it keeps that process ten more idle minutes.
- `[harnesses] idle_minutes` in `daemon.toml` (1 to 10080, default 10): how long an agent's
  process nobody uses keeps running before it is stopped. `serve` refuses a broken `daemon.toml`
  as before; `acp --embedded`, and `acp` serving on its own when `serve` cannot start, now read
  the file too, and on one they cannot read they log a warning (`daemon_toml.ignored`, naming the
  file and the error) and go on with the defaults.

### Changed

- A `localixd serve` started while one runs says `localixd: already running on <socket> (pid
  <n>)` and exits 0 instead of failing; a `serve` says `localixd: serving on <socket> (pid <n>)`
  on stdout once it listens. The `serve` that holds the folder writes its pid to `daemon.pid`
  (0600).

- `session/options` answers `availableCommands` before any session exists, so a client can offer
  a harness's slash commands in a new chat. The daemon learns them from what each harness offers
  in its sessions, per folder with the harness's latest for a folder it has not seen, and keeps
  them with the harness's options across restarts. Before, only a harness that answers
  `session/options` itself gave them.

- localixd on npm: `npx localixd` runs it and `npm i -g localixd` installs it. The package
  `localixd` is a Node launcher, and the platform packages `@localix-ai/localixd-<os>-<arch>`
  hold each release's signed executable for macOS and Linux on arm64 and x64. No install script
  runs.

## [0.1.0] - 2026-11-29

The first release. localixd runs on a person's machine and puts their coding agents behind one
ACP endpoint, for an editor on the same machine or, through a service they link it to, a phone or
a browser anywhere.

### Added

- `localixd serve` runs the daemon in the foreground on a Unix socket and, when `daemon.toml`
  opens one, a loopback TCP port, both ACP over WebSocket. `localixd acp` speaks ACP on stdin and
  stdout: through a running `serve`, so an editor and a script share its sessions, or on its own
  with `--embedded` or when no `serve` runs.
- ACP v2 and v1, one version per connection, toward clients and harnesses alike. A client asking
  for 1 is answered 1, one asking for 2 or more is answered 2, and one asking for 0 is refused
  with `-32022`. The daemon asks each harness for 2 and drives one that answers 1 through a
  translator. What v1 cannot carry is answered `-32601` or `-32602`, or left out and logged
  (`docs/versions.md`).
- Harnesses are the person's own; the daemon has none built in. `localixd harness add <id>` adds
  any agent of the ACP registry (Claude Code is `claude-acp`, Codex `codex-acp`), a registry agent
  already on PATH is found with no download, and any other ACP agent is an entry of
  `harnesses.toml`, which can also change (`extends`) or hide (`disabled`) a harness the person
  has. `harness available`, `harness check`, `harness remove` and `harnesses` go with it. A
  harness starts when a session needs it, is restarted after a crash and is stopped when idle.
- Sessions of every harness, each under one id of the daemon's. `session/list` answers from the
  daemon's memory, newest first, and names the harnesses still being read as pending; a client
  follows changes with `_ai.localix/sessions/changed` and catches up after a reconnect with
  `_ai.localix/sessions/since`. `session/resume` replays the whole history, the newest turns, or
  what came after a cursor. `_ai.localix/session/rename` keeps the person's title over the
  harness's. `session/options` says what a new session would start with.
- One model select that groups every harness's models. Until a session's first turn, choosing a
  model of another harness moves the session there under the same id, so a plain ACP client picks
  a harness by its model. A value the select does not offer is refused with `-32602` and the
  values it does offer.
- A turn ends only by `session/cancel`; a client going away never cancels one. Permission
  questions, forms and links (`elicitation/create`) go to every watcher of the session whose
  device may answer, the first answer wins, and a question asked while nobody watches waits for
  the next watcher. `tool_call/cancel` and `terminal/cancel` reach the harness. A prompt sent
  again with the same `idempotencyKey` is answered as the first was.
- A session with no turn yet survives a new daemon. Agents keep a session only once it has a
  message, so the daemon makes it again in the same harness and folder, with its options, under
  the same id.
- The `_ai.localix/*` extension: the machine's files and git, each harness's plan usage, machine
  facts and devices, as methods any client may call. It is advertised as `ai.localix/protocol` in
  every `initialize` answer, and its notifications go only to clients that advertise it in turn.
  Usage is the harness's own word: a plan window's percent and reset moment, read from the `_meta`
  it sends at the places its definition's `limits` name.
- `localixd link <code> --service <url>`, `link --status`, `unlink` and `identity`: an outbound
  link to a service the person names, which relays each browser's stream to the daemon. A running
  `serve` takes a new link up with no restart, and the machine needs no open port for it.
- `localixd devices` pairs a browser by a code or gives a program a token for the loopback port,
  and lists, changes and revokes devices. `access.toml` holds each device's grant, and
  `access.log` its connections, refusals, pairings and revokes.
- `install.sh` installs a release from https://dl.localix.ai for one user, with no sudo. A release
  has one executable per system, for arm64 and x86_64: on macOS signed with a Developer ID and
  notarized, on Linux linked statically, so one file runs on glibc and musl. The same files are
  attached to the GitHub release. `localixd licenses` prints the licences of the code the
  executable links.
- `docs/`: running the daemon, harnesses, devices, the client protocol, ACP versions, the link
  protocol for a relay service and a quick start; `llms.txt` holds the same for an agent in one
  file. Every JSON and TOML example in them is checked against its schema or the code that reads
  it.
- MIT licence.

### Security

- Access is checked per device on every call. Each connection names a device by its credential
  (the Unix socket and stdio are `local`), every request is checked against that device's grant in
  `access.toml`, read anew each time, and a refusal is `-32003` with its reason. A device revoked
  or narrowed out loses its connections at once. Naming a stdio MCP server, or one at a loopback
  or private address, needs `mcp.local`.
- Browser streams are encrypted end to end: Noise XXpsk3 to pair under the code's key, Noise IK
  for each later stream, then sealed AES-256-GCM frames. The relay carries frames it cannot open.
  TLS trusts only the system's certificate store.
- `harness add` runs nothing it has not checked: a registry build against its SHA-256, an npm
  package against npm's SHA-512 integrity, run with the person's own `node`, and its dependencies
  installed by the person's `npm` with no install script. Nothing runs through `npx` or `uvx`, and
  an agent offered only as a Python package is refused.
- A harness gets only what it is given: literal arguments with no shell, the base environment and
  the names its definition passes, and no file system or terminal of a client. Each runs in a
  process group of its own and is stopped as a group with everything it started.
- Sessions stay with the agents. The daemon stores no conversation, only its id map, the titles
  people gave and each harness's last options.
- The daemon's folder is 0700, and its store, socket, keys, tokens and logs are 0600. A folder
  another user owns is refused, one `serve` holds a folder, and no session, files call or git call
  may use it.
- The log holds ids, names and numbers, never a prompt or a reply, and a field named like a secret
  is written `[redacted]`. Usage is read without touching a harness's credentials, keychain or
  provider endpoint.
- Every message, session stream and archive to unpack is bounded, and so is every wait on a
  harness but a turn.
- A harness icon is kept only as a standalone SVG with no script, style or outside link.
- `install.sh` checks `SHA256SUMS.sig` against the release key it holds (`ssh-keygen -Y verify`)
  and the executable against `SHA256SUMS`, and installs nothing on a mismatch.
