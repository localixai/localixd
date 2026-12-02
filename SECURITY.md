# Security

## Reporting a vulnerability

Please report it privately through
[GitHub's security advisories](https://github.com/localixai/localixd/security/advisories/new),
never in a public issue. Say what an attacker can do and how to reproduce it. You will get an
answer within a week; a fix goes out as a patch release with credit to you, unless you prefer
otherwise.

Only the latest release is supported.

## What localixd can reach

localixd runs as you, on your machine, and reaches your files and the agents you added. What it
accepts is decided by the daemon, not by an agent and not by a client (`AGENTS.md`, rules S1 to S8).

- **Files and folders.** A session's folder, and the root of a files or git request, is an
  absolute path to a folder that exists; anything else is refused. The daemon's own folder is
  nobody's to read through a session (S2).
- **Agents.** Each agent runs as a process of its own, in its own process group, started with
  literal arguments and never through a shell. It gets its base environment plus the variable
  names its definition passes. The daemon offers it no file system and no terminal of a client.
  The group is stopped with everything it started (S3).
- **Devices.** Every connection is a device named by its credential: the Unix socket is `local`,
  and a token, a ticket or a browser's key names the others. Every request is checked against that
  device's grant in `access.toml`, read anew each time. A device without `mcp.local` may not name
  a stdio MCP server or one at a loopback or private address; one without `agents.login` may not
  sign an agent in (S1).
- **Its own files.** The daemon's folder (`~/.localixd`, or `LOCALIXD_HOME`) is 0700. The store,
  the socket, the keys, the tokens and the logs are 0600 (S4).
- **Conversations.** Sessions stay with the agents. The daemon stores only its id map, the titles
  people gave and each agent's last options, never a conversation (D5).
- **The log.** It stays on the machine and holds ids, names and numbers, never a prompt or a
  reply; a field named like a secret is written `[redacted]` (S7).
- **Network.** The link to a service you name is an outbound connection, end-to-end encrypted
  with Noise; the service relays bytes it cannot read, and the machine opens no port for it. The
  loopback port exists only when `daemon.toml` opens one. Registry, pairing and npm packages come
  over HTTPS.
- **Credentials and usage.** The daemon reads no credential, keychain or provider endpoint of an
  agent. Usage is what the agent sends in its own messages (S8).
- **Releases.** A release's `SHA256SUMS` is signed with a key whose public half is in
  `install.sh`, and `install.sh` checks the signature and each file before it installs.
