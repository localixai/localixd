/**
 * A daemon in memory for `connect`'s tests: a `Transport` whose other end answers each request by
 * a function of the test's, and records every message the client sent.
 */
import { readFileSync } from 'node:fs'
import { join } from 'node:path'

import type { Transport, TransportListener } from '../src/index.js'
import { traces } from './traces.js'

/** A JSON-RPC message as the fake reads and writes it. */
export type Message = Record<string, unknown>

/** What the fake daemon answers a request with: a result, an error, or nothing (no answer). */
export type Answer =
  | { result: unknown }
  | { error: { code: number; message: string; data?: unknown } }
  | null

export interface FakeDaemon {
  readonly transport: Transport
  /** Every message the client sent, parsed. */
  readonly sent: Message[]
  /** Sends the client a message as the daemon. */
  readonly push: (message: Message) => void
  /** Ends the transport as if the daemon went away. */
  readonly end: (reason?: unknown) => void
  /** Whether the client closed it. */
  readonly closed: () => boolean
}

/** A fake daemon answering each request with `answer(method, params)`. */
export function fakeDaemon(answer: (method: string, params: unknown) => Answer): FakeDaemon {
  const sent: Message[] = []
  let listener: TransportListener | null = null
  let closed = false
  const push = (message: Message): void => {
    queueMicrotask(() => listener?.message(JSON.stringify({ jsonrpc: '2.0', ...message })))
  }
  return {
    transport: {
      send: (text) => {
        const message = JSON.parse(text) as Message
        sent.push(message)
        if (typeof message['method'] !== 'string' || message['id'] === undefined) return
        const reply = answer(message['method'], message['params'])
        if (reply !== null) push({ id: message['id'], ...reply })
      },
      start: (l) => {
        listener = l
      },
      close: () => {
        closed = true
        listener?.end('closed by the client')
      },
    },
    sent,
    push,
    end: (reason) => listener?.end(reason),
    closed: () => closed,
  }
}

/** The daemon's recorded answer to a v2 `initialize` (`initialize_v2.jsonl`), to vary per test. */
export function recordedInitializeAnswer(): Record<string, unknown> {
  const trace = traces().find((t) => t.name === 'initialize_v2')
  const answer = trace?.messages.find((m) => m.dir === 'from-daemon' && m.msg['id'] === 1)
  const result = answer?.msg['result']
  if (typeof result !== 'object' || result === null) throw new Error('initialize_v2 has no answer')
  return structuredClone(result) as Record<string, unknown>
}

/**
 * The daemon's version in the recorded traces: the package's own, which `bun run gen` takes from
 * `Cargo.toml` as the traces are recorded at it.
 */
export const DAEMON_VERSION: string = (
  JSON.parse(readFileSync(join(import.meta.dir, '../package.json'), 'utf8')) as { version: string }
).version
