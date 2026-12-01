# The TypeScript SDK

`@localix-ai/localixd-sdk` is the client of localixd for TypeScript: ACP v2 and the daemon's
extension, every type and decoder generated from the daemon's own schemas, with Node's two ways in.
It is for an editor extension, a web app behind a relay or a script that would otherwise keep its
own copy of the contract. It comes with each release of the daemon at the same version. It is not
on npm yet.

## What it gives

`connect` sends `initialize` (ACP v2) with the extension advertised, checks the daemon's answer,
and gives a connection with two faces. `acp` is plain ACP; `localix` is the `_ai.localix/*`
methods, or `null` when the other side is an ACP agent without the extension. A method the
daemon does not have does not compile, and a request's params and result are its method's.

Everything that arrives is checked against the schema before a handler or a caller sees it. The
`ai.localix/*` keys inside `_meta` are decoded where they are read, by the type that carries them
(`readMeta`). An update kind or a content block a later daemon adds arrives as the union's
catch-all, and a `Known<Name>` type with its `isKnown<Name>` guard narrows to what the SDK knows.
What the daemon sends reaches code in the order it was sent: a session's first `session/update`
never reaches a handler before the `session/new` answer that made the session.

The core does no I/O. It takes a transport from its host, so a webview or a browser passes its
own channel, and the handshake's check is a pure function (`checkInitialize`) for a core that
owns none.

## Connecting

```ts
import { connect } from '@localix-ai/localixd-sdk'
import { stdioTransport } from '@localix-ai/localixd-sdk/node'

const conn = await connect({
  transport: stdioTransport(),
  client: { name: 'my-client', version: '1.0.0' },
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
      // every update the daemon sends to this client
    },
  },
})

const { sessions } = await conn.acp.request('session/list')
if (conn.localix !== null) {
  const machine = await conn.localix.request('_ai.localix/machine/info')
}
```

When the daemon answers another ACP version, another number of the extension, an error or
nothing, `connect` rejects with a `ConnectError` whose `failure.kind` says which (`version`,
`protocol`, `refused`, `peer`, `meta`) with what is known: for `protocol`, both numbers and the
daemon's version, so a client can say which side to update.

## Transports

| Transport                              | Way in ([Connecting](protocol.md#connecting))                                                     |
| -------------------------------------- | ------------------------------------------------------------------------------------------------- |
| `stdioTransport()` from `/node`        | starts `localixd acp`, which reaches the shared `serve` and starts one when none runs             |
| `await socketTransport()` from `/node` | opens a running `serve`'s Unix socket, a WebSocket at `/acp`                                      |
| your own `Transport`                   | `send` one message's text, hand over each that arrives (as text or already parsed), `close`      |

The transport belongs to the host: `connect` never closes it, even when it rejects. When the
transport ends, every message that arrived before the end still reaches code in order, then the
requests still waiting fail, then `conn.ended` settles. The stdio transport also stops its
process in steps (`close({ killAfterMs })`: its input, then `SIGTERM`, then `SIGKILL`) and can
leave it running (`detach()`).

## Install

`npm install @localix-ai/localixd-sdk`, at the version of the daemon the client speaks to: the
package is published with each release, at the daemon's version. The SDK's
[README](https://github.com/localixai/localixd/blob/main/sdk/README.md) has every option, the
transports' details and how it is built and tested.

## How it is made

`sdk/src/generated/` is the generator's output from ACP v2's schema as the daemon pins it and
`ai.localix.schema.json` ([the schema of the extension](protocol.md#the-schema-of-the-extension)),
for the client side. It is committed, and the repository's check fails when it differs from what the two
schemas give, so the SDK and the daemon change together. Its tests read every message the daemon
sent in its recorded conformance traces through the generated decoders.
