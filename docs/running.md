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

To build it yourself instead, see the [README](../README.md#building-from-source). The daemon is one static executable for macOS and
Linux, arm64 and x86_64, on glibc or musl.

With Node 18 or newer, `npx localixd <command>` runs it and `npm i -g localixd` installs it.
The package `localixd` is a small launcher; npm adds the one platform package that fits
(`@localix-ai/localixd-<os>-<arch>`), which holds the release's signed executable, and runs no
install script.

`install.sh` is POSIX sh with no sudo; it needs `curl` or `wget`, `gzip` and `ssh-keygen`. It
reads `https://dl.localix.ai/localixd/latest` for the version (or takes `--version=<version>`,
`LOCALIXD_VERSION`), downloads that version's `SHA256SUMS` and `SHA256SUMS.sig` and checks the
signature against the release key written in the script (`ssh-keygen -Y verify`, namespace
`localixd-release`). It then downloads this system's `localixd-<version>-<os>-<arch>.gz`, checks
it against `SHA256SUMS`, unpacks it and runs it (`--version` must say that version), and refuses
on any mismatch with nothing installed. The executable goes to
`~/.localixd/bin/localixd-<version>`; the one in use before is kept for a rollback and older ones
are removed; `~/.local/bin/localixd` links to the new one. It starts nothing: a `serve` already
running keeps its version until it is started again. `LOCALIXD_RELEASE_URL` reads releases from
elsewhere (`https://`, or a `file://` mirror, as `scripts/install-test` does).

## Running it

```sh
localixd serve               # the daemon, in the foreground, on ~/.localixd/daemon.sock
localixd acp [--embedded]    # ACP on stdin and stdout: through a running serve, else on its own
```

`serve` runs until SIGTERM or SIGINT. It does not put itself in the background and installs
nothing that starts it: keep it running in tmux (`tmux attach -t localixd` shows its log), screen
or a supervisor of your own. The harnesses it starts find their commands on the PATH of the shell
it was started from. A second `serve` on the same folder refuses to start; a socket left by one
that died is replaced. The daemon ends only once the store has written what it told its clients,
however soon after an answer a client closes.

`acp` passes its stdio to that `serve` byte for byte when it answers, so an editor and a script
share the same sessions and harness processes; `--embedded` always serves on its own. A client
ends `acp` by closing its input, as ACP's stdio transport has it: every request read before the
end is still answered, so `printf '<initialize line>\n' | localixd acp --embedded` prints the
answer, and then `acp` exits. A turn in flight is not waited for. Through `serve` it goes on there
for whoever watches; `--embedded` stops its harnesses as it ends (each within the stop's grace),
so the turn fails as its harness ends, and a v1 client is answered that failure for its
`session/prompt`. Once the daemon has ended, it waits at most 5 seconds for a client that stopped
reading.

An editor that runs ACP agents takes it as one entry: the command `localixd`, the arguments
`["acp"]`. In Zed's settings, for example, that is
`{ "agent_servers": { "Localix": { "command": "localixd", "args": ["acp"] } } }`.

Besides stdio, `serve` listens on its Unix socket and, when `daemon.toml` opens one, on a loopback
TCP port. Both carry ACP over WebSocket; [protocol.md](protocol.md#connecting) has the framing,
and [devices.md](devices.md) says which device each connection is.

## The daemon's folder

Everything lives in the daemon's folder, `LOCALIXD_HOME`, else `~/.localixd` (0700, narrowed when
wider, refused when another user's). No files or git call, and no session, may use that folder.

| File                                                            | What                                                                                                                                                                      |
| --------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `daemon.toml`                                                   | `[listen]` (socket, loopback port, allowed origins) and `[link]`                                                                                                          |
| `harnesses.toml`                                                | the person's harnesses and changes to the ones they added                                                                                                                 |
| `access.toml`                                                   | each device's profile, allow, ask and deny lists, folders and harnesses                                                                                                   |
| `devices.json`                                                  | which device each token and browser key is (0600, written by the daemon)                                                                                                  |
| `harnesses.installed.json`                                      | what `harness add` installed (written by the daemon)                                                                                                                      |
| `registry.cache.json`                                           | the ACP registry as last fetched                                                                                                                                          |
| `token`                                                         | the owner's token for the loopback port (0600, made when missing)                                                                                                         |
| `link.token`, `link.invite`, `link.status.json`, `identity.key` | the link (0600)                                                                                                                                                           |
| `daemon.db`                                                     | the session id map (and whether each harness keeps its session yet), titles, each harness's last options and slash commands (SQLite, 0600; format 5: an older file is refused, move it away) |
| `daemon.sock`                                                   | the Unix socket of the one `serve` (0600)                                                                                                                                 |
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
localixd serve
localixd acp [--embedded]
localixd harnesses [--json]          # the harnesses it knows and whether each can run here
localixd harness check <id>          # start one, make a session, close it; how it went
localixd harness available           # the agents the ACP registry lists
localixd harness add <id> [--force]  # an agent of the registry, checked against its digest
localixd harness remove <id>         # an added harness, with its download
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
