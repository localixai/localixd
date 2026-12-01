# @localix-ai/localixd-sdk

The TypeScript client of [localixd](../README.md). It speaks ACP v2 and the daemon's
`_ai.localix/*` extension, with every type and decoder generated from the daemon's own schemas.
It is for anyone writing a client: an editor extension, a web app behind a relay, a script. Each
of them takes this package instead of keeping its own copy of the contract. Its version is the
daemon's, so a client takes the version of the daemon it speaks to:

```sh
npm install @localix-ai/localixd-sdk
```

What it does:

- `src/generated/` is what `flowapi rpc` writes from two schemas, for the client side alone: ACP
  v2 as the daemon pins it (`crates/contracts/schema/acp-sdk/schema.unstable.json`) and the
  extension over it (`crates/contracts/tests/fixtures/ai.localix.schema.json`). It holds the
  types, the method tables of each side, the `_meta` keys and the types that carry them, the
  error codes, a decoder for each type a client receives, and the client's peer. Nobody edits it
  by hand.
- Every request, result and notification that arrives is checked against the schema before a
  handler or a caller sees it. The daemon's `_meta` keys are read with `readMeta`, which decodes
  each by the type that carries it.
- An update kind, a content block or a config option the daemon adds later arrives as the union's
  catch-all, so an older client keeps working.
- What the daemon sends reaches code in the order it was sent.
- The core does no I/O: `connect` takes a `Transport`, and `@localix-ai/localixd-sdk/node` has
  Node's two. A webview or a browser passes its own.
- It keeps no cache and no session store. The daemon owns both.

## Connecting

```ts
import { connect, readMeta } from '@localix-ai/localixd-sdk'
import { stdioTransport } from '@localix-ai/localixd-sdk/node'

let lastCursor: string | undefined

const conn = await connect({
  transport: stdioTransport(),
  client: { name: 'my-client', version: '1.0.0' },
  capabilities: { elicitation: { form: {} } },
  handlers: {
    'session/request_permission': async ({ options }) => {
      const first = options[0]
      return first === undefined
        ? { outcome: { outcome: 'cancelled' } }
        : { outcome: { outcome: 'selected', optionId: first.optionId } }
    },
  },
  notifications: {
    'session/update': (update) => {
      const cursor = readMeta('UpdateSessionNotification', update, 'ai.localix/cursor')
      if (cursor.ok && cursor.value !== undefined) lastCursor = cursor.value
    },
  },
})

const { sessions } = await conn.acp.request('session/list')
if (conn.localix !== null) {
  const machine = await conn.localix.request('_ai.localix/machine/info')
}
```

`stdioTransport()` starts `localixd acp`, which reaches the shared `serve` and starts one when none
runs. `connect` sends `initialize` (ACP v2) with the client's capabilities and the extension
advertised (`ai.localix/protocol` in `capabilities._meta`), then checks the answer:

| The daemon answered                                               | `connect` gives                                                                                                              |
| ----------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| v2, the extension with this SDK's number                          | `localix`: the `_ai.localix/*` methods, with `localix.daemon` (`ai.localix/daemon`: version, harnesses, this device's grant) |
| v2, no extension (another ACP agent)                              | `localix: null`; plain ACP in `acp`                                                                                          |
| the extension with another number                                 | rejects with `ConnectError`, `failure.kind === 'protocol'`                                                                   |
| another ACP version, an error, no answer, a key that does not fit | rejects with `ConnectError`, `failure.kind` `version`, `refused`, `peer` or `meta`                                           |

The types hold the rest. `conn.localix` is reached only after its `null` check. A method the
daemon does not have does not compile, an extension method is not on `acp` and ACP's are not on
`localix`, and a request's params and result are its method's.

### Options

| Option          | What it is                                                                                                                               |
| --------------- | ---------------------------------------------------------------------------------------------------------------------------------------- |
| `transport`     | the way to the daemon (see [Transports](#transports))                                                                                    |
| `client`        | this client's name and version, as `initialize` names it                                                                                 |
| `capabilities`  | the ACP capabilities the client has; the extension's advertisement is added to their `_meta`                                             |
| `handlers`      | answers to the daemon's requests; `session/request_permission` is required, the others are answered "method not found" when left out     |
| `notifications` | a handler per notification, ACP's and the extension's; one without a handler is let go                                                   |
| `signal`        | aborting it gives up on `initialize`                                                                                                     |
| `timeoutMs`     | how long to wait for the `initialize` answer                                                                                             |
| `timers`        | the timers requests wait with; the platform's when not given                                                                             |
| `turn`          | how the peer waits a turn of the event loop ([Wire order](#wire-order)); `setImmediate`, `MessageChannel` or `setTimeout` when not given |
| `onIssue`       | told what the peer could not hand to code: a frame it could not read, a stray answer                                                     |

### The connection

| Field             | What it is                                                                                                               |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------ |
| `acp`             | plain ACP v2: `request` and `notify` for every agent method but the extension's                                          |
| `localix`         | the extension's methods with `protocol` and `daemon`, or `null` when the daemon did not advertise it                     |
| `protocolVersion` | `2`                                                                                                                      |
| `agent`           | the daemon's whole `initialize` answer                                                                                   |
| `daemon`          | what the daemon said of itself and this device (`ai.localix/daemon`), or `null`                                          |
| `ended`           | settles when the transport has ended, with the reason when it is known ([Ownership and the end](#ownership-and-the-end)) |
| `close()`         | ends the connection: requests in flight fail and the transport closes                                                    |

### Why it rejects

`ConnectError.failure` says why, with what is known:

| `failure.kind` | What happened                                                                                                        | Also on it                                                     |
| -------------- | -------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------- |
| `refused`      | the daemon answered `initialize` with an error                                                                       | `error`, the `RpcError`                                        |
| `peer`         | no answer: the transport ended, the time ran out, the signal aborted, or the answer did not fit `InitializeResponse` | `error`, the `PeerError`                                       |
| `version`      | the daemon answered an ACP version other than 2                                                                      | `answered`                                                     |
| `protocol`     | the daemon speaks another number of the extension; the older side should update                                      | `sdk`, `daemon`, and `version` (the daemon's, when it said it) |
| `meta`         | one of the daemon's `_meta` keys on the answer does not fit, or one it needs is missing                              | `key`, and the decoder's `error` with its path                 |

The message names the same, ready to show a person. `refused` and `peer` also carry the error as
the `cause`.

### The handshake without a connection

A core that owns no transport, such as a webview's state machine or its tests, can run the
handshake itself. `initializeParams(client, capabilities)` is what `connect` sends.
`checkInitialize(answer)` is how it judges the answer, as a pure function:

- `{ ok: true, extension: true, daemon }`: the extension, and what the daemon said of itself;
- `{ ok: true, extension: false, daemon }`: plain ACP (`daemon` may be `null`);
- `{ ok: false, failure }`: the `version`, `protocol` or `meta` failure above.

`ACP_VERSION` (2), `LOCALIX_PROTOCOL` (the extension's number, 4 today) and `PROTOCOL_KEY` are
exported for the same use.

## The daemon's `_meta` keys

The daemon puts its own keys (`ai.localix/*`) in the `_meta` of standard ACP messages: a
session's harness, an update's cursor in its stream, the turn an update belongs to. The peer
passes `_meta` through as it came, so a key is decoded where it is read:

```ts
const read = readMeta('UpdateSessionNotification', update, 'ai.localix/cursor')
if (!read.ok) report(read.error) // the value did not fit the schema
else if (read.value !== undefined) use(read.value) // a string, typed as the schema's Cursor
```

The first argument names the type that carries the key, by its generated name. `read` is
`{ ok: true, value: undefined }` when the key is absent, the decoded value when it fits, and the
decoder's error when it does not. `ReceivedCarriers` lists every type a client receives with the
keys it may carry. A key the schemas do not put on that type, or a type only a client sends (such
as `NewSessionRequest`), does not compile.

## Open unions

ACP's unions are open: a later daemon may send an update kind this SDK does not know, and it
arrives as the union's catch-all. For each such union there is `Known<Name>`, the variants this
SDK knows, and `isKnown<Name>(value)`, the guard that narrows to it. There are 21 pairs, among
them `KnownSessionUpdate` and `KnownContentBlock`. A `switch` on the tag after the guard is
exhaustive over what is known:

```ts
import { isKnownSessionUpdate } from '@localix-ai/localixd-sdk'

if (isKnownSessionUpdate(update.update)) {
  switch (update.update.sessionUpdate) {
    case 'agent_message_chunk':
      // ...
      break
    // every known kind, checked by the compiler
  }
}
```

## Wire order

What arrives reaches code in the order it was sent, across lines, chunks and batches. After an
answer settles a request, nothing more is handed to code until a turn of the event loop has
passed, so the code awaiting that answer runs first, however many `await`s deep. A session's
first `session/update` never reaches a handler before the `session/new` answer that made the
session. Handlers that await are not serialized: the next message does not wait for one to
finish.

## Transports

A transport carries one JSON-RPC message at a time:

```ts
const transport: Transport = {
  send: (text) => port.postMessage(text),
  start: (listener) => {
    port.onMessage((text) => listener.message(text))
    port.onClose((reason) => listener.end(reason))
  },
  close: () => port.close(),
}
```

`start` is called once, before anything is sent. A channel that hands over values already
parsed, such as a webview's `postMessage` of an object, calls `listener.value(message)` instead
of `listener.message(text)`: the message is checked and ordered as text is, without a second
parse.

### Ownership and the end

The transport belongs to the host. `connect` never closes it. When `connect` rejects, it stops its
own peer, so nothing more is sent on the transport or handed to code, and it leaves the transport
open for the host to close, keep or try again on. Once connected, `conn.close()` closes it.

When the transport ends (`listener.end`), three things happen in order: every message that
arrived before the end is still handed to code, then the requests still waiting fail as closed,
then `conn.ended` settles.

### stdio

`stdioTransport(options)` from `@localix-ai/localixd-sdk/node` starts `localixd acp` and frames
its lines. Options:

| Option        | What it is                                                                          |
| ------------- | ----------------------------------------------------------------------------------- |
| `command`     | the program; `localixd` on PATH when not given                                      |
| `args`        | its arguments; `['acp']` when not given (`['acp', '--embedded']` serves on its own) |
| `cwd`, `env`  | where it runs and its environment; this process's when not given                    |
| `stderr`      | its log: `'inherit'` (the default), `'ignore'`, or a function given the text        |
| `onDropped`   | told the count of lines dropped for being over 64 MiB                               |
| `onSpawn`     | told `{ pid }` once the process has started; not called when it could not start     |
| `windowsHide` | no console window on Windows                                                        |

What it returns is a `Transport` with two controls of its own:

| Call                                   | What it does                                                                                                                                                     |
| -------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `close()`                              | ends the process's input, which stops `localixd acp`; requests it read before are still answered                                                                 |
| `close({ killAfterMs, forceAfterMs })` | the same, then `SIGTERM` if it still runs `killAfterMs` later, then `SIGKILL` if it still runs `forceAfterMs` after that (`FORCE_AFTER_MS`, 2 s, when not given) |
| `detach()`                             | ends the transport (`{ kind: 'detached', pid }`) and leaves the process running; this process no longer waits for it, and its input ends when this process exits |

### The socket

`await socketTransport({ path })` opens a running `serve`'s Unix socket and speaks WebSocket at
`/acp` on it, as the daemon's socket expects. `path` defaults to `daemonSocketPath()`:
`$LOCALIXD_HOME/daemon.sock`, else `~/.localixd/daemon.sock`. It starts no daemon, and it rejects
with a `TransportError` when none listens.

### How a Node transport ends

Both give `listener.end` a `TransportEnd`:

| `kind`     | When                                                                           |
| ---------- | ------------------------------------------------------------------------------ |
| `exit`     | `localixd acp` exited, with its `code` and `signal`                            |
| `closed`   | the socket's WebSocket was closed by either side, with its `code` and `reason` |
| `failed`   | an I/O error, or a line or frame the daemon should not send, with a `message`  |
| `detached` | this side let go of `localixd acp` (`detach()`), with its `pid`                |

### Lines

A host that reads `localixd acp`'s output in chunks of its own frames it with
`splitLines(buffer, chunk)`, starting from `EMPTY_LINES`: one message a line, at most 64 MiB
(`MAX_LINE`), a longer one dropped whole and counted. `line(text)` is one message ready to write.

## A checkout instead of npm

To try a change before it is released: from this folder, `bun run build && bun link`; in the
client, `bun link @localix-ai/localixd-sdk` (or `npm link` both ways). A client that takes the SDK
by a link is not pushed: its CI cannot see the link.

## Working on it

```sh
bun install                 # once
bun run gen                 # src/generated/ from the two schemas, the version from Cargo.toml
bun run check               # format, lint, check:generated, typecheck, tests
bun run build               # dist/ (JavaScript and declarations), what the package publishes
```

The repository's gate runs `bun run check` as `scripts/check --only sdk`. `check:generated` fails
when `src/generated/` or the version differs from what `bun run gen` would write, so a change to
either schema is committed together with its regenerated output. `typecheck` also checks the core
without Node's or Bun's types (`tsconfig.core.json`), which keeps it free of I/O.

The generator is `@localix-ai/flowapi`'s `rpc`, at the exact version in `devDependencies`. A newer
flowapi is taken in a change of its own: the version raised, `bun run gen`, and the regenerated
output read and committed with it.

Each release publishes the package from `sdk/` at the release's version (`.github/workflows/npm.yml`,
after the daemon's own npm packages); a ref whose SDK has another version publishes none.

## Tests

- `tests/traces.test.ts`: every message the daemon sent in its recorded conformance traces
  (`crates/localixd/tests/conformance/traces/`) read through the generated decoders as the
  result, request, notification or error `data` it is. What the client sent is counted, not read:
  the client's module has no decoders for it, and the SDK's types hold it where it is built. A v1
  client's trace is counted too, since the SDK speaks v2.
- `tests/connect.test.ts`: `connect` against a daemon in memory.
- `tests/handshake.test.ts`: `initializeParams` and `checkInitialize` on their own.
- `tests/order.test.ts`: wire order through `connect`: a `session/new` answer and the update after
  it, in one chunk or as values, reach code in that order.
- `tests/meta.test.ts`: `readMeta`: a key read by its carrier, an absent one, one that does not
  fit, and the `ai.localix/daemon` of every recorded `initialize` answer.
- `tests/lines.test.ts`: `splitLines` at every split point of a stream, and a line over the limit.
- `tests/stdio.test.ts`: the stdio transport's process: `onSpawn`, the stop sequence, `detach`.
- `tests/node.test.ts`: both transports against stand-ins (a child speaking lines, a Unix socket
  speaking WebSocket).
- `tests/websocket.test.ts`: the WebSocket codec: frames, fragments, a close, the upgrade's answer.
- `tests/types-check.ts`: what must not compile, held by `tsc`.
