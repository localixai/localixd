# Running localixd

Installing the daemon, running it, where it keeps its files and what its log holds, and every
command. Adding agents is in [harnesses.md](harnesses.md), letting other devices in is in
[devices.md](devices.md), and linking the machine to a service is in [link.md](link.md).

## Install

```sh
curl -fsSL https://dl.localix.ai/install.sh | sh
localixd link XXXX-XXXX-XXXX --service https://remote.example.com  # as "Add a machine" shows it
tmux new -d -s localixd localixd serve
```

To build it yourself instead, see the [README](https://github.com/localixai/localixd/blob/main/README.md#building-from-source). The daemon is one static executable for macOS and
Linux, arm64 and x86_64, on glibc or musl; Android runs the Linux one, in Termux or in a Linux
distribution under proot.

With Node 18 or newer, `npx localixd <command>` runs it and `npm i -g localixd` installs it.
The package `localixd` is a small launcher; npm adds the one platform package that fits
(`@localix-ai/localixd-<os>-<arch>`), which holds the release's signed executable, and runs no
install script. On Android, where Node names the system `android` (Termux's Node, also when a
distribution under proot runs it), the Linux package fits and the launcher runs it.

`install.sh` is POSIX sh with no sudo; it needs `curl` or `wget`, `gzip` and `ssh-keygen`. It
installs for the user who runs it, so it refuses root, except on Android: a distribution under
proot runs as a root that is only the app's own user. It reads `https://dl.localix.ai/localixd/latest` for the version (or takes `--version=<version>`,
`LOCALIXD_VERSION`), downloads that version's `SHA256SUMS` and `SHA256SUMS.sig` and checks the
signature against the release key written in the script (`ssh-keygen -Y verify`, namespace
`localixd-release`). It then downloads this system's `localixd-<version>-<os>-<arch>.gz`, checks
it against `SHA256SUMS`, unpacks it and runs it (`--version` must say that version), and refuses
on any mismatch with nothing installed. The executable goes to
`~/.localixd/bin/localixd-<version>`; the one in use before is kept for a rollback and older ones
are removed; `~/.local/bin/localixd` links to the new one. It starts nothing itself: a `serve`
already running sees its program replaced and retires once no turn is in flight, and the next
`acp` starts the new version (below). `LOCALIXD_RELEASE_URL` reads releases from
elsewhere (`https://`, or a `file://` mirror, as `scripts/install-test` does).

## Running it

```sh
localixd acp [--embedded]    # ACP on stdin and stdout: through the folder's serve, started when none runs
localixd serve               # the daemon, in the foreground, on ~/.localixd/daemon.sock
localixd stop                # stops the folder's serve, if one runs
```

A folder has one `serve`, shared by every client. `acp` carries its stdio to it byte for byte, so
every editor window and script shares the same sessions and harness processes, and a window
closed mid-turn leaves the turn running there for whoever watches. When none answers, `acp`
starts one in the background: detached from the editor (a process group of its own, no input),
its log in `daemon.log` in the folder (0600, moved aside past 5 MB) unless `LOCALIXD_LOG_FILE`
names another. Once that `serve` holds the socket and listens it says so on a pipe, and `acp`
bridges to it; `acp` waits for that at most 20 seconds. When the folder's socket path is too long
for a socket, the start fails, or that time passes, `acp` serves on its own, as `--embedded` does,
and says why in its log (`serve.not_started`). `--embedded` always serves on its own, never
through `serve`.

Two `acp` started at once with no `serve` running start at most one: the socket is claimed under
the lock of `daemon.pid`, the `serve` that loses says the other is running and exits 0, and both
`acp` bridge to the winner. A `serve` started by hand while one runs prints
`localixd: already running on <socket> (pid <n>)` and exits 0; a socket left by one that died is
replaced.

A `serve` started by `acp` reads the login shell's `PATH` once as it starts (`$SHELL -lc`, at most
3 seconds) and adds its folders after its own: the harnesses it starts find their commands on that
`PATH`, and an editor started from the Dock has a short one. A `serve` started by hand uses the
`PATH` of the shell it was started from. It keeps running once started; to keep one under your own
supervisor, run `localixd serve` in tmux (`tmux attach -t localixd` shows its log), screen or a
service manager before any `acp` starts one.

A harness's process starts when a session needs it, and as soon as a client asks
`session/options` for a new chat in it (the composer of a new chat), so the `session/new` that
follows finds it running instead of waiting out its start; the options are answered at once either
way, and a start that fails is logged and fails as any start does. A process nothing holds (no
session a client watches, no turn, no work beside one, no question waiting, no request in flight,
and its start done) is stopped as a group after ten minutes, the time counted from when the last of
these ended or from the last such `session/options`. `daemon.toml` sets that time:

```toml daemon
[harnesses]
idle_minutes = 30   # 1 to 10080 (a week); absent, 10
adapters = false    # absent, the adapter of an agent on PATH is installed (harnesses.md)
learn = false       # absent, each agent is asked what it offers before any session (harnesses.md)
```

`serve` refuses a `daemon.toml` it cannot read. `acp --embedded`, and `acp` serving on its own,
run exactly when `serve` cannot, so for such a file they log a warning (`daemon_toml.ignored`,
naming the file and the error) and use the defaults.

A session whose harness was stopped opens again in a new process on its next use (D6), as after
the harness ended on its own.

`serve` follows the file it was started from. When that file is replaced (`install.sh` links
`~/.local/bin/localixd` to a new version, npm writes a new file) it retires: it serves on until no
session has a turn running, work beside one or a question waiting (D6), then ends as on SIGTERM.
`localixd stop` ends it at once, as SIGTERM does: its harnesses are stopped, so a turn in flight
fails. Either way the daemon ends only once the store has written what it told its clients,
however soon after an answer a client closes, and it closes every client connection; once the
daemon has ended, it waits at most 5 seconds for a client that stopped reading.

How `acp` exits is a contract for the client that started it:

| `acp` exits | Means | The client |
| ----------- | ----- | ---------- |
| 0 | its input closed and every request but a turn was answered, or the `serve` it bridged to ended on purpose (retired after an update, `localixd stop`) and closed the connection cleanly | may start `acp` again at once, quietly: it starts or reaches the new `serve` |
| 1 | the bridge failed, or the `serve` ended without closing the connection (killed, crashed) | treats it as a crash (back off before starting again) |

A client ends `acp` by closing its input, as ACP's stdio transport has it: every request read
before the end is still answered, so `printf '<initialize line>\n' | localixd acp --embedded`
prints the answer, and then `acp` exits. A turn in flight is not waited for. Through `serve` it
goes on there for whoever watches; `--embedded` stops its harnesses as it ends (each within the
stop's grace), so the turn fails as its harness ends, and a v1 client is answered that failure for
its `session/prompt`.

An editor that runs ACP agents takes it as one entry: the command `localixd`, the arguments
`["acp"]`. In Zed's settings, for example, that is
`{ "agent_servers": { "Localix": { "command": "localixd", "args": ["acp"] } } }`.

Besides stdio, `serve` listens on its Unix socket and, when its flags or `daemon.toml` open one,
on a TCP port. Both carry ACP over WebSocket; [protocol.md](protocol.md#connecting) has the framing,
and [devices.md](devices.md) says which device each connection is.

### Where serve listens

Where `serve` listens is decided when it starts, flag first, `daemon.toml` second, the default
last, so a port can be opened for one run without editing the file:

| Flag | Over in `[listen]` | Default | What |
| ---- | ------------------ | ------- | ---- |
| `--listen <host:port>` | `tcp` | none | the TCP port; the host is an IP address (`127.0.0.1`, `0.0.0.0` or `[::]` for every interface, a LAN address) or `localhost`, never a name to resolve |
| `--allow <list>` | `allow` | none | who else may connect to the port: addresses and blocks, comma separated (`10.0.0.5,192.168.1.0/24,fd00::/8`); this machine always may |
| `--origin <list>` | `allowed_origins` (added to it) | none | pages, beyond the port's own, that may connect |
| `--insecure` | `insecure = true` | off | lets a port other machines reach carry tokens in plain `ws://` |

A connection from an address the allow list does not name is closed before anything it sent is
read; the log says its address (`tcp.refused`) and `access.log` a refusal, `address not
allowed`. The start's log line `tcp.listening` says the host and port, who may connect, and where
each value came from (`flag`, `daemon.toml`, `default`).

A loopback port (`127.0.0.1`, `[::1]`, `localhost`) needs nothing more. A port other machines
reach is refused at start unless both an allow list and `--insecure` (or `insecure = true`) are
given, as some databases refuse a network port with no authentication: the refusal says which of
the two to add. Today a device's token crosses such a port in the clear, so whoever can watch
that network can read it and connect as that device; `--insecure` says you accept that, on a
network you trust. A login by the daemon's password that also encrypts the connection is coming
and will take its place; until then, a tunnel that ends on `127.0.0.1` keeps the token off the
network.

```sh
localixd serve --listen 0.0.0.0:7787 --allow 192.168.1.0/24 --insecure
```

is the same as running `localixd serve` with

```toml daemon
[listen]
tcp = "0.0.0.0:7787"
allow = ["192.168.1.0/24"]
insecure = true
```

## The daemon's folder

Everything lives in the daemon's folder, `LOCALIXD_HOME`, else `~/.localixd` (0700, narrowed when
wider, refused when another user's). No files or git call, and no session, may use that folder.

| File                                                            | What                                                                                                                                                                      |
| --------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `daemon.toml`                                                   | `[listen]` (socket, TCP port, allow list, allowed origins, insecure), `[link]` and `[harnesses]` (how long an unused harness process runs)                                 |
| `harnesses.toml`                                                | the person's harnesses and changes to the ones they added                                                                                                                 |
| `access.toml`                                                   | each device's profile, allow, ask and deny lists, folders and harnesses                                                                                                   |
| `devices.json`                                                  | which device each token and browser key is (0600, written by the daemon)                                                                                                  |
| `harnesses.installed.json`                                      | what `harness add` installed (written by the daemon)                                                                                                                      |
| `registry.cache.json`                                           | the ACP registry as last fetched                                                                                                                                          |
| `token`                                                         | the owner's token for the TCP port (0600, made when missing)                                                                                                              |
| `link.token`, `link.invite`, `link.status.json`, `identity.key` | the link (0600)                                                                                                                                                           |
| `daemon.db`                                                     | the session id map (and whether each harness keeps its session yet), titles, each harness's last options and slash commands (SQLite, 0600; format 5: an older file is refused, move it away) |
| `daemon.sock`                                                   | the Unix socket of the one `serve` (0600)                                                                                                                                 |
| `daemon.pid`                                                    | the pid of the `serve` that claimed the socket, locked while a claim is made (0600)                                                                                       |
| `daemon.log`                                                    | the log of a `serve` that `acp` started, unless `LOCALIXD_LOG_FILE` names another (0600)                                                                                  |
| `access.log`                                                    | connections, refusals, pairings and revokes, ids and reasons only (0600)                                                                                                  |

The daemon stores which of its ids stands for which harness session and what it last learned of
each harness, nothing of a conversation: sessions stay where the agents keep them (D5 in
`AGENTS.md`).

### The log

The log is one JSON line per event on stderr, or in the file `LOCALIXD_LOG_FILE` names;
`LOCALIXD_LOG` is `debug`, `info`, `warn` (the default) or `off`. It holds ids, names and numbers,
never a prompt or a reply; a field named like a secret is written `[redacted]`. The log file and
`access.log` are moved to `<file>.1` past 5 MB, one kept. A session list read that a stopping
daemon cut short is logged at debug, not warn (`sessions.read`): nothing failed.

## Commands

```sh
localixd serve [--listen <host:port>] [--allow <list>] [--origin <list>] [--insecure]
localixd acp [--embedded]
localixd stop                        # the folder's serve, if one runs; 0 when none does
localixd harnesses [--json]          # the harnesses it knows and whether each can run here
localixd harness check <id>          # start one, make a session, close it; how it went
localixd harness available           # the agents the ACP registry lists
localixd harness add <id> [--force]  # an agent of the registry, checked against its digest
localixd harness remove <id>         # an added harness, with its download; a client's entry of harnesses.toml
localixd link <code> [--service <url>] [--name <name>] | link --status
localixd unlink
localixd identity
localixd devices list | show | add | set | allow | ask | deny | revoke | log
localixd licenses                    # the licences of the third-party code in this executable
localixd help [command]
localixd -v, --version
```

Every command and group has its help (`localixd harness --help`, `localixd help devices`). A
usage error is said on stderr with exit 2; a command that fails says why with exit 1. The
harness commands are in [harnesses.md](harnesses.md#adding-one-from-the-registry), the link
commands in [link.md](link.md#commands), and the device commands in
[devices.md](devices.md#commands).
