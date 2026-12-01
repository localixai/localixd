/**
 * Wire order through `connect`: an answer and the message after it, handed over back to back (one
 * chunk of `localixd acp`'s lines, or one `postMessage` after another), reach code in that order.
 * The code awaiting the answer, however many `await`s deep, runs before the next handler: a
 * session's first update never reaches a client before the answer that created the session.
 */
import { describe, expect, test } from 'bun:test'

import { connect } from '../src/index.js'
import type { ConnectOptions, Transport, TransportListener } from '../src/index.js'
import { recordedInitializeAnswer } from './fake.js'

const client = { name: 'sdk-test', version: '0' }
const handlers: ConnectOptions['handlers'] = {
  'session/request_permission': async () => ({ outcome: { outcome: 'cancelled' } }),
}

type Hand = 'text' | 'value'

/**
 * A daemon that answers `initialize`, and `session/new` together with that session's first
 * update in the same synchronous run, as a chunk holding both lines is split and handed over.
 */
function chunkingDaemon(hand: Hand): Transport {
  let listener: TransportListener | null = null
  const give = (message: Record<string, unknown>): void => {
    const full = { jsonrpc: '2.0', ...message }
    if (hand === 'text') listener?.message(JSON.stringify(full))
    else listener?.value(full)
  }
  return {
    start: (l) => {
      listener = l
    },
    send: (text) => {
      const { id, method } = JSON.parse(text) as { id?: number; method?: string }
      queueMicrotask(() => {
        if (method === 'initialize') give({ id, result: recordedInitializeAnswer() })
        if (method !== 'session/new') return
        give({ id, result: { sessionId: 's1' } })
        give({
          method: 'session/update',
          params: {
            sessionId: 's1',
            update: { sessionUpdate: 'available_commands_update', availableCommands: [] },
          },
        })
      })
    },
    close: () => listener?.end('closed'),
  }
}

describe('wire order through connect', () => {
  for (const hand of ['text', 'value'] as const) {
    test(`a session/new answer reaches its caller before the update after it (${hand})`, async () => {
      const seen: string[] = []
      const conn = await connect({
        transport: chunkingDaemon(hand),
        client,
        handlers,
        notifications: {
          'session/update': (update) => {
            seen.push(`update ${update.sessionId}`)
          },
        },
      })
      // A caller behind wrappers that await in turn, as a client's store is.
      const open = async (): Promise<string> => {
        const { sessionId } = await conn.acp.request('session/new', { cwd: '/', mcpServers: [] })
        await Promise.resolve()
        await Promise.resolve()
        return sessionId
      }
      seen.push(`answer ${await open()}`)
      await new Promise((resolve) => setImmediate(resolve))
      expect(seen).toEqual(['answer s1', 'update s1'])
      conn.close()
    })
  }
})

/** A session's first update, as the daemon sends it. */
const update = (n: number) => ({
  jsonrpc: '2.0',
  method: 'session/update',
  params: {
    sessionId: `s${n}`,
    update: { sessionUpdate: 'available_commands_update', availableCommands: [] },
  },
})

describe('the transport ending through connect', () => {
  test('what arrived before the end reaches code in order, then the requests left fail, then ended', async () => {
    let listener: TransportListener | null = null
    const transport: Transport = {
      start: (l) => {
        listener = l
      },
      send: (text) => {
        const { id, method } = JSON.parse(text) as { id?: number; method?: string }
        queueMicrotask(() => {
          if (method === 'initialize') {
            listener?.message(
              JSON.stringify({ jsonrpc: '2.0', id, result: recordedInitializeAnswer() }),
            )
          }
          if (method !== 'session/new') return
          // The answer, two updates and the end, handed over in one synchronous run.
          listener?.message(JSON.stringify({ jsonrpc: '2.0', id, result: { sessionId: 's1' } }))
          listener?.message(JSON.stringify(update(1)))
          listener?.message(JSON.stringify(update(2)))
          listener?.end('gone')
        })
      },
      close: () => listener?.end('closed'),
    }
    const seen: string[] = []
    const conn = await connect({
      transport,
      client,
      handlers,
      notifications: {
        'session/update': (u) => {
          seen.push(`update ${u.sessionId}`)
        },
      },
    })
    const unanswered = conn.acp.request('session/list').catch((e: unknown) => {
      seen.push(`list ${(e as { failure?: { kind?: string } }).failure?.kind}`)
    })
    const opened = conn.acp
      .request('session/new', { cwd: '/', mcpServers: [] })
      .then(({ sessionId }) => void seen.push(`answer ${sessionId}`))
    const ended = conn.ended.then((reason) => void seen.push(`ended ${String(reason)}`))
    await Promise.all([opened, unanswered, ended])
    expect(seen).toEqual(['answer s1', 'update s1', 'update s2', 'list closed', 'ended gone'])
  })
})
