# The client protocol

localixd is one [Agent Client Protocol](https://agentclientprotocol.com) agent. A client
connects to it as it would to any ACP agent and finds every coding agent the person added behind
it. Below are the ways to connect, how sessions run through the daemon, and every method,
notification and `_meta` key the daemon adds to ACP, each with a JSON example, the grant it needs
and its errors.

The daemon speaks ACP v2 and also v1, one per connection. Its additions are one extension:
methods named `_ai.localix/*` and `_meta` keys named `ai.localix/*`. Three files hold the wire, and
`cargo test -p localixd-conformance --test docs` checks every example on this page against them:

| File                                                     | What it holds                                                                                                   |
| -------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| `crates/contracts/schema/acp-sdk/schema.unstable.json`   | ACP v2, the draft the daemon speaks (the official SDK's schema)                                                 |
| `crates/contracts/schema/acp-sdk/v1.schema.json`         | stable ACP v1, for a v1 client                                                                                  |
| `crates/contracts/tests/fixtures/ai.localix.schema.json` | the extension: every `_ai.localix/*` method, notification, `ai.localix/*` key and the `data` of its error codes |

The code is the authority. [The last section](#where-the-contract-and-the-daemon-differ) lists
what the contract names that the daemon does not serve yet. How to read
`ai.localix.schema.json` is in [The schema of the extension](#the-schema-of-the-extension). A
TypeScript client can take every type and decoder on this page ready-made from [the SDK](sdk.md).

Related pages: [the link](link.md) for a service that relays browsers to the daemon,
[harnesses](harnesses.md) for the agents behind it, [quick start](quickstart.md) for the short
paths.

## Connecting

Every connection carries JSON-RPC 2.0, one message at a time, and names a device. What the
connection may do is that device's grant in `access.toml` (see [Devices and
grants](#devices-and-grants)). A message from a client is at most 32 MiB; a longer one ends the
connection.

| Way in                  | Framing                                        | Device                            |
| ----------------------- | ---------------------------------------------- | --------------------------------- |
| `localixd acp` on stdio | one JSON message a line                        | `local`                           |
| the Unix socket         | WebSocket at `/acp`, one text frame each       | `local`                           |
| the TCP port            | WebSocket at `/acp`, one text frame each       | the device of the token or ticket |
| a stream of the link    | one sealed binary frame each ([link](link.md)) | `web-<8 hex>`, the browser's key  |

### stdio

`localixd acp` speaks ACP on stdin and stdout, newline-delimited. It passes its stdio to the
folder's `localixd serve` byte for byte, starting one in the background when none runs, so every
client shares the same sessions and agent processes. When none can be reached, it serves on its
own until stdin closes (`--embedded` always does). Its exit code tells the client whether the
daemon handed over (0) or failed ([running.md](running.md#running-it)). Any ACP client that starts an agent as a command can start this one:
the command `localixd`, the arguments `["acp"]`.

### The Unix socket

`serve` listens on `daemon.sock` in its folder (`~/.localixd/daemon.sock`, or under
`LOCALIXD_HOME`), mode 0600. A client opens a WebSocket on it at the path `/acp` and sends one
text frame per message. Whoever can open the socket is the person at the machine, the device
`local`. A request to another path is answered 404; a request to `/acp` that is no upgrade, 426.

### The TCP port

`serve --listen` or `daemon.toml` may open a TCP port as well (flags over the file,
[running.md](running.md#where-serve-listens)). On a loopback address a token never leaves the
machine:

```toml daemon
[listen]
socket = true
tcp = "127.0.0.1:7787"
allowed_origins = ["http://localhost:5173"]
```

A port other machines reach (`0.0.0.0`, `[::]`, a LAN address) is listened on only with an allow
list and `insecure`: a connection from an address the list does not name (this machine always
may) is closed before its request is read, and a token crosses the network in the clear, in plain
`ws://`. A login by the daemon's password that also encrypts the connection is coming.

A program opens `ws://127.0.0.1:7787/acp` with `Authorization: Bearer <token>`. The token is
one `localixd devices add <name> --token` printed (shown once; that device's grant applies), or
the owner's, the `token` file in the daemon's folder (the device `local`).

A page in a browser cannot set that header on a WebSocket, so it trades the token for a ticket
first: `POST /ticket` with the same `Authorization` header answers

```json link ticket
{ "ticket": "q9CwZ0mF4rT1yKp7s2LxN8vB3hJ6dGaE5uWcXoYiQe0", "expires_in": 30 }
```

and the page opens `ws://127.0.0.1:7787/acp?ticket=<ticket>` within 30 seconds. A ticket opens
one connection. A request with an `Origin` header is let in only from the port's own page
(`http://127.0.0.1:<port>`, `http://localhost:<port>`, `http://[::1]:<port>`) or one listed in
`allowed_origins`; one without `Origin` is a program's. Refusals are plain HTTP: 401 for no token,
an unknown one or a used ticket, 403 for an origin not allowed or a device that may not connect.

### A stream of the link

A browser anywhere reaches the daemon through a service the person linked the machine to. The
service relays binary frames it cannot read; each ACP message is one sealed frame. Everything on
this page holds on such a stream; [link.md](link.md) has the framing and the handshakes.

## Initialize and the version

The first request is `initialize`. A v2 client asks for 2 and names the extension in its
capabilities:

```jsonl acp-v2
{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":2,"info":{"name":"my-client","version":"1.0.0"},"capabilities":{"_meta":{"ai.localix/protocol":4}}}}
{"jsonrpc":"2.0","id":0,"result":{"protocolVersion":2,"info":{"name":"localixd","title":"Localix","version":"0.1.0"},"capabilities":{"_meta":{"ai.localix/protocol":4},"session":{"delete":{},"mcp":{"http":{},"stdio":{}},"options":{},"prompt":{"embeddedContext":{},"image":{}}}},"authMethods":[],"_meta":{"ai.localix/daemon":{"version":"0.1.0","protocol":4,"harnesses":[{"id":"claude-acp","name":"Claude Code","source":"installed","state":"ready"},{"id":"codex-acp","name":"Codex","source":"installed","state":"ready"},{"id":"my-agent","name":"My agent","source":"config","state":"ready"}],"access":{"device":"local","name":"This machine","decisions":{"sessions.read":"allow","sessions.prompt":"allow","sessions.approve":"allow","sessions.cancel":"allow","sessions.start":"allow","sessions.configure":"allow","sessions.delete":"allow","fs.browse":"allow","files.read":"allow","files.write":"allow","git.write":"allow","usage.read":"allow","agents.login":"allow","mcp.local":"allow","daemon.update":"allow","devices.manage":"allow"}}}}}}
```

The version follows ACP v2's rule: the highest the daemon speaks at or below the one asked. A
client that asks 1 is answered 1 and spoken to through a translator ([versions.md](versions.md)
has what v1 cannot carry). One that asks 2 or more is answered 2. One that asks 0 is refused:

```jsonl acp-v2
{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":0,"info":{"name":"old-client","version":"0.1.0"}}}
{"jsonrpc":"2.0","id":0,"error":{"code":-32022,"message":"Unsupported protocol version","data":{"requested":0,"supported":[1,2]}}}
```

A version that is no number is `-32602`. A v1 client says the same things in v1's names, the
extension under `clientCapabilities._meta`:

```json acp-v1
{
  "jsonrpc": "2.0",
  "id": 0,
  "method": "initialize",
  "params": {
    "protocolVersion": 1,
    "clientInfo": { "name": "my-v1-client", "version": "1.0.0" },
    "clientCapabilities": {
      "fs": { "readTextFile": false, "writeTextFile": false },
      "terminal": false,
      "_meta": { "ai.localix/protocol": 4 }
    }
  }
}
```

A v1 client that shows a command's output adds `"ai.localix/terminals": {}` to the same `_meta`.
v1 has no update kind for a display terminal, so without it a tool call's `terminal` item and
its `terminal_update` and `terminal_output_chunk` are left out; with it, the item stays and each
of those updates comes as `_ai.localix/session/terminal` ([Notifications of the
extension](#notifications-of-the-extension), [versions.md](versions.md)). A v2 client has them as ACP's own updates and needs no marker.

A v1 client that shows what still runs in a session after its turn (a command left in the
background, a watcher, a subagent) adds `"ai.localix/state": {}` there too. v1 has no
`state_update`, so without it the client hears only its prompt answered; with it, each
`state_update` of the session, and of a subagent's own session the client is passed
(`subagents`), also comes as `_ai.localix/session/state`. The prompt is answered at `idle` either
way.

The daemon offers no file system and no terminal to an agent, whatever the client says it has.
It offers every harness forms and links (`elicitation.form`, `elicitation.url`), and puts them
only to clients whose own `capabilities.elicitation` names that mode ([Forms and
links](#forms-and-links)). It also says it runs terminal sign-ins (`auth.terminal`; to a v1
harness, v1's `clientCapabilities.auth.terminal` beside it), so a harness lists the sign-in
methods a client carries out by running its program. `authMethods` is empty: the daemon itself
asks no sign-in. A harness's
sign-in passes through it: its methods are in its detail, and a client calls ACP's sign-in methods
naming the harness ([Signing a harness in](#signing-a-harness-in)).

### The extension

`ai.localix/protocol` in the capabilities' `_meta` advertises the extension; its value is the
contract's protocol number, 4 today. The daemon puts it in every `initialize` answer
(`agentCapabilities._meta` for a v1 client). A client that puts it in its own request is sent the
extension's notifications (`_ai.localix/sessions/changed`, `sessions/pending`, `harnesses/changed`,
`harnesses/preparing`, `usage/changed`, `files/changed`, `session/gap`, `access/changed`) and, if its device may manage
devices, the `_ai.localix/access/ask` requests. A client without it gets plain ACP only;
`_ai.localix/session/terminal` and `_ai.localix/session/state` go by their own markers,
`ai.localix/terminals` and `ai.localix/state`, to a v1 client. Any client
may call the `_ai.localix/*` methods and is answered the same way, and the `ai.localix/*` keys
inside standard messages reach everyone, since ACP lets a peer ignore keys it does not know. The key
and its shape are in `crates/contracts/src/meta.rs` and `ai.localix.schema.json`.

The number is raised by any change a client must follow. A client built for another number than
the answer carries may misread the daemon, and should tell the person so.

```json localix ai.localix/protocol
4
```

`ai.localix/daemon` on the answer's own `_meta` (not in the capabilities: it is data about the
daemon, not an advertisement) is what the daemon says of itself and of this connection: its version,
the protocol number, every harness as a name and an icon to show, and the device's whole grant. A
client hides what the grant denies.

```json localix ai.localix/daemon
{
  "version": "0.1.0",
  "protocol": 4,
  "harnesses": [
    { "id": "claude-acp", "name": "Claude Code", "source": "installed", "state": "ready" }
  ],
  "access": {
    "device": "web-3fa2c9d1",
    "name": "Phone",
    "decisions": {
      "sessions.read": "allow",
      "sessions.prompt": "allow",
      "sessions.approve": "allow",
      "sessions.cancel": "allow",
      "sessions.start": "allow",
      "sessions.configure": "deny",
      "sessions.delete": "deny",
      "fs.browse": "deny",
      "files.read": "allow",
      "files.write": "deny",
      "git.write": "deny",
      "usage.read": "allow",
      "agents.login": "deny",
      "mcp.local": "deny",
      "daemon.update": "deny",
      "devices.manage": "deny"
    },
    "folders": ["/home/ana/shop"]
  }
}
```

`folders` and `harnesses` are absent when the grant covers every one.

## Sessions

A session lives in one harness, the agent that runs it. The daemon gives each session its own id
(a UUID) and keeps which harness session it stands for; the conversation stays with the agent.

### Starting one

`session/new` takes the folder (an absolute path to a folder that exists) and the MCP servers to
give the agent. The session starts in the default harness (`default` in `harnesses.toml`), or in
the one `_meta` `ai.localix/harness` names:

```jsonl acp-v2
{"jsonrpc":"2.0","id":1,"method":"session/new","params":{"cwd":"/home/ana/shop","mcpServers":[],"_meta":{"ai.localix/harness":{"id":"claude-acp"}}}}
{"jsonrpc":"2.0","id":1,"result":{"sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03","configOptions":[{"type":"select","configId":"model","category":"model","name":"Model","currentValue":"claude-acp/fast","options":[{"groupId":"claude-acp","name":"Claude Code","options":[{"name":"Fast","value":"claude-acp/fast"},{"name":"Smart","value":"claude-acp/smart","description":"Slower, better"}],"_meta":{"ai.localix/harness":{"id":"claude-acp","name":"Claude Code"}}},{"groupId":"codex-acp","name":"Codex","options":[{"name":"Default","value":"codex-acp/default"}],"_meta":{"ai.localix/harness":{"id":"codex-acp","name":"Codex"}}}]},{"type":"select","configId":"mode","category":"mode","name":"Mode","currentValue":"ask","options":[{"name":"Ask","value":"ask"},{"name":"Code","value":"code"}]}],"_meta":{"ai.localix/harness":{"id":"claude-acp","name":"Claude Code"}}}}
```

The answer's `_meta` says which harness the session runs in. The model values here are an
agent's own model ids under its harness id; a client treats them as opaque.

A session made enters the list at its first turn, not at `session/new`: an agent keeps nothing of
a session never prompted, so one made and left (a chat tab opened and closed) would fill a
person's history with empty chats. Until its first turn begins the session is not in
`session/list`, not told in `_ai.localix/sessions/changed` and not given by
`_ai.localix/sessions/since`; the client that made it uses it as any other (load, prompt, options).
When the turn begins, every client that may list it hears `created`, with that moment. A session
made and deleted or closed with no turn is never told; a daemon started again lists only what the
agents list.

`configOptions` in `session/new` (ACP's initial values, offered as `session.options`) are set in
list order once the harness has made the session, before the answer, whose options are the values
the session then has. The model select's value is set as the harness's own model; an entry the
session does not have, of the wrong `type`, of a value it does not offer, of another harness's
model, or one the harness refuses, is ignored, as ACP asks.

`session/options` answers what a session would start with, and makes none: the model select (its
harness `_meta` `ai.localix/harness`, else the default) and that harness's other options, as the
daemon last learned them from it, and `availableCommands`, the slash commands that harness last
offered in that folder, else in any folder, once it has offered some. Commands are learned from
every `available_commands_update` of the harness's sessions and from the `availableCommands` of
its `session/new`, load and resume answers, per folder (a project adds commands of its own, up to
32 folders per harness, the least recently seen dropped), and kept with its options across
restarts. A harness that itself offers `session.options` and has run since the daemon started is
asked for the folder, and its answer is what is answered and learned, its commands with it. With
a `sessionId`, it is what opening that session gives: a live session's own, else its harness's as
learned in its folder; `-32002` for one the daemon does not know. It needs `sessions.start` for
that folder and harness.

What the daemon learned of a harness does not wait for a session of it: after each check of the
harnesses it asks, once per version, each harness that offers `session.options` in the person's
home ([harnesses.md](harnesses.md#what-each-agent-offers-learned-before-any-session)). So the model
select lists every agent's models from the first chat, and a session with no turn yet is sent a
`config_option_update` with its select again as each harness is learned.

For a new session, a harness with no process is started once the answer is sent, so the
`session/new` that follows finds it running; the answer never waits for that start, and a start
that fails does not change it. A harness that runs keeps running ten idle minutes from that
`session/options` ([running.md](running.md#running-it)). A client asks it as it shows a new chat's
composer.

```jsonl acp-v2
{"jsonrpc":"2.0","id":9,"method":"session/options","params":{"cwd":"/home/ana/shop","_meta":{"ai.localix/harness":{"id":"codex-acp"}}}}
{"jsonrpc":"2.0","id":9,"result":{"configOptions":[{"type":"select","configId":"model","category":"model","name":"Model","currentValue":"codex-acp/default","options":[{"groupId":"codex-acp","name":"Codex","options":[{"name":"Default","value":"codex-acp/default"}],"_meta":{"ai.localix/harness":{"id":"codex-acp","name":"Codex"}}}]}]}}
```

It needs `sessions.start` for that folder and harness, and `mcp.local` to name a stdio MCP server
or one at a loopback or private address. It is refused with:

| Code     | When                                                                                                                                                                                                            |
| -------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `-32003` | the device may not start a session there (`data`: the capability and why)                                                                                                                                       |
| `-32602` | the folder is relative, missing or the daemon's own; `no such harness` (`data.harness`); the harness needs a command that is not installed (`data.missing`); it speaks neither ACP v1 nor v2 (`data.supported`) |
| `-32603` | the harness did not start, or the daemon is stopping (`data.harness`)                                                                                                                                           |

### The model select, and moving a session

The model select (`configId` `model`) groups the models by harness, each value
`<harness>/<model>`, or the harness id alone for one that offers no models. Each group's `_meta`
names its harness. Until the session's first turn the select offers every harness that can run
here and that the device may start a session on (`sessions.start` there, S1), however often and
by however many daemons the session is opened. Choosing a value of another harness moves the
session: the daemon opens a session in that harness with the same folder and MCP servers, sets
the model there, ends the one it left, keeps the session's id and answers with the new options.
A client that knows nothing of harnesses picks one by its model.

```jsonl acp-v2
{"jsonrpc":"2.0","id":2,"method":"session/set_config_option","params":{"sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03","configId":"model","type":"id","value":"codex-acp/default"}}
{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03","update":{"sessionUpdate":"available_commands_update","availableCommands":[]}}}
{"jsonrpc":"2.0","id":2,"result":{"configOptions":[{"type":"select","configId":"model","category":"model","name":"Model","currentValue":"codex-acp/default","options":[{"groupId":"codex-acp","name":"Codex","options":[{"name":"Default","value":"codex-acp/default"}],"_meta":{"ai.localix/harness":{"id":"codex-acp","name":"Codex"}}},{"groupId":"claude-acp","name":"Claude Code","options":[{"name":"Fast","value":"claude-acp/fast"},{"name":"Smart","value":"claude-acp/smart"}],"_meta":{"ai.localix/harness":{"id":"claude-acp","name":"Claude Code"}}}]}]}}
```

From its first turn (a prompt the harness took, or a turn the harness says it runs), and for a
session its harness listed, the select offers its own harness alone; the daemon says so with a
`config_option_update`. A value a select does not offer now, the daemon's or a harness's own (a
mode, say), is `-32602`, with the values it does offer in the error's `data.values` (ACP's session
config options: the values offered are the values taken):

```jsonl acp-v2
{"jsonrpc":"2.0","id":7,"method":"session/set_config_option","params":{"sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03","configId":"model","type":"id","value":"claude-acp/fast"}}
{"jsonrpc":"2.0","id":7,"error":{"code":-32602,"message":"Invalid params","data":{"reason":"not a model this session can take; start a new one for another harness","value":"claude-acp/fast","values":["codex-acp/default"]}}}
```

A harness that cannot open the session or refuses the model answers with its own reason; its new
session is ended and nothing else changes, as a refused set must. Setting any option needs
`sessions.configure`. A boolean option is set with `"type": "boolean"`.

### A prompt and its turn

`session/prompt` is answered as soon as the harness has taken the prompt, with the `messageId`
of the person's message. The turn then lives in `session/update`s: a `state_update` of
`running`, what the agent says and does, and a `state_update` of `idle` with the stop reason.
Every watcher of the session gets the same updates.

```jsonl acp-v2
{"jsonrpc":"2.0","id":3,"method":"session/prompt","params":{"sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03","prompt":[{"type":"text","text":"list the files"}],"idempotencyKey":"5d0e9a43-1c7b-4f6e-8a21-9b3c2d4e5f60"}}
{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03","update":{"sessionUpdate":"user_message","messageId":"lxd1-u1","content":[{"type":"text","text":"list the files"}],"_meta":{"ai.localix/place":{"turn":"2"},"ai.localix/prompt":{"idempotencyKey":"5d0e9a43-1c7b-4f6e-8a21-9b3c2d4e5f60"}}},"_meta":{"ai.localix/cursor":"Kq3vX9mT2bLw:6","ai.localix/at":1795953600000}}}
{"jsonrpc":"2.0","id":3,"result":{"messageId":"lxd1-u1"}}
{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03","update":{"sessionUpdate":"state_update","state":"running","_meta":{"ai.localix/place":{"turn":"2"}}},"_meta":{"ai.localix/cursor":"Kq3vX9mT2bLw:7","ai.localix/at":1795953600012}}}
{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03","update":{"sessionUpdate":"agent_message_chunk","messageId":"lxd1-m2","content":{"type":"text","text":"Here they are."},"_meta":{"ai.localix/place":{"turn":"2","answer":"3"}}},"_meta":{"ai.localix/cursor":"Kq3vX9mT2bLw:8","ai.localix/at":1795953601200}}}
{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03","update":{"sessionUpdate":"state_update","state":"idle","stopReason":"end_turn","_meta":{"ai.localix/place":{"turn":"2"}}},"_meta":{"ai.localix/cursor":"Kq3vX9mT2bLw:9","ai.localix/at":1795953602400}}}
```

A prompt sent again with an `idempotencyKey` already taken in the session is not put to the
harness again: it is answered as the first was, with the same `messageId`. A prompt sent with no
key gets one of the daemon's own. Either way the person's message, as the harness reports it,
carries the key under `ai.localix/prompt`, so a client can match the echo to what it sent. A
prompt needs `sessions.prompt`. The `_meta` keys on each update are described
[below](#meta-keys).

### Permissions

When an agent asks permission (`session/request_permission`), the daemon puts the question to
every client watching the session whose device may answer it (`sessions.approve` not denied).
The first answer wins; the daemon withdraws the question from the others with `$/cancel_request`.
A question asked while nobody watches waits and goes to whoever opens the session next. A
question a subagent asks in its own session goes the same way to the watchers of the session that
started it, under the subagent's `sessionId`, and the parent's turn waits on it.

```jsonl acp-v2
{"jsonrpc":"2.0","id":41,"method":"session/request_permission","params":{"sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03","title":"Run ls","subject":{"type":"tool_call","toolCall":{"toolCallId":"call-1","title":"Run ls","kind":"execute","status":"pending"}},"options":[{"optionId":"allow","name":"Allow","kind":"allow_once"},{"optionId":"always","name":"Always allow","kind":"allow_always"},{"optionId":"deny","name":"Deny","kind":"reject_once"}]}}
{"jsonrpc":"2.0","id":41,"result":{"outcome":{"outcome":"selected","optionId":"allow"}}}
```

A cancelled turn answers each of its open questions `cancelled`. While a question is open, the
session's list entry reads `waiting` (`ai.localix/turn`).

### Forms and links

A harness may ask a person to fill a form or open a link (`elicitation/create`, modes `form` and
`url`). A question tied to one of its sessions is put like a permission, to the watchers whose
device may answer and whose client named that mode under `capabilities.elicitation` at
`initialize`, the first answer the harness's. When a link's flow completes, the harness says
`elicitation/complete`, and every watcher of the session that takes links hears it. A question of
another mode is answered `-32602` to the harness; one asked of a turn that is cancelled is
answered `cancel`.

A question tied to a request rather than a session (`requestId`, before any session: a harness
signing a person in during `auth/login` asks for a link to open or a code to type) goes to the one
client the request was made for, and its `requestId` is that client's own id of its call. It is
put only when the request is one the daemon passed this harness for that client and still waits
on (`auth/login` and the other sign-in methods, `tool_call/cancel`, `terminal/cancel`), the
client named the mode, and its device still may make the call (`agents.login` for a sign-in,
`sessions.approve` for a session's call). The client's answer goes to the harness as it came; a
client that leaves or fails the question is answered `cancel` for it. The harness's
`elicitation/complete` of such a link goes to that client. Anything else tied to a request is
`-32602` to the harness, and at most 64 such questions are open at once.

```jsonl acp-v2
{"jsonrpc":"2.0","id":17,"method":"auth/login","params":{"methodId":"device","_meta":{"ai.localix/harness":{"id":"example-agent"}}}}
{"jsonrpc":"2.0","id":"q-8","method":"elicitation/create","params":{"requestId":17,"mode":"url","elicitationId":"device-1","url":"https://example.com/device","message":"Open the link to sign in"}}
{"jsonrpc":"2.0","id":"q-8","result":{"action":"accept"}}
{"jsonrpc":"2.0","method":"elicitation/complete","params":{"elicitationId":"device-1"}}
{"jsonrpc":"2.0","id":"q-9","method":"elicitation/create","params":{"requestId":17,"mode":"form","message":"The code the page shows","requestedSchema":{"type":"object","properties":{"code":{"type":"string"}},"required":["code"]}}}
{"jsonrpc":"2.0","id":"q-9","result":{"action":"accept","content":{"code":"123456"}}}
{"jsonrpc":"2.0","id":17,"result":{}}
```

```jsonl acp-v2
{"jsonrpc":"2.0","id":"q-7","method":"elicitation/create","params":{"sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03","mode":"url","elicitationId":"sign-in-1","url":"https://example.com/sign-in","message":"Sign in to the service"}}
{"jsonrpc":"2.0","id":"q-7","result":{"action":"accept"}}
{"jsonrpc":"2.0","method":"elicitation/complete","params":{"elicitationId":"sign-in-1"}}
```

### Cancel

`session/cancel` is the one way a turn ends early. The harness ends it with an `idle`
`state_update` whose stop reason is `cancelled`. A client going away never cancels a turn: the
turn goes on, and its questions wait for a watcher. It needs `sessions.cancel`.

```json acp-v2
{
  "jsonrpc": "2.0",
  "method": "session/cancel",
  "params": { "sessionId": "6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03" }
}
```

Only the harness process ending fails a turn. Its questions are then cancelled, and the session
opens again in a new process on its next use.

One tool call or terminal the harness advertises it can stop (`capabilities.cancel` on it) is
stopped with `tool_call/cancel` or `terminal/cancel`, passed to the session's harness under its own
id; its answer comes back as it gave it (`-32602` for one unknown, ended or not cancellable). The
daemon answers `-32602` itself in a session not open in its harness, and a v1 harness, which has
neither method, `-32601`. Each needs `sessions.cancel`.

```jsonl acp-v2
{"jsonrpc":"2.0","id":12,"method":"tool_call/cancel","params":{"sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03","toolCallId":"call-1"}}
{"jsonrpc":"2.0","id":12,"result":{}}
```

### The list

`session/list` is answered from the daemon's memory, newest first, for every harness the device
may list; `cwd` filters by folder prefix. A session made here is in it from its first turn
(see "Starting one"). Each entry's `_meta` names its harness and its turn's
state. The answer's `_meta` `ai.localix/list` carries the list's cursor and, the first time a
client lists, the harnesses still being read in the background:

```jsonl acp-v2
{"jsonrpc":"2.0","id":4,"method":"session/list","params":{"cwd":"/home/ana"}}
{"jsonrpc":"2.0","id":4,"result":{"sessions":[{"sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03","cwd":"/home/ana/shop","title":"list the files","updatedAt":"2026-11-29T12:00:02.400Z","_meta":{"ai.localix/harness":{"id":"claude-acp","name":"Claude Code"},"ai.localix/turn":{"state":"idle","since":"2026-11-29T12:00:02.400Z"}}}],"_meta":{"ai.localix/list":{"cursor":"Lm2pQ7xR4vNa:12","partial":true,"pending":["codex-acp"]}}}}
{"jsonrpc":"2.0","method":"_ai.localix/sessions/pending","params":{"cursor":"Lm2pQ7xR4vNa:14","pending":[]}}
```

When a harness's first read ends, each client hears `_ai.localix/sessions/pending` with what is
still pending (the `created` changes of that read come first). A read that fails ends the wait
too: the harness leaves `pending` and is named in `failed` with the error's code and message (a
harness's own error, one that speaks an ACP version other than v1 and v2, one that did not start,
an answer that is no session list, the daemon ending); it is read again by the next list or
event, never on a clock. A harness that cannot run (missing, speaking neither ACP v1 nor v2,
ending too often, or one that did not start, until it runs for a session or is launched
otherwise) is never started for a read, never pending, and logs nothing on each list. Nor is one
with no session list: a read answered `-32601` (a v1 harness that does not offer `session/list`)
is not asked again while the harness is launched the same way. A client keeps its list current with
`_ai.localix/sessions/changed`, and after a reconnect asks `_ai.localix/sessions/since` with the
last cursor it had instead of reading the whole list. The list needs `sessions.read`.

### Opening a session again

`session/resume` opens a session this client is not watching, in any harness. `replayFrom` says
what history comes first; the daemon sends it to the asker alone, then `replay_complete`, then
the session's live updates, and answers with the options.

| `replayFrom`                                                | What comes before `replay_complete`                                                                                                                      |
| ----------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| absent                                                      | nothing: the session opens with no history                                                                                                               |
| `{"type": "start"}`                                         | the whole history, as the harness replays it                                                                                                             |
| `{"type": "_ai.localix/tail", "turns": n, "bytes": b}`      | the newest `turns` turns (at most 1000) within `bytes` of updates (1 KiB to 16 MiB, 2 MiB when not said)                                                 |
| `{"type": "_ai.localix/after", "cursor": c, "tail": {...}}` | the updates after cursor `c`; if the daemon cannot resume from it, `_ai.localix/session/gap` and then the history (its newest part when `tail` is given) |

A cold open that shows the latest turns first:

```jsonl acp-v2
{"jsonrpc":"2.0","id":5,"method":"session/resume","params":{"sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03","cwd":"/home/ana/shop","mcpServers":[],"replayFrom":{"type":"_ai.localix/tail","turns":1}}}
{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03","update":{"sessionUpdate":"user_message_chunk","messageId":"lxd1-m3","content":{"type":"text","text":"list the files"},"_meta":{"ai.localix/place":{"turn":"4"}}}}}
{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03","update":{"sessionUpdate":"replay_complete"},"_meta":{"ai.localix/cursor":"Kq3vX9mT2bLw:9","ai.localix/history":{"older":"Kq3vX9mT2bLw.1.0","complete":true}}}}
{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03","update":{"sessionUpdate":"state_update","state":"idle","_meta":{"ai.localix/place":{"turn":"4"}}},"_meta":{"ai.localix/cursor":"Kq3vX9mT2bLw:10","ai.localix/at":1795953700000}}}
{"jsonrpc":"2.0","id":5,"result":{"configOptions":[{"type":"select","configId":"model","category":"model","name":"Model","currentValue":"claude-acp/fast","options":[{"groupId":"claude-acp","name":"Claude Code","options":[{"name":"Fast","value":"claude-acp/fast"}],"_meta":{"ai.localix/harness":{"id":"claude-acp","name":"Claude Code"}}}]}],"_meta":{"ai.localix/harness":{"id":"claude-acp","name":"Claude Code"}}}}
```

`ai.localix/history` on `replay_complete` says where older history can be read
(`_ai.localix/session/history` with `before` set to `older`) and whether the daemon keeps all of
it (`complete`). The daemon keeps that history in memory only, bounded, and drops it with the
daemon.

A client that comes back to a session it was following resumes after the last cursor it folded:

```json acp-v2
{
  "jsonrpc": "2.0",
  "id": 6,
  "method": "session/resume",
  "params": {
    "sessionId": "6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03",
    "cwd": "/home/ana/shop",
    "mcpServers": [],
    "replayFrom": {
      "type": "_ai.localix/after",
      "cursor": "Kq3vX9mT2bLw:9",
      "tail": { "turns": 20 }
    }
  }
}
```

A v1 client's `session/load` is a resume with `{"type": "start"}`.

The agents keep a session only once it has a message (ACP v2 session setup, "Session lifecycle":
an agent may skip storing a session that was never prompted, and resuming one it no longer has
fails with `-32002`). So a session with no turn holds nothing in its harness, and a harness
started again (a new daemon on the same folder, as a client of `acp --embedded` starts one per
command, or its own process ended) no longer finds it. The daemon then makes it anew in the same
harness and folder, sets each option it had again where the new session still offers its value
(as this run last saw them, else as the harness last reported them), points its id at the new
session and answers the `session/resume` or `session/load` as for any session. A session that had
a turn and is not found is the harness's `-32002`, naming the daemon's id. Opening needs
`sessions.read`.

### Close and delete

`session/close` stops this client watching and answers `{}`. When the last watcher closes, its
turn is cancelled if that device may cancel; otherwise the turn goes on. `session/delete` cancels
a running turn, deletes the session in its harness, keeps nothing of it, and tells the other
clients (`sessions.delete`).

```jsonl acp-v2
{"jsonrpc":"2.0","id":8,"method":"session/close","params":{"sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03"}}
{"jsonrpc":"2.0","id":8,"result":{}}
{"jsonrpc":"2.0","id":9,"method":"session/delete","params":{"sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03"}}
{"jsonrpc":"2.0","id":9,"result":{}}
```

## Devices and grants

Each connection is one device, and each request passes the gate against that device's grant,
read from `access.toml` on every call (S1 in `AGENTS.md`). A grant decides each capability
`allow`, `ask` or `deny`. The scoped ones count only inside the device's folders and harnesses.

| Capability           | What it covers                                                     | Scoped |
| -------------------- | ------------------------------------------------------------------ | ------ |
| `sessions.read`      | the list, a session's history, a turn as it streams, opening one   | yes    |
| `sessions.prompt`    | prompts and their attachments                                      | yes    |
| `sessions.approve`   | answering an agent's permission requests                           | yes    |
| `sessions.cancel`    | cancelling a turn                                                  | no     |
| `sessions.start`     | starting a session                                                 | yes    |
| `sessions.configure` | a session's options: its model and mode                            | yes    |
| `sessions.delete`    | deleting sessions                                                  | no     |
| `fs.browse`          | looking at folders on the machine (a folder picker)                | yes    |
| `files.read`         | listing and reading files, following their changes, git reads      | yes    |
| `files.write`        | making, renaming, moving and deleting files                        | yes    |
| `git.write`          | changing a folder's repository                                     | yes    |
| `usage.read`         | each harness's plan usage                                          | no     |
| `agents.login`       | signing a harness in or out                                        | no     |
| `mcp.local`          | naming stdio MCP servers, or ones on a loopback or private address | no     |
| `daemon.update`      | updating the daemon and the harnesses                              | no     |
| `devices.manage`     | pairing, changing and revoking devices, answering their asks       | no     |

The built-in profiles: `owner` allows everything; `full` everything but `devices.manage`; `chat`
allows `sessions.read`, `sessions.prompt`, `sessions.approve`, `sessions.cancel`,
`sessions.start`, `files.read` and `usage.read`; `approver` allows `sessions.read`,
`sessions.approve` and `sessions.cancel`; `viewer` allows `sessions.read`, `files.read` and
`usage.read`. A person's own profile extends one and lists what it allows, asks and denies (deny
over ask over allow):

```toml access
[defaults]
pairing_profile = "chat"
ask_timeout_seconds = 60

[profiles.reviewer]
extends = "viewer"
ask = ["sessions.prompt"]
folders = ["~/code"]

[devices.web-3fa2c9d1]
name = "Phone"
profile = "reviewer"
```

A call refused for want of a capability is `-32003`, its `data` the capability and why:

```json acp-v2 session/new
{
  "jsonrpc": "2.0",
  "id": 2,
  "error": {
    "code": -32003,
    "message": "this device may not do that (sessions.start)",
    "data": { "capability": "sessions.start", "reason": "not-granted" }
  }
}
```

| `reason`        | Meaning                                                             |
| --------------- | ------------------------------------------------------------------- |
| `not-granted`   | the grant does not allow it                                         |
| `denied`        | it was asked about and a manager said no                            |
| `timeout`       | nobody answered the ask in time (60 s unless `access.toml` says)    |
| `nobody-to-ask` | the grant says ask, and no device that manages devices is connected |
| `revoked`       | the device was revoked while the call waited                        |

A device revoked or narrowed out loses its connections at once; a link stream closes with
`4403 revoked`.

### Asks

When a grant says `ask`, the call waits while the daemon asks every connected client whose device
manages devices and that advertised the extension. It never asks the device that called. The
first answer wins and the others are withdrawn with `$/cancel_request`. `session` holds for that
session; `always` holds for every call of that connection until it closes. Neither is written into
`access.toml`: a lasting grant is a line there, written by the person.

```jsonl acp-v2
{"jsonrpc":"2.0","id":3,"method":"_ai.localix/access/ask","params":{"device":{"id":"web-3fa2c9d1","name":"Phone"},"capability":"sessions.prompt","target":{"folder":"/home/ana/code/site","harness":"claude-acp"},"method":"session/prompt"}}
{"jsonrpc":"2.0","id":3,"result":{"answer":"once"}}
```

`answer` is `once`, `session`, `always` or `deny`.

## Methods of the extension

Every method below takes params with an optional `_meta` and answers a result with an optional
`_meta`. "Needs" is the capability the gate checks (scoped ones against `root` or the session);
"free" methods pass for every device. Paths inside a `root` are relative to it and may not leave
it; a `root` is an absolute path to a folder that exists and is not the daemon's own (else
`-32602`).

### `_ai.localix/harnesses/list`

Every harness the daemon knows, as it last checked them: the command it looks for, the version
found and the one it was tested with, and lines to install or upgrade it for a person to copy (the
daemon never runs them). Free.

```jsonl acp-v2
{"jsonrpc":"2.0","id":10,"method":"_ai.localix/harnesses/list","params":{}}
{"jsonrpc":"2.0","id":10,"result":{"harnesses":[{"id":"claude-acp","name":"Claude Code","state":"ready","source":"installed"},{"id":"my-agent","name":"My agent","state":"outdated","source":"config","command":"my-agent","found":"1.2.0","tested":"1.4.0","upgrade":"npm install -g my-agent@1.4.0","url":"https://example.com/my-agent"}]}}
```

`state` is `ready`, `outdated` (older than tested; it still runs), `missing` (its command is not
found) or `unsupported` (it speaks neither ACP v1 nor v2). `source` is `installed` (from the
registry), `config` (`harnesses.toml`) or `detected` (found on PATH). An `icon` is a standalone
SVG to draw as an image. `removable` is `true` for a harness `harnesses/remove` takes away (one
added from the registry, or a whole entry of `harnesses.toml`) and absent for any other (one
found on PATH, or an `extends` entry under an id of its own): a client offers to remove only
those. `authMethods`, once the daemon has started the harness, are the ways it
signs in, as its own `initialize` said: each an `id` for `auth/login`, a `name`, and a `kind`
(`agent`: the harness signs the person in itself when asked, perhaps asking the client a link or a
form on the way, [Forms and links](#forms-and-links); `terminal`: the person runs its command in a
terminal; `other`). A `terminal` method is never passed to `auth/login`: its `terminal` says what
to run in an interactive terminal on the daemon's machine, in the shape of ACP's own program to run
(`command`, `args`, `env`): the harness's program as the daemon starts it, then the rest of its
argv and the method's `args`, with `env` the variables its definition sets (`env`, `bind`) and the
method's own (a later one of a name wins). A zero exit status is a sign-in made; then
`auth/status` says so. The daemon's own environment is not repeated (a `passEnv` variable is the
machine's), and `terminal` is told only to a device that may sign the harness in
(`agents.login`): it names the person's folders. Only a client on the daemon's machine can run it;
a client over the link (a phone) cannot, and signs in with an `agent` method, or asks the person
to run the command there.
`preparing`, when the daemon is making harnesses ready, is where that stands, as
`harnesses/preparing` (below) last told it.

### `_ai.localix/harnesses/refresh`

Checks every harness again now (commands on PATH, their versions) and answers the new list with
the ids whose state changed. Asked by a client, never run on a timer. Needs `sessions.start`.

```jsonl acp-v2
{"jsonrpc":"2.0","id":11,"method":"_ai.localix/harnesses/refresh","params":{}}
{"jsonrpc":"2.0","id":11,"result":{"harnesses":[{"id":"claude-acp","name":"Claude Code","state":"ready","source":"installed"},{"id":"my-agent","name":"My agent","state":"ready","source":"config","command":"my-agent","found":"1.4.0","tested":"1.4.0"}],"changed":["my-agent"]}}
```

### `_ai.localix/harnesses/available`

Every agent the ACP registry lists, fetched now: how each would be installed on this machine
(`install`), or why it cannot be (`unavailable`), and whether it is `added`. An `icon` is there
when the daemon keeps one. Needs `daemon.update`.

```jsonl acp-v2
{"jsonrpc":"2.0","id":13,"method":"_ai.localix/harnesses/available","params":{}}
{"jsonrpc":"2.0","id":13,"result":{"agents":[{"id":"example-agent","name":"Example Agent","version":"2.12.1","description":"An agent","install":"npm package, SHA-512 checked, run with node","added":false}]}}
```

### `_ai.localix/harnesses/add`

Installs one of the registry's agents as a harness, as `localixd harness add` does, then checks
the harnesses again and answers the new list with the ids whose state changed, and `notes` the
person should know. Its step is told to every client as `harnesses/preparing` (`kind`
`install`). `force` installs it again when it is added already. One change runs at a time,
between the checks. `-32602` when it may not be added as asked (an id the registry does not list,
one added already, one this machine cannot run); `-32603` when the registry or its build could
not be fetched or checked. Needs `daemon.update`.

```jsonl acp-v2
{"jsonrpc":"2.0","id":14,"method":"_ai.localix/harnesses/add","params":{"id":"example-agent"}}
{"jsonrpc":"2.0","id":14,"result":{"harnesses":[{"id":"example-agent","name":"Example Agent","state":"ready","source":"installed","removable":true}],"changed":["example-agent"],"notes":[]}}
```

With `command`, it adds any ACP agent by its command, one the registry need not list, and the
registry is not read: `id` is the new harness's (lowercase letters, digits and dashes, starting
with a letter), `command.name` what to call it (1 to 80 characters), `command.argv` its literal
argv, never a shell (the command first: an absolute path or a bare name looked up on PATH, never
a relative path), and `command.env` the variables set for it (names `[A-Z_][A-Z0-9_]*`). It is
written into the person's `harnesses.toml` as a whole entry, after their other entries and with
every comment kept, its command as the one it `requires`; the answer is the same as for a registry
agent. A command not found on PATH is written all the same: the harness reads `missing` until it
is installed, and `notes` says so. `-32602` for an id another source or entry already gives
(`force` replaces only a whole entry of `harnesses.toml` with that id, never an `extends` or
`disabled` one, an agent added from the registry or one found on PATH) and for a command the
contract refuses; `-32603` when `harnesses.toml` cannot be read, does not parse or cannot be
edited in place.

```jsonl acp-v2
{"jsonrpc":"2.0","id":16,"method":"_ai.localix/harnesses/add","params":{"id":"my-agent","command":{"name":"My agent","argv":["my-agent","--acp"],"env":{"MY_AGENT_MODE":"acp"}}}}
{"jsonrpc":"2.0","id":16,"result":{"harnesses":[{"id":"my-agent","name":"My agent","state":"missing","source":"config","command":"my-agent","removable":true}],"changed":["my-agent"],"notes":["my-agent is not found here, so my-agent reads missing until it is installed"]}}
```

### `_ai.localix/harnesses/remove`

Takes away a harness whose `removable` is `true`, and answers the list checked again: one no
process of which runs is gone from it, its id among `changed`. A whole entry of `harnesses.toml`
is taken out of the file with its own comments, the rest of the file as the person wrote it; an
agent added from the registry goes with its builds. `-32602` for any other: an `extends` or
`disabled` entry (only the person edits those, in the file), one found on PATH, one unknown.
Needs `daemon.update`.

```jsonl acp-v2
{"jsonrpc":"2.0","id":15,"method":"_ai.localix/harnesses/remove","params":{"id":"example-agent"}}
{"jsonrpc":"2.0","id":15,"result":{"harnesses":[],"changed":["example-agent"]}}
```

### Signing a harness in

ACP's sign-in methods are passed through to the harness a client names in
`_meta["ai.localix/harness"]` (else the default harness), started for it when it is not running:
`auth/login` (with one of the harness's `authMethods`), `auth/logout`, `auth/status`,
`providers/list`, `providers/set` and `providers/disable`. The harness's answer comes back as it
said it, its error too. Each needs `agents.login` on that harness. What a harness says of its
sign-in unasked, `auth/status_update`, is told to every client whose device may sign it in, with
the harness's id in `_meta["ai.localix/harness"]`. The daemon reads no credential and keeps
nothing of what crosses.

```jsonl acp-v2
{"jsonrpc":"2.0","id":16,"method":"auth/status","params":{"_meta":{"ai.localix/harness":{"id":"example-agent"}}}}
{"jsonrpc":"2.0","id":16,"result":{"state":"unauthenticated"}}
{"jsonrpc":"2.0","id":17,"method":"auth/login","params":{"methodId":"browser","_meta":{"ai.localix/harness":{"id":"example-agent"}}}}
{"jsonrpc":"2.0","method":"auth/status_update","params":{"state":"authenticated","_meta":{"ai.localix/harness":{"id":"example-agent"}}}}
{"jsonrpc":"2.0","id":17,"result":{}}
```

A harness that signs in in a terminal lists the method with what to run (its detail's
`authMethods`, [`_ai.localix/harnesses/list`](#ai-localix-harnesses-list)); the client runs it in a
terminal on the daemon's machine, then asks `auth/status`:

```json localix HarnessAuthMethod
{"id":"subscription","name":"Subscription","kind":"terminal","terminal":{"command":"/home/ana/.localixd/agents/example-agent/bin/example-agent-acp","args":["--cli","auth","login"],"env":[{"name":"EXAMPLE_HOME","value":"/home/ana/.example"}]}}
```

A harness with no browser of its own asks the client a link and a code during `auth/login`
([Forms and links](#forms-and-links)), so a client on another machine signs it in the same way.

### `_ai.localix/files/list`

The entries of one folder inside a root, folders first, each by name; at most 5000, then
`truncated`. `modified` is milliseconds since the epoch. Needs `files.read`.

```jsonl acp-v2
{"jsonrpc":"2.0","id":12,"method":"_ai.localix/files/list","params":{"root":"/home/ana/shop","path":"src"}}
{"jsonrpc":"2.0","id":12,"result":{"entries":[{"name":"lib","kind":"dir","modified":1795953000000},{"name":"main.ts","kind":"file","size":15,"modified":1795953100000}],"truncated":false}}
```

### `_ai.localix/files/read`

One file: its text when it is UTF-8 and at most 4 MiB, and always its size, modification time and
SHA-256. `binary` or `tooLarge` say why there is no text. Needs `files.read`; a missing file is
`-32002`.

```jsonl acp-v2
{"jsonrpc":"2.0","id":13,"method":"_ai.localix/files/read","params":{"root":"/home/ana/shop","path":"src/main.ts"}}
{"jsonrpc":"2.0","id":13,"result":{"size":15,"modified":1795953100000,"hash":"3879a5d930ae1999b278a3a498f7de3fd83ba8dae59330fcfa2db31c103ac21d","text":"console.log(1)\n","binary":false,"tooLarge":false}}
```

### `_ai.localix/files/write`

Writes a file whole, atomically. The content is exactly one of `text`, written as its UTF-8 bytes,
and `data`, any bytes (a PDF, an image, an archive) in base64 with the standard alphabet and its
`=` padding. `base` is the hash the write replaces, or `null` for a file that must not exist yet.
A file changed since is left as it is and the write refused with `-32010`. The answer's `hash` is
the SHA-256 of the bytes written, the one `files/read` gives. Needs `files.write`.

A message from a client is at most 32 MiB, so `data` is at most 32 MiB of base64, a file of 24
MiB; in practice a little less, since the message carries the root and the path too. Both
contents, neither, or `data` that is not base64 as an encoder writes it (no line breaks, unused
bits zero) is refused with `-32602`, and its `data` says why.

```jsonl acp-v2
{"jsonrpc":"2.0","id":14,"method":"_ai.localix/files/write","params":{"root":"/home/ana/shop","path":"src/main.ts","text":"console.log(2)\n","base":"3879a5d930ae1999b278a3a498f7de3fd83ba8dae59330fcfa2db31c103ac21d"}}
{"jsonrpc":"2.0","id":14,"result":{"hash":"7a5499dd2b4d51216a401cb51ea0e59154c300e95047683ea2e5fb04568a68f6","size":15}}
{"jsonrpc":"2.0","id":15,"method":"_ai.localix/files/write","params":{"root":"/home/ana/shop","path":"src/main.ts","text":"console.log(3)\n","base":null}}
{"jsonrpc":"2.0","id":15,"error":{"code":-32010,"message":"the file changed since the version given","data":{"path":"src/main.ts","kind":"conflict"}}}
{"jsonrpc":"2.0","id":16,"method":"_ai.localix/files/write","params":{"root":"/home/ana/shop","path":"docs/brief.pdf","data":"JVBERgD//oAK","base":null}}
{"jsonrpc":"2.0","id":16,"result":{"hash":"6e5d110c14584ed3d6a06559e2da8f6ea25c6675ca23001abf751eb7e92760c4","size":9}}
```

A write that gives both `text` and `data` is answered:

```json acp-v2 _ai.localix/files/write
{"jsonrpc":"2.0","id":17,"error":{"code":-32602,"message":"Invalid params","data":"two contents: give `text` or `data`, not both"}}
```

### `_ai.localix/files/mkdir`, `files/rename`, `files/delete`

`mkdir` makes a folder and the folders above it that are missing. `rename` moves a file, folder or
link inside the root, never over something that exists; a link moves as a link. `delete` removes
a file, a link (never what it points to) or a folder, for good: there is no trash, and a folder
with anything in it needs `recursive`. The client confirms a delete first. Each needs
`files.write` and answers `{}`.

```jsonl acp-v2
{"jsonrpc":"2.0","id":16,"method":"_ai.localix/files/mkdir","params":{"root":"/home/ana/shop","path":"src/util"}}
{"jsonrpc":"2.0","id":16,"result":{}}
{"jsonrpc":"2.0","id":17,"method":"_ai.localix/files/rename","params":{"root":"/home/ana/shop","from":"src/util","to":"src/helpers"}}
{"jsonrpc":"2.0","id":17,"result":{}}
{"jsonrpc":"2.0","id":18,"method":"_ai.localix/files/delete","params":{"root":"/home/ana/shop","path":"src/helpers","recursive":true}}
{"jsonrpc":"2.0","id":18,"result":{}}
```

A refused files call is `-32602` with `data.kind`: `outside` (the path leaves the root),
`not-a-file`, `not-a-folder`, `exists` or `not-empty`; a missing entry is `-32002`.

### `_ai.localix/files/search`

Files and folders whose names match `query`, best first, at most `limit` (50 unless said, 200 at
most). In a repository it searches the files git lists (tracked, and untracked ones not ignored);
elsewhere a bounded walk that skips `.git` and `node_modules`. An empty query answers the shortest
paths. Needs `files.read`.

```jsonl acp-v2
{"jsonrpc":"2.0","id":19,"method":"_ai.localix/files/search","params":{"root":"/home/ana/shop","query":"main","limit":10}}
{"jsonrpc":"2.0","id":19,"result":{"matches":[{"path":"src/main.ts","kind":"file"}],"truncated":false}}
```

### `_ai.localix/files/watch` and `files/unwatch`

`watch` sends this connection `_ai.localix/files/changed` for the root until it unwatches or goes
away; watching a root already watched does nothing more. `watch` needs `files.read`; `unwatch` is
free. Both answer `{}`.

```jsonl acp-v2
{"jsonrpc":"2.0","id":20,"method":"_ai.localix/files/watch","params":{"root":"/home/ana/shop"}}
{"jsonrpc":"2.0","id":20,"result":{}}
{"jsonrpc":"2.0","method":"_ai.localix/files/changed","params":{"root":"/home/ana/shop","dirs":["src"],"git":false}}
{"jsonrpc":"2.0","id":21,"method":"_ai.localix/files/unwatch","params":{"root":"/home/ana/shop"}}
{"jsonrpc":"2.0","id":21,"result":{}}
```

### `_ai.localix/git/status`, `git/diff`, `git/branches`, `git/log`

The folder's repository, read with the person's own git. `status` gives the branch, the distance
from its upstream and every changed file (5000 at most). `diff` gives one file's unified diff: the
work tree against the index, or with `staged` the index against the head; an untracked file is
its whole text as added (2 MiB at most). `branches` lists the local branches, the one checked out
and how far each is from its upstream. `log` gives a page of the commits reachable from the head,
newest first: `skip` of them left out, at most `limit` (50 unless said, 200 at most), `more` when
there are others after. Each needs `files.read`.

```jsonl acp-v2
{"jsonrpc":"2.0","id":22,"method":"_ai.localix/git/status","params":{"root":"/home/ana/shop"}}
{"jsonrpc":"2.0","id":22,"result":{"repository":true,"branch":"main","head":"9f2c1e7","ahead":0,"behind":0,"files":[{"path":"new.txt","index":"untracked","worktree":"untracked"}],"truncated":false}}
{"jsonrpc":"2.0","id":23,"method":"_ai.localix/git/diff","params":{"root":"/home/ana/shop","path":"new.txt"}}
{"jsonrpc":"2.0","id":23,"result":{"diff":"diff --git a/new.txt b/new.txt\nnew file mode 100644\n--- /dev/null\n+++ b/new.txt\n@@ -0,0 +1 @@\n+hello\n","truncated":false}}
{"jsonrpc":"2.0","id":24,"method":"_ai.localix/git/branches","params":{"root":"/home/ana/shop"}}
{"jsonrpc":"2.0","id":24,"result":{"repository":true,"current":"main","branches":[{"name":"main","head":"9f2c1e7","upstream":"origin/main","ahead":0,"behind":0,"gone":false}],"truncated":false}}
{"jsonrpc":"2.0","id":25,"method":"_ai.localix/git/log","params":{"root":"/home/ana/shop","limit":1}}
{"jsonrpc":"2.0","id":25,"result":{"commits":[{"hash":"9f2c1e7a4b3d","subject":"first","author":"Ana","date":"2026-11-29T11:58:00Z"}],"more":true}}
```

A folder that is no repository answers `repository: false`.

### `_ai.localix/git/stage`, `git/unstage`, `git/commit`, `git/checkout`, `git/discard`

`stage` puts the paths as they are in the work tree into the index, deletions included;
`unstage` takes them out of the index back to the head. `commit` commits what is staged with the
person's own identity and hooks and answers the commit. `checkout` switches to an existing local
branch. `discard` throws away the work tree changes of the paths: a tracked file goes back to the
index, an untracked one is deleted; the client confirms first. A call names 1 to 1000 paths. Each
needs `git.write`.

```jsonl acp-v2
{"jsonrpc":"2.0","id":26,"method":"_ai.localix/git/stage","params":{"root":"/home/ana/shop","paths":["new.txt"]}}
{"jsonrpc":"2.0","id":26,"result":{}}
{"jsonrpc":"2.0","id":27,"method":"_ai.localix/git/commit","params":{"root":"/home/ana/shop","message":"add new.txt"}}
{"jsonrpc":"2.0","id":27,"result":{"commit":"4e8a0c2b9d1f"}}
{"jsonrpc":"2.0","id":28,"method":"_ai.localix/git/commit","params":{"root":"/home/ana/shop","message":"again"}}
{"jsonrpc":"2.0","id":28,"error":{"code":-32011,"message":"nothing is staged to commit","data":{"kind":"nothing-staged","message":"nothing is staged to commit"}}}
{"jsonrpc":"2.0","id":29,"method":"_ai.localix/git/checkout","params":{"root":"/home/ana/shop","branch":"feature"}}
{"jsonrpc":"2.0","id":29,"error":{"code":-32011,"message":"changes in the work tree would be lost: commit, stash or discard them first","data":{"kind":"would-overwrite","message":"changes in the work tree would be lost: commit, stash or discard them first","paths":["src/main.ts"]}}}
{"jsonrpc":"2.0","id":30,"method":"_ai.localix/git/unstage","params":{"root":"/home/ana/shop","paths":["src/main.ts"]}}
{"jsonrpc":"2.0","id":30,"result":{}}
{"jsonrpc":"2.0","id":31,"method":"_ai.localix/git/discard","params":{"root":"/home/ana/shop","paths":["src/main.ts"]}}
{"jsonrpc":"2.0","id":31,"result":{}}
```

Git's refusals are `-32011` with `data.kind`: `not-a-repository`, `nothing-staged`,
`no-identity`, `unknown-branch`, `would-overwrite` (with the `paths`) or `failed`. A branch name
git would not take, or a path outside the root, is `-32602`.

### `_ai.localix/usage/list`, `usage/refresh`, `usage/watch`, `usage/unwatch`

Each harness's plan usage, as the harness last said it: in the `_meta` of its updates and
answers, or in the answer of its own program asked over stdio, at the places its definition's
`limits` name ([harnesses](harnesses.md#limits-usage-from-the-harness)). A harness without `limits`
is `unavailable` with the reason `not-supported`. The daemon reads no credential, keychain, auth
file or provider endpoint. What a harness last said is kept in `daemon.db`, so after a restart it
is listed at once, with its age. `list`, `refresh` and `watch` answer what the daemon holds now,
with each figure's age (`checkedAt`, `ageMs`) and whether a window has reset since (`stale`). For
a harness whose program is asked, `refresh` asks it again, and `list` or `watch` ask it when its
figure is missing, past a reset or older than five minutes; one ask runs at a time, and the answer
reaches the watchers as `_ai.localix/usage/changed`. `watch` sends this connection
`_ai.localix/usage/changed` whenever a figure changes or goes stale, until it unwatches. Only the
harnesses the device may see are listed. Each needs `usage.read` but `unwatch`, which is free.

```jsonl acp-v2
{"jsonrpc":"2.0","id":32,"method":"_ai.localix/usage/list","params":{}}
{"jsonrpc":"2.0","id":32,"result":{"usage":[{"harness":"claude-acp","state":"ok","windows":[{"id":"five_hour","label":"5-hour","usedPercent":42,"resetsAt":"2026-11-29T15:00:00Z","seenAt":"2026-11-29T12:00:01Z"},{"id":"weekly","label":"Weekly","usedPercent":17.5}],"checkedAt":"2026-11-29T12:00:01Z","ageMs":5000,"stale":false},{"harness":"my-agent","state":"unavailable","reason":"not-supported","windows":[],"checkedAt":"2026-11-29T12:00:06Z","ageMs":0,"stale":false}]}}
{"jsonrpc":"2.0","id":33,"method":"_ai.localix/usage/watch","params":{}}
{"jsonrpc":"2.0","id":33,"result":{}}
{"jsonrpc":"2.0","id":34,"method":"_ai.localix/usage/refresh","params":{}}
{"jsonrpc":"2.0","id":34,"result":{"usage":[]}}
{"jsonrpc":"2.0","id":35,"method":"_ai.localix/usage/unwatch","params":{}}
{"jsonrpc":"2.0","id":35,"result":{}}
```

### `_ai.localix/machine/info`

The machine's system, release, kernel, processor, name, host name, processors and memory (bytes),
and the daemon's version, start and uptime. Free.

```jsonl acp-v2
{"jsonrpc":"2.0","id":36,"method":"_ai.localix/machine/info","params":{}}
{"jsonrpc":"2.0","id":36,"result":{"os":"linux","osName":"Ubuntu 24.04.1 LTS","kernel":"6.8.0-48-generic","arch":"x64","name":"Build box","hostname":"build-box","cpus":4,"memory":17179869184,"daemon":{"version":"0.1.0","startedAt":"2026-11-29T09:00:00Z","uptimeSeconds":10800}}}
```

### `_ai.localix/sessions/since`

The changes to the session list after a cursor (from `session/list` or a
`_ai.localix/sessions/changed`), the last one per session, that this client may list. `reset`
says the changes are no longer kept or the cursor is of another daemon run: read `session/list`
again. `pending` names the harnesses still being read for the first time, absent when none is.
Needs `sessions.read`.

```jsonl acp-v2
{"jsonrpc":"2.0","id":37,"method":"_ai.localix/sessions/since","params":{"cursor":"Lm2pQ7xR4vNa:12"}}
{"jsonrpc":"2.0","id":37,"result":{"changes":[{"op":"updated","sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03","session":{"sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03","cwd":"/home/ana/shop","title":"list the files","updatedAt":"2026-11-29T12:00:02.400Z","_meta":{"ai.localix/harness":{"id":"claude-acp","name":"Claude Code"},"ai.localix/turn":{"state":"idle","since":"2026-11-29T12:00:02.400Z"}}},"cursor":"Lm2pQ7xR4vNa:15"}],"cursor":"Lm2pQ7xR4vNa:15"}}
{"jsonrpc":"2.0","id":38,"method":"_ai.localix/sessions/since","params":{"cursor":"ZZ0aYb1cXd2e:3"}}
{"jsonrpc":"2.0","id":38,"result":{"changes":[],"cursor":"Lm2pQ7xR4vNa:15","reset":true}}
```

### `_ai.localix/session/rename`

Gives a session the person's title. The daemon keeps it over any title the harness gives: the
list shows it (`_ai.localix/sessions/changed`, `updated`), the asker is answered, and every watcher
of the session is told it as a `session_info_update`, as it is told when the harness names the
session later. `-32002` for a session the daemon does not know. Needs `sessions.prompt`.

```jsonl acp-v2
{"jsonrpc":"2.0","id":37,"method":"_ai.localix/session/rename","params":{"sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03","title":"Fix the checkout page"}}
{"jsonrpc":"2.0","id":37,"result":{}}
```

### `_ai.localix/session/history`

A page of the history the daemon keeps of a session, older than `before` (a mark a tail or an
earlier page gave), oldest first, within `turns` and `bytes` as a tail takes them. Each update is
an ACP `SessionUpdate` as `session/update` carries it. `older` marks the page before this one;
`expired` says the history the mark was in is no longer kept: open the session again. Needs
`sessions.read`.

```jsonl acp-v2
{"jsonrpc":"2.0","id":39,"method":"_ai.localix/session/history","params":{"sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03","before":"Kq3vX9mT2bLw.1.0","turns":5}}
{"jsonrpc":"2.0","id":39,"result":{"complete":true,"updates":[{"sessionUpdate":"user_message_chunk","messageId":"lxd1-m1","content":{"type":"text","text":"hello"},"_meta":{"ai.localix/place":{"turn":"1"}}}]}}
{"jsonrpc":"2.0","id":40,"method":"_ai.localix/session/history","params":{"sessionId":"6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03","before":"AAAAAAAAAAAA.9.0"}}
{"jsonrpc":"2.0","id":40,"result":{"complete":false,"expired":true,"updates":[]}}
```

### `_ai.localix/devices/invite`

Holds a one-time invite for one more browser, by the nameplate and pre-shared key of a pairing
code the caller made ([link.md](link.md#pairing-codes)). The browser that pairs with it within ten
minutes becomes a device of `profile` (`chat` unless named), called `name` or what it calls
itself. The invite lives in the running daemon's memory and is taken by the first pairing that
names its nameplate, whether that pairing succeeds or not. Answers when the invite runs out.
Needs `devices.manage`.

```jsonl acp-v2
{"jsonrpc":"2.0","id":42,"method":"_ai.localix/devices/invite","params":{"nameplate":"0121137c3eb14b8d52a51d92c8b59e12","psk":"cc5515534fa912e1cd5be139f7f71fb1ae470c6daac4d3996a78762d1e51a960","profile":"chat","name":"Tablet"}}
{"jsonrpc":"2.0","id":42,"result":{"until":"2026-11-29T12:10:00Z"}}
```

### `_ai.localix/devices/list`

This machine's devices and the profiles an invite may name (built-in ones first). A device that
manages devices sees every row; any other sees its own alone. Free.

```jsonl acp-v2
{"jsonrpc":"2.0","id":43,"method":"_ai.localix/devices/list","params":{}}
{"jsonrpc":"2.0","id":43,"result":{"devices":[{"id":"local","name":"This machine","profile":"owner"},{"id":"web-3fa2c9d1","name":"Phone","profile":"chat","fingerprint":"4CYE-TXT4-4F3T-FY8J","created":"2026-11-28T09:14:03Z","lastSeen":"2026-11-29T11:59:40Z"}],"profiles":["owner","full","chat","approver","viewer","reviewer"]}}
```

### `_ai.localix/devices/revoke`

Revokes a device as `localixd devices revoke` does: its tokens or key and its grant go, and its
live connections close (a link stream with `4403 revoked`). `local` cannot be revoked, nor the
last device of the `owner` profile. Needs `devices.manage`.

```jsonl acp-v2
{"jsonrpc":"2.0","id":44,"method":"_ai.localix/devices/revoke","params":{"device":"web-3fa2c9d1"}}
{"jsonrpc":"2.0","id":44,"result":{}}
```

## Notifications of the extension

The daemon sends these to clients that advertised the extension, each only to devices that may
read what it says.

`_ai.localix/sessions/changed`: a session this client could list was created (one made here: at
its first turn), updated (its turn
started, waits on the person or ended, its title changed) or deleted, here or by the harness
outside the daemon. `session` is the entry as `session/list` would give it now, absent for
`deleted`; `cursor` is the list's place after the change.

```json acp-v2
{
  "jsonrpc": "2.0",
  "method": "_ai.localix/sessions/changed",
  "params": {
    "op": "deleted",
    "sessionId": "6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03",
    "cursor": "Lm2pQ7xR4vNa:16"
  }
}
```

`_ai.localix/sessions/pending`: a harness's first read ended, whole or failed.

```json acp-v2
{
  "jsonrpc": "2.0",
  "method": "_ai.localix/sessions/pending",
  "params": {
    "cursor": "Lm2pQ7xR4vNa:14",
    "pending": [],
    "failed": [
      {
        "harness": "codex-acp",
        "code": -32603,
        "message": "Codex did not start; `localixd harness check codex-acp` says why"
      }
    ]
  }
}
```

`_ai.localix/harnesses/changed`: a harness was installed, upgraded, removed or found missing.
It carries every harness the device may use, as `harnesses/list` gives them, and the ids that
changed.

```json acp-v2
{
  "jsonrpc": "2.0",
  "method": "_ai.localix/harnesses/changed",
  "params": {
    "harnesses": [
      { "id": "claude-acp", "name": "Claude Code", "state": "ready", "source": "installed" }
    ],
    "changed": ["codex-acp"]
  }
}
```

`_ai.localix/harnesses/preparing`: the daemon is making harnesses ready
([harnesses](harnesses.md#adapters-installed-on-their-own)), sent whole each time a step moves.
A step's `kind` is `registry` (the registry's first fetch), `runtime` (a Node.js of the daemon's
own), `adapter` (one adapter installed or upgraded, with its `harness`, `name` and `version`) or
`install` (an agent a client asked to add, with its `harness`);
its `state` is `waiting`, `running`, `done` or `failed`, with an `error` when it failed. `done` is
true once every step has ended; `harnesses/changed` follows. Steps of a harness the device may
not use are left out.

```json acp-v2
{
  "jsonrpc": "2.0",
  "method": "_ai.localix/harnesses/preparing",
  "params": {
    "steps": [
      { "kind": "adapter", "harness": "claude-acp", "name": "Claude Code", "version": "0.13.0", "state": "done" },
      { "kind": "adapter", "harness": "codex-acp", "name": "Codex", "version": "0.4.0", "state": "running" }
    ],
    "done": false
  }
}
```

`_ai.localix/usage/changed`: a harness's usage reads differently now (after `usage/watch`).

```json acp-v2
{
  "jsonrpc": "2.0",
  "method": "_ai.localix/usage/changed",
  "params": {
    "usage": [
      {
        "harness": "claude-acp",
        "state": "ok",
        "windows": [{ "id": "five_hour", "label": "5-hour", "usedPercent": 43 }],
        "checkedAt": "2026-11-29T12:03:00Z",
        "ageMs": 0,
        "stale": false
      }
    ]
  }
}
```

`_ai.localix/files/changed`: folders under a watched root changed. `dirs` are the folders whose
entries or files changed (`""` is the root), or `null` when too much changed to say: read again
what is open. `git` says something under `.git` changed; `dropped` says the daemon stopped
watching the root (the least recently used goes first).

```json acp-v2
{
  "jsonrpc": "2.0",
  "method": "_ai.localix/files/changed",
  "params": { "root": "/home/ana/shop", "dirs": null, "git": true, "dropped": false }
}
```

`_ai.localix/session/gap`: a watcher did not get every update of a session after its cursor.
`restart` (the cursor is of another run of the stream) and `expired` (older than the daemon keeps)
mean the whole history follows: drop what was folded. `behind` means the client read too slowly;
it resumes after `cursor`.

```json acp-v2
{
  "jsonrpc": "2.0",
  "method": "_ai.localix/session/gap",
  "params": {
    "sessionId": "6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03",
    "reason": "behind",
    "cursor": "Kq3vX9mT2bLw:120"
  }
}
```

`_ai.localix/session/state`: what runs in a session, for a v1 client that put
`ai.localix/state` in its `clientCapabilities._meta`, and only for it. It is v2's `state_update`
of that session, a snapshot each time: `state` (`running`, `idle`, `requires_action`, `unknown`
or another the harness names), `stopReason` when the harness gave one, and `background`, every
piece of work running beside the turn, its items exactly as the harness sent them: a command
(`terminal`, `terminalId`), a tool call's watcher, workflow or wakeup (`tool_call`, `toolCallId`),
a subagent with anything running (`subagent`, `sessionId`), or a `_` kind of the harness's own.
No `background` means the harness does not report it, not that nothing runs; `[]` means nothing
runs. `_meta` is the `session/update`'s own, its cursor among it. A subagent's own session's
snapshot comes under the subagent's `sessionId`, to a client that took `subagents`. It comes in
order with the session's other updates; a client that opens a session while a turn runs gets
that turn's snapshots from its start, as a v2 client gets its `state_update`s, and nothing kept
from turns before.

```json acp-v1
{
  "jsonrpc": "2.0",
  "method": "_ai.localix/session/state",
  "params": {
    "sessionId": "6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03",
    "state": "idle",
    "stopReason": "end_turn",
    "background": [
      { "type": "terminal", "terminalId": "toolu_01B6" },
      { "type": "tool_call", "toolCallId": "toolu_01C2" },
      { "type": "subagent", "sessionId": "9a4e7c21-55d0-4b8e-a1f3-2c6d8e0b7f14" }
    ],
    "_meta": { "ai.localix/cursor": "Kq3vX9mT2bLw:130", "ai.localix/at": 1764460800000 }
  }
}
```

`_ai.localix/session/terminal`: a command's output, for a v1 client that put
`ai.localix/terminals` in its `clientCapabilities._meta`, and only for it. `update` is the v2
`terminal_update` or `terminal_output_chunk` exactly as the harness sent it (`command`, `output`
and `data` in base64, `exitStatus`); `_meta` is the `session/update`'s own, its cursor among it.
It comes in order with the session's other updates.

```json acp-v1
{
  "jsonrpc": "2.0",
  "method": "_ai.localix/session/terminal",
  "params": {
    "sessionId": "6f1c2a9e-3b7d-4e21-9c4f-8a2d5e7b1c03",
    "update": {
      "sessionUpdate": "terminal_update",
      "terminalId": "toolu_01B6",
      "output": { "data": "aGVsbG8K" }
    },
    "_meta": { "ai.localix/cursor": "Kq3vX9mT2bLw:121", "ai.localix/at": 1764460800000 }
  }
}
```

`_ai.localix/access/changed`: this connection's device was granted something else
(`access.toml` changed, read again by the daemon's watch of it): the whole new grant, as
`initialize` gave it. What the client asks next is gated by it.

```json acp-v2
{
  "jsonrpc": "2.0",
  "method": "_ai.localix/access/changed",
  "params": {
    "access": {
      "device": "web-3fa2c9d1",
      "name": "Phone",
      "decisions": {
        "sessions.read": "allow",
        "sessions.prompt": "deny",
        "sessions.approve": "deny",
        "sessions.cancel": "deny",
        "sessions.start": "deny",
        "sessions.configure": "deny",
        "sessions.delete": "deny",
        "fs.browse": "deny",
        "files.read": "allow",
        "files.write": "deny",
        "git.write": "deny",
        "usage.read": "allow",
        "agents.login": "deny",
        "mcp.local": "deny",
        "daemon.update": "deny",
        "devices.manage": "deny"
      }
    }
  }
}
```

The one request the daemon sends a client of its own is `_ai.localix/access/ask`
([Asks](#asks)).

## `_meta` keys

Only the daemon writes `ai.localix/*` keys, after it has cut them from whatever a client or a
harness sent (D4); between a client and a harness only trace keys cross. A client writes two:
`ai.localix/protocol` in its `initialize`, and `ai.localix/harness` on `session/new` and
`session/options`.

| Key                    | Where                                                                                                                                                        |
| ---------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `ai.localix/protocol`  | `capabilities._meta` of `initialize`, both ways                                                                                                              |
| `ai.localix/daemon`    | the `initialize` result's `_meta`                                                                                                                            |
| `ai.localix/harness`   | a session (`session/new`, `session/resume` results), each list entry and each model group; on `session/new` and `session/options` params, the harness picked |
| `ai.localix/turn`      | each list entry, and the session of `_ai.localix/sessions/changed`                                                                                           |
| `ai.localix/list`      | the `session/list` result                                                                                                                                    |
| `ai.localix/cursor`    | the params of every `session/update` the daemon sends a watcher, and of `replay_complete`                                                                    |
| `ai.localix/at`        | the params of every numbered `session/update`                                                                                                                |
| `ai.localix/place`     | the update of every numbered `session/update`, live or as history; not the `replay_complete` the daemon makes itself                                        |
| `ai.localix/prompt`    | a live `user_message` or `user_message_chunk` for a prompt                                                                                                   |
| `ai.localix/history`   | the `replay_complete` of a tail                                                                                                                              |
| `ai.localix/subagent`  | an update made by, or launching, a subagent the harness runs in the session                                                                                  |
| `ai.localix/approvals` | a mode value under which the agent acts without asking                                                                                                       |
| `ai.localix/terminals` | `clientCapabilities._meta` of a v1 client's `initialize`: it takes a command's output                                                                        |
| `ai.localix/state`     | `clientCapabilities._meta` of a v1 client's `initialize`: it takes each `state_update`                                                                       |

`ai.localix/harness` on a session or a list entry is the harness's id and name; on `session/new`
and `session/options` it is the id alone:

```json localix HarnessMeta
{ "id": "claude-acp", "name": "Claude Code" }
```

```json localix HarnessPick
{ "id": "codex-acp" }
```

`ai.localix/turn` is the turn's state (`idle`, `running`, or `waiting` on the person) and since
when:

```json localix ai.localix/turn
{ "state": "waiting", "since": "2026-11-29T12:00:05Z" }
```

`ai.localix/list` is where the list stood when it was read, and the harnesses still being read:

```json localix ai.localix/list
{ "cursor": "Lm2pQ7xR4vNa:12", "partial": true, "pending": ["codex-acp"] }
```

`ai.localix/cursor` is an update's place in its session's stream, `<epoch>:<seq>`. The epoch is
random, one per run of the stream (8 to 32 URL-safe characters); `seq` counts that run's updates
from 1, and 0 is the place before the first. A client keeps the last cursor it folded and gives
it back in `replayFrom` `_ai.localix/after`.

```json localix ai.localix/cursor
"Kq3vX9mT2bLw:42"
```

`ai.localix/at` is when the daemon first saw the update, in milliseconds since the epoch:

```json localix ai.localix/at
1795953600000
```

`ai.localix/place` is the turn an update belongs to and, on what the agent said or did, the
answer. The ids are opaque, given once and the same wherever the update is sent again, so a
client can group a turn's updates however they arrive.

```json localix ai.localix/place
{ "turn": "2", "answer": "3" }
```

`ai.localix/prompt` carries the `idempotencyKey` of the prompt a user message reports:

```json localix ai.localix/prompt
{ "idempotencyKey": "5d0e9a43-1c7b-4f6e-8a21-9b3c2d4e5f60" }
```

`ai.localix/history`, on the `replay_complete` that ends a tail, says where the history before
it is read (`older`, a mark for `_ai.localix/session/history`'s `before`) and whether the daemon
keeps all of it. `older` is absent when nothing older is kept:

```json localix ai.localix/history
{ "older": "Kq3vX9mT2bLw.1.40", "complete": true }
```

A subagent a harness runs in a session of its own is said by ACP's `subagent_update` in the
session that started it, which names the subagent's `sessionId`. The daemon follows that session
from then on: each `session/update` the harness sends in it goes to the watchers of the session
that started it, as it came, under the subagent's own `sessionId` (the one the `subagent_update`
named), in order with the parent's; a subagent that subagent starts is followed the same way, and
its questions are put to those watchers too. A `session_message` between the two (the subagent's task
and its report, sent in both sessions) names the parent by the session id the client knows, not
the harness's own. Nothing in it is learnt as the parent's: its `state_update`
does not end the parent's turn, and its `config_option_update` is not passed on. A client
watching the parent stops a subagent's work with `session/cancel` on the subagent's `sessionId`
(when its `capabilities` offer `cancel`); the daemon passes it to the harness and the parent
goes on. From anyone else it is ignored. A v1 client gets
these under its `subagents` capability, as `subagent_update` itself ([versions.md](versions.md)).

`ai.localix/subagent`, in an update's own `_meta`, marks an update a subagent made (`parent`, the
id of the tool call that launched it), the update that launches one (`launch`, with the
subagent's `name` when the harness says it), its `report`, and whether it runs in the
`background`. Which updates these are, the daemon reads from the harness's definition
(`subagents`), by paths into the update; a path that begins with `_meta` is read in the `_meta`
the harness sent, of which nothing else is passed on. A harness without `subagents` has no
update marked:

```json localix ai.localix/subagent
{ "launch": { "name": "explore" }, "background": true }
```

`ai.localix/approvals` is `false` on a value of a mode option under which the agent runs every
tool without asking (the harness's `unguardedModes`), so a client can warn before choosing it.
It is on each such value of a select the harness marks `mode` (or names `mode` with no
category), wherever the daemon presents a session's options:

```json localix ai.localix/approvals
false
```

## Errors

Error answers are JSON-RPC errors with ACP's codes; a v1 client gets the same codes.

| Code     | Meaning                                                                                                    |
| -------- | ---------------------------------------------------------------------------------------------------------- |
| `-32601` | no such method, or one the other side does not offer                                                       |
| `-32602` | params that do not parse, a folder that is not real, a value a select does not offer, a refused files call |
| `-32603` | the daemon or the machine failed (`data.details`), a harness that did not start                            |
| `-32002` | a resource not found: a file, a session the harness no longer has                                          |
| `-32003` | refused for want of a capability (`data`: `AccessRefusal`)                                                 |
| `-32010` | a file changed since the `base` a write gave                                                               |
| `-32011` | git refused the change (`data`: `GitRefusal`)                                                              |
| `-32022` | `initialize` asked for a version the daemon does not speak (`data.supported`)                              |
| `-32800` | the request was cancelled                                                                                  |

```json localix AccessRefusal
{ "capability": "mcp.local", "reason": "denied" }
```

```json localix GitRefusal
{
  "kind": "would-overwrite",
  "message": "changes in the work tree would be lost: commit, stash or discard them first",
  "paths": ["src/main.ts"]
}
```

## The schema of the extension

`ai.localix.schema.json` has the form of ACP's own schema, so one reader takes both files the same
way. A client in another language can generate its types, method tables and decoders from the
two files together; [the SDK](sdk.md) is that, done for TypeScript.

`x-methods` lists the methods by the side that handles them. `agent` holds what a client calls
and the daemon answers: every method in [Methods of the extension](#methods-of-the-extension).
`client` holds what the daemon sends a client: the request `_ai.localix/access/ask` and every
notification in [Notifications of the extension](#notifications-of-the-extension). An entry names
its shapes by reference, `request` and `result` for a request, `notification` for a notification:

```jsonc
"_ai.localix/machine/info": {
  "request": "#/$defs/MachineInfoParams",
  "result": "#/$defs/MachineInfoResult",
  "description": "The machine's system, processor, name and memory, and the daemon's version and uptime."
}
```

Each of those shapes names its side and its method back, so a type can be read without the table:
`MachineInfoParams` has `"x-side": "agent"` and `"x-method": "_ai.localix/machine/info"`. No other
shape has them, and no shape belongs to two methods.

`x-meta` lists each [`_meta` key](#meta-keys) with the places it is put. A place has `on`, where
it is in words; `schema`, the shape of the value; and `in`, the types whose own `_meta` carries
the key there:

```jsonc
"ai.localix/turn": [
  {
    "on": "each session/list entry and the session of _ai.localix/sessions/changed",
    "schema": { "$ref": "#/$defs/TurnMeta" },
    "in": ["SessionInfo", "SessionEntry"]
  }
]
```

A name in `in` is a type of this file if it is there, else of ACP v2 (`SessionInfo` is ACP's,
`SessionEntry` the extension's); no name is in both. A name may be a union, and then each of its
variants carries the key. A key a client writes has a place of its own: `ai.localix/harness` is
read on `NewSessionResponse`, `SessionInfo` and the rest, and written on `NewSessionRequest` and
`SessionOptionsRequest`.

`x-errors` gives each error code the daemon adds `data` to (`-32003`, `-32011`) its message and
the shape of that `data` ([Errors](#errors)).

`cargo test -p localixd-contracts --test schema_form` holds this form, and
`--test schema` holds the daemon's own types to the file both ways.

## Where the contract and the daemon differ

Every method, notification and `_meta` key of `ai.localix.schema.json`, and every ACP v2 piece
`crates/contracts/src/protocol/` marks done, is what the core serves. What ACP leaves to an agent
and the daemon does not take up yet:

- The unstable methods and capabilities the tables call unstable (`session/fork`,
  `session/archive`, `session/status` and the like): `-32601`,
  never advertised.
