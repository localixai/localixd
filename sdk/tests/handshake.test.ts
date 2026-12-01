/**
 * The handshake with no transport: the `initialize` params a client sends and the verdict on the
 * daemon's answer, as a core that owns no I/O calls them.
 */
import { describe, expect, test } from 'bun:test'

import { checkInitialize, initializeParams, LOCALIX_PROTOCOL } from '../src/index.js'
import type { InitializeResponse } from '../src/index.js'
import { DAEMON_VERSION, recordedInitializeAnswer } from './fake.js'

const client = { name: 'sdk-test', version: '0' }

/** The recorded answer, changed by `edit`. */
function answer(edit: (a: Record<string, unknown>) => void = () => {}): InitializeResponse {
  const a = recordedInitializeAnswer()
  edit(a)
  return a as unknown as InitializeResponse
}

function capabilitiesMeta(a: Record<string, unknown>): Record<string, unknown> {
  return (a['capabilities'] as { _meta: Record<string, unknown> })._meta
}

describe('initializeParams', () => {
  test('advertises the extension over the client capabilities', () => {
    const params = initializeParams(client, { _meta: { 'trace.id': 'x' } })
    expect(params).toEqual({
      protocolVersion: 2,
      info: client,
      capabilities: { _meta: { 'trace.id': 'x', 'ai.localix/protocol': LOCALIX_PROTOCOL } },
    })
  })
})

describe('checkInitialize', () => {
  test('the recorded answer gives the extension and the daemon', () => {
    const verdict = checkInitialize(answer())
    expect(verdict).toMatchObject({
      ok: true,
      extension: true,
      daemon: { version: DAEMON_VERSION },
    })
  })

  test('an answer without the extension is plain ACP', () => {
    const verdict = checkInitialize(
      answer((a) => {
        delete capabilitiesMeta(a)['ai.localix/protocol']
        delete a['_meta']
      }),
    )
    expect(verdict).toEqual({ ok: true, extension: false, daemon: null })
  })

  test('another ACP version, another extension number, a key that does not fit', () => {
    const version = checkInitialize(answer((a) => (a['protocolVersion'] = 1)))
    expect(version).toEqual({ ok: false, failure: { kind: 'version', answered: 1 } })
    const other = checkInitialize(answer((a) => (capabilitiesMeta(a)['ai.localix/protocol'] = 99)))
    expect(other).toEqual({
      ok: false,
      failure: { kind: 'protocol', sdk: LOCALIX_PROTOCOL, daemon: 99, version: DAEMON_VERSION },
    })
    const meta = checkInitialize(answer((a) => (a['_meta'] = { 'ai.localix/daemon': 7 })))
    expect(meta).toMatchObject({ ok: false, failure: { kind: 'meta', key: 'ai.localix/daemon' } })
  })

  test('the extension without the daemon saying itself is refused', () => {
    const verdict = checkInitialize(answer((a) => delete a['_meta']))
    expect(verdict).toMatchObject({
      ok: false,
      failure: { kind: 'meta', key: 'ai.localix/daemon' },
    })
  })
})
