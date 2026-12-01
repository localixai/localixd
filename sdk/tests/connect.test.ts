/**
 * `connect` against a daemon in memory: what it sends, what each answer gives the client (the
 * extension or plain ACP alone), and each way it gives up, typed.
 */
import { describe, expect, test } from 'bun:test'

import { connect, ConnectError, LOCALIX_PROTOCOL } from '../src/index.js'
import type { ConnectFailure, ConnectOptions, Transport } from '../src/index.js'
import {
  type Answer,
  DAEMON_VERSION,
  fakeDaemon,
  type Message,
  recordedInitializeAnswer,
} from './fake.js'

const client = { name: 'sdk-test', version: '0' }
const handlers: ConnectOptions['handlers'] = {
  'session/request_permission': async () => ({
    outcome: { outcome: 'selected', optionId: 'allow' },
  }),
}

/** A daemon answering `initialize` with `init` and `_ai.localix/harnesses/list` with none. */
function daemonAnswering(init: Answer) {
  return fakeDaemon((method) => {
    if (method === 'initialize') return init
    if (method === '_ai.localix/harnesses/list') return { result: { harnesses: [] } }
    if (method === 'session/list') return { result: { sessions: [] } }
    return { error: { code: -32601, message: 'method not found' } }
  })
}

async function failure(transport: Transport): Promise<ConnectFailure> {
  try {
    await connect({ transport, client, handlers })
  } catch (error) {
    if (error instanceof ConnectError) return error.failure
    throw error
  }
  throw new Error('connect did not fail')
}

describe('connect', () => {
  test('advertises the extension and keeps the client capabilities', async () => {
    const daemon = daemonAnswering({ result: recordedInitializeAnswer() })
    await connect({
      transport: daemon.transport,
      client,
      handlers,
      capabilities: { elicitation: { form: {} }, _meta: { 'trace.id': 'x' } },
    })
    expect(daemon.sent[0]).toMatchObject({
      method: 'initialize',
      params: {
        protocolVersion: 2,
        info: client,
        capabilities: {
          elicitation: { form: {} },
          _meta: { 'trace.id': 'x', 'ai.localix/protocol': LOCALIX_PROTOCOL },
        },
      },
    })
  })

  test('gives the extension when the daemon advertised it', async () => {
    const daemon = daemonAnswering({ result: recordedInitializeAnswer() })
    const conn = await connect({ transport: daemon.transport, client, handlers })
    expect(conn.protocolVersion).toBe(2)
    expect(conn.localix).not.toBeNull()
    expect(conn.localix?.protocol).toBe(LOCALIX_PROTOCOL)
    expect(conn.daemon?.version).toBe(DAEMON_VERSION)
    expect(conn.localix?.daemon.harnesses.map((h) => h.id)).toEqual(['fake'])
    expect(await conn.localix?.request('_ai.localix/harnesses/list')).toEqual({ harnesses: [] })
    expect(await conn.acp.request('session/list')).toEqual({ sessions: [] })
  })

  test('gives plain ACP alone when the daemon did not advertise it', async () => {
    const answer = recordedInitializeAnswer()
    answer['capabilities'] = { session: {} }
    delete answer['_meta']
    const conn = await connect({
      transport: daemonAnswering({ result: answer }).transport,
      client,
      handlers,
    })
    expect(conn.localix).toBeNull()
    expect(conn.daemon).toBeNull()
    expect(await conn.acp.request('session/list')).toEqual({ sessions: [] })
  })
})

describe('connect gives up', () => {
  test('on another ACP version', async () => {
    const answer = { ...recordedInitializeAnswer(), protocolVersion: 1 }
    expect(await failure(daemonAnswering({ result: answer }).transport)).toEqual({
      kind: 'version',
      answered: 1,
    })
  })

  test('on another extension protocol, naming both and the daemon version', async () => {
    const answer = recordedInitializeAnswer()
    answer['capabilities'] = { _meta: { 'ai.localix/protocol': LOCALIX_PROTOCOL + 1 } }
    const daemon = daemonAnswering({ result: answer })
    expect(await failure(daemon.transport)).toEqual({
      kind: 'protocol',
      sdk: LOCALIX_PROTOCOL,
      daemon: LOCALIX_PROTOCOL + 1,
      version: DAEMON_VERSION,
    })
    expect(daemon.closed()).toBe(false)
  })

  test("leaving the transport open, the host's, and its own peer stopped", async () => {
    const daemon = daemonAnswering({ error: { code: -32000, message: 'no' } })
    expect((await failure(daemon.transport)).kind).toBe('refused')
    expect(daemon.closed()).toBe(false)
    const before = daemon.sent.length
    daemon.push({ id: 'late', method: 'session/request_permission', params: {} })
    await new Promise((resolve) => setTimeout(resolve, 10))
    expect(daemon.sent.length).toBe(before)
    daemon.transport.close()
    expect(daemon.closed()).toBe(true)
  })

  test('on a daemon meta that does not fit, and an advertisement without one', async () => {
    const bad = recordedInitializeAnswer()
    bad['_meta'] = { 'ai.localix/daemon': { version: 3 } }
    const badFailure = await failure(daemonAnswering({ result: bad }).transport)
    expect(badFailure).toMatchObject({ kind: 'meta', key: 'ai.localix/daemon' })
    const none = recordedInitializeAnswer()
    delete none['_meta']
    const noneFailure = await failure(daemonAnswering({ result: none }).transport)
    expect(noneFailure).toMatchObject({ kind: 'meta', key: 'ai.localix/daemon' })
  })

  test('on a refused initialize, with its error', async () => {
    const error = { code: -32022, message: 'unsupported version', data: { supported: [1, 2] } }
    const found = await failure(daemonAnswering({ error }).transport)
    expect(found.kind).toBe('refused')
    if (found.kind === 'refused') {
      expect(found.error.code).toBe(-32022)
      expect(found.error.data).toEqual({ supported: [1, 2] })
    }
  })

  test('when the transport ends before the answer', async () => {
    const daemon = daemonAnswering(null)
    queueMicrotask(() => daemon.end('gone'))
    const found = await failure(daemon.transport)
    expect(found.kind).toBe('peer')
    if (found.kind === 'peer')
      expect(found.error.failure).toEqual({ kind: 'closed', reason: 'gone' })
  })
})

describe('a connection', () => {
  test('answers the daemon by the handlers, and "method not found" where it has none', async () => {
    const daemon = daemonAnswering({ result: recordedInitializeAnswer() })
    const conn = await connect({ transport: daemon.transport, client, handlers })
    const options = [{ kind: 'allow_once', name: 'Allow', optionId: 'allow' }]
    const subject = { type: 'tool_call', toolCall: { toolCallId: 'c', title: 'Run ls' } }
    daemon.push({
      id: 'p',
      method: 'session/request_permission',
      params: { sessionId: 's', options, subject, title: 'Run ls' },
    })
    daemon.push({ id: 'a', method: '_ai.localix/access/ask', params: {} })
    await new Promise((resolve) => setTimeout(resolve, 10))
    const answers = daemon.sent.filter((m: Message) => m['id'] === 'p' || m['id'] === 'a')
    expect(answers).toContainEqual({
      jsonrpc: '2.0',
      id: 'p',
      result: { outcome: { outcome: 'selected', optionId: 'allow' } },
    })
    expect(answers.find((m) => m['id'] === 'a')).toMatchObject({ error: { code: -32601 } })
    conn.close()
    expect(await conn.ended).toBe('closed by the client')
  })
})
