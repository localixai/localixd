/**
 * A trace writes each value that changes from run to run (a time, an epoch, a machine's count)
 * as `"<noise>"`, and each random id as `"<id:N>"` (`crates/conformance/src/trace.rs`), which a
 * field of a narrower type (a number, a cursor's pattern) does not take. To read the rest
 * of the message, each masked value a decoder stops at is given a stand-in of the type it asked
 * for, and the message decoded again; a value it stops at that is not masked is a real finding.
 */
import type { Decoded, Decoder } from '../src/generated/runtime/decode.js'

/** Whether a trace wrote `value` in place of what the run had. */
export function isMasked(value: unknown): boolean {
  return typeof value === 'string' && (value === '<noise>' || /^<id:\d+>$/.test(value))
}

/** A stand-in for a masked value, by what the decoder said it expected. */
function standIn(message: string): unknown {
  if (/^expected (number|integer)/.test(message)) return 0
  if (message.includes('{8,32}:')) return 'noise000:0' // a cursor: `<epoch>:<seq>`
  if (message.includes('-02-29')) return '2026-01-01T00:00:00Z' // an RFC 3339 date-time
  return undefined
}

function unescape(token: string): string {
  return token.replaceAll('~1', '/').replaceAll('~0', '~')
}

/** Replaces the value at `pointer` when it is masked; false when it is not. */
function replaceMasked(root: unknown, pointer: string, value: unknown): boolean {
  const tokens = pointer.split('/').slice(1).map(unescape)
  const last = tokens.pop()
  if (last === undefined) return false
  let at: unknown = root
  for (const token of tokens) {
    if (typeof at !== 'object' || at === null) return false
    at = (at as Record<string, unknown>)[token]
  }
  if (typeof at !== 'object' || at === null) return false
  const holder = at as Record<string, unknown>
  if (!isMasked(holder[last])) return false
  holder[last] = value
  return true
}

/** `decode(value)` with each masked value it stops at given a stand-in; and how many were. */
export function decodeUnmasked(
  decode: Decoder<unknown>,
  value: unknown,
): { readonly read: Decoded<unknown>; readonly masked: number } {
  const copy: unknown = structuredClone(value)
  let masked = 0
  for (;;) {
    const read = decode(copy)
    if (read.ok) return { read, masked }
    const stand = standIn(read.error.message)
    if (stand === undefined || !replaceMasked(copy, read.error.path, stand)) return { read, masked }
    masked += 1
  }
}
