# Devices and access

Every connection to the daemon is a device, and every request is checked against that device's
grant (S1 in `AGENTS.md`). This page is the person's side: how a connection is a device, what
`access.toml` grants, and the commands that pair, change and revoke devices. A client's side, with
every capability, the profiles and the refusal codes, is in
[protocol.md](protocol.md#devices-and-grants).

## Which device a connection is

There is one wire, ACP over WebSocket, one text frame per message. A client differs from another
only by the device its credential names and what `access.toml` grants that device:

- the Unix socket (`daemon.sock`, 0600) is the device `local`;
- the TCP port, when `serve --listen` or `daemon.toml` sets one (`[listen] tcp = "127.0.0.1:7787"`,
  `allowed_origins`), takes `Authorization: Bearer <token>` (a token of `devices add --token`, or
  the owner's `token`) or a browser's `?ticket=`, traded for its token by `POST /ticket`
  ([protocol.md](protocol.md#the-tcp-port));
- a stream of the link to a service is the device of the browser's own key,
  `web-<8 hex of its key's SHA-256>` ([link.md](link.md)).

`localixd acp` on stdio is `local` too.

## `access.toml`

`access.toml` gives each device a profile (`owner`, `full`, `chat`, `approver`, `viewer`, or one
of the person's own), allow, ask and deny lists over it (deny over ask over allow), and the folders
and harnesses that narrow it; `local` is the owner unless it is listed. A device sees only the
sessions, updates and questions inside its folders and harnesses.

The file is read on every call and watched: a device revoked or narrowed out loses its
connections at once, and a connection that advertised the extension hears its new grant
(`_ai.localix/access/changed`). The keys, with an example, are in
[protocol.md](protocol.md#devices-and-grants).

An `ask` is put to the other connected devices allowed `devices.manage`, and the first answer
holds: once, for the session, always (for the rest of that connection) or no. No answer is written
into `access.toml`; a lasting grant is a line there, written by the person.

## Commands

```sh
localixd devices add                 # a code for one more browser: ten minutes, profile chat
localixd devices add <name> --token  # a program on the TCP port: its token, shown once
localixd devices list                # id, name, profile, expiry, a browser's key fingerprint
localixd devices show <id>           # one device and its grant
localixd devices set <id> ...        # change its name, profile, folders, agents or expiry
localixd devices allow|ask|deny <id> <capability>
localixd devices revoke <id>         # its tokens or key and its grant; its connections close
localixd devices log                 # access.log: connections, refusals, pairings, revokes
```

The last device of the `owner` profile but `local` cannot be revoked from a browser, so no
browser locks the others out.
