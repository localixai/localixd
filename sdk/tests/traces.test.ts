/**
 * Every message of the daemon's recorded traces (V3) read through the SDK's generated decoders:
 * each one the daemon sent decodes as what it is (a result by its request's method, a request's
 * or a notification's params). The module is the client's (`as: 'client'`): it has no decoder for
 * what a client sends, so each message the client sent is held by the SDK's types where the
 * client builds it (`types-check.ts`) and is counted here, not read. An error's `data` is read by
 * the decoder of its code's type. A v1 client's trace is spoken
 * through the translator (D3) and is out of this SDK's scope, which speaks v2 alone; it is
 * counted, not read. A value the trace masked (`"<noise>"`) is given a stand-in of its type
 * (`unmask.ts`).
 */
import { describe, expect, test } from 'bun:test'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'

import * as decode from '../src/generated/decoders.js'
import type { Decoder } from '../src/generated/runtime/decode.js'
import { LOCALIX_PROTOCOL } from '../src/index.js'
import { askedVersion, type Recorded, type Trace, TRACES, traces } from './traces.js'
import { decodeUnmasked } from './unmask.js'

/** The type of the `data` of each error code the daemon defines: the client decodes it. */
const ERROR_DATA: Readonly<Record<string, Decoder<unknown>>> = {
  '-32003': decode.decodeAccessRefusal,
  '-32011': decode.decodeGitRefusal,
}

type Side = 'agent' | 'client'
interface Read {
  readonly checked: number
  readonly typedOnly: number
  readonly errorData: number
  readonly masked: number
  readonly problems: string[]
}

function decoderOf(side: Side, method: string, part: 'params' | 'result' | 'notification') {
  const table = decode.decoders[side]
  if (part === 'notification') return table?.notifications?.[method]
  return table?.requests?.[method]?.[part]
}

/**
 * What reading one message found: what is wrong (`null` when it fits), how much was masked, and
 * whether it was counted apart (`typed`: the client sent it, so it is not read; `errorData`: an
 * error's `data`, decoded by its code's type).
 */
interface Verdict {
  readonly problem: string | null
  readonly masked: number
  readonly counted?: 'typed' | 'errorData'
}

/** Reads one message. */
function readOne(m: Recorded, asked: Map<string, { side: Side; method: string }>): Verdict {
  const { msg } = m
  const method = msg['method']
  const id = JSON.stringify(msg['id'] ?? null)
  // Who handles what this message is about: a request to the daemon is the agent side's.
  const handler: Side = m.dir === 'to-daemon' ? 'agent' : 'client'
  if (typeof method === 'string') {
    if (msg['id'] !== undefined) asked.set(`${m.dir}:${id}`, { side: handler, method })
    if (m.dir === 'to-daemon') return { problem: null, masked: 0, counted: 'typed' }
    const part = msg['id'] === undefined ? 'notification' : 'params'
    return verdict(decoderOf(handler, method, part), msg['params'], `${method} ${part}`)
  }
  const other = m.dir === 'to-daemon' ? 'from-daemon' : 'to-daemon'
  const request = asked.get(`${other}:${id}`)
  if (request === undefined) return { problem: `an answer to ${id}, never asked`, masked: 0 }
  if (m.dir === 'to-daemon') return { problem: null, masked: 0, counted: 'typed' }
  const error = msg['error'] as { code?: number; data?: unknown } | undefined
  if (error !== undefined) {
    const decoder = ERROR_DATA[String(error.code)]
    if (decoder === undefined || error.data === undefined) return { problem: null, masked: 0 }
    return { ...verdict(decoder, error.data, `error ${error.code} data`), counted: 'errorData' }
  }
  return verdict(
    decoderOf(request.side, request.method, 'result'),
    msg['result'],
    `${request.method} result`,
  )
}

function verdict(decoder: Decoder<unknown> | undefined, value: unknown, what: string): Verdict {
  if (decoder === undefined) return { problem: `${what}: no decoder`, masked: 0 }
  const { read, masked } = decodeUnmasked(decoder, value)
  const problem = read.ok ? null : `${what}: at ${read.error.path || '/'} ${read.error.message}`
  return { problem, masked }
}

function readTrace(trace: Trace): Read {
  const asked = new Map<string, { side: Side; method: string }>()
  const problems: string[] = []
  let masked = 0
  let typedOnly = 0
  let errorData = 0
  trace.messages.forEach((m, at) => {
    const found = readOne(m, asked)
    masked += found.masked
    if (found.counted === 'typed') typedOnly += 1
    if (found.counted === 'errorData') errorData += 1
    if (found.problem !== null) problems.push(`${trace.name}:${at + 1} (${m.dir}) ${found.problem}`)
  })
  return { checked: trace.messages.length, typedOnly, errorData, masked, problems }
}

const all = traces()
const v2 = all.filter((t) => askedVersion(t) !== 1)
const v1 = all.filter((t) => askedVersion(t) === 1)

describe('the recorded traces through the generated decoders', () => {
  test('every trace is read: v2 through the decoders, v1 counted', () => {
    expect(all.length).toBeGreaterThan(0)
    expect(v1.length + v2.length).toBe(all.length)
  })

  for (const trace of v2) {
    test(trace.name, () => {
      expect(readTrace(trace).problems).toEqual([])
    })
  }

  test('counts', () => {
    const sent = v2.flatMap((t) => t.messages)
    const reads = v2.map(readTrace)
    const counts = {
      traces: all.length,
      v2: v2.length,
      v1: v1.length,
      fromDaemon: sent.filter((m) => m.dir === 'from-daemon').length,
      toDaemon: sent.filter((m) => m.dir === 'to-daemon').length,
      clientSentTypedOnly: reads.reduce((n, r) => n + r.typedOnly, 0),
      errorDataDecoded: reads.reduce((n, r) => n + r.errorData, 0),
      maskedValues: reads.reduce((n, r) => n + r.masked, 0),
    }
    // Printed for the record: the evidence the SDK reads what the daemon writes.
    process.stdout.write(`traces ${JSON.stringify(counts)}\n`)
    expect(reads.flatMap((r) => r.problems)).toEqual([])
    expect(counts.fromDaemon + counts.toDaemon).toBe(reads.reduce((n, r) => n + r.checked, 0))
    // Everything the client sent is counted, nothing the daemon sent is: it is all decoded.
    expect(counts.clientSentTypedOnly).toBe(counts.toDaemon)
  })

  test('every error code with data has its decoder in the client module', () => {
    for (const decoder of Object.values(ERROR_DATA)) expect(decoder).toBeFunction()
  })

  test('the daemon advertises the protocol number this SDK speaks', () => {
    const advertised = v2.flatMap((t) =>
      t.messages
        .filter((m) => m.dir === 'from-daemon')
        .map(
          (m) =>
            (m.msg['result'] as { capabilities?: { _meta?: Record<string, unknown> } })
              ?.capabilities,
        )
        .map((c) => c?._meta?.['ai.localix/protocol'])
        .filter((n) => n !== undefined),
    )
    expect(advertised.length).toBeGreaterThan(0)
    expect(new Set(advertised)).toEqual(new Set([LOCALIX_PROTOCOL]))
  })

  test("the SDK's protocol number is the daemon's LOCALIX_PROTOCOL", () => {
    const meta = readFileSync(join(TRACES, '../../../../contracts/src/meta.rs'), 'utf8')
    const number = /pub const LOCALIX_PROTOCOL: u32 = (\d+);/.exec(meta)?.[1]
    expect(Number(number)).toBe(LOCALIX_PROTOCOL)
  })
})
