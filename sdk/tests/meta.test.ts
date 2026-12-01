/**
 * `readMeta`: our keys read from a carrier by its own decoder, absent as `undefined`, a value
 * that does not fit as its error; and every key on every carrier the daemon's traces hold.
 */
import { describe, expect, test } from 'bun:test'

import { readMeta } from '../src/index.js'
import { traces } from './traces.js'

describe('readMeta', () => {
  test('reads a key by its carrier', () => {
    const update = { _meta: { 'ai.localix/cursor': 'abcdefgh:12', 'ai.localix/at': 5 } }
    expect(readMeta('UpdateSessionNotification', update, 'ai.localix/cursor')).toEqual({
      ok: true,
      value: 'abcdefgh:12',
    })
    expect(readMeta('UpdateSessionNotification', update, 'ai.localix/at')).toEqual({
      ok: true,
      value: 5,
    })
  })

  test('reads nothing as undefined', () => {
    expect(readMeta('UpdateSessionNotification', {}, 'ai.localix/cursor')).toEqual({
      ok: true,
      value: undefined,
    })
    expect(readMeta('UpdateSessionNotification', null, 'ai.localix/cursor')).toEqual({
      ok: true,
      value: undefined,
    })
    expect(readMeta('NewSessionResponse', { _meta: null }, 'ai.localix/harness')).toEqual({
      ok: true,
      value: undefined,
    })
  })

  test('says where a value does not fit', () => {
    const read = readMeta(
      'UpdateSessionNotification',
      { _meta: { 'ai.localix/cursor': 7 } },
      'ai.localix/cursor',
    )
    expect(read.ok).toBe(false)
  })

  test('a harness is read by its carrier, and a pick is not a harness', () => {
    // A pick (`HarnessPick`) rides on what a client sends, which `readMeta` does not read.
    const pick = { _meta: { 'ai.localix/harness': { id: 'fake' } } }
    expect(readMeta('NewSessionResponse', pick, 'ai.localix/harness').ok).toBe(false)
  })

  test('the daemon meta of every recorded initialize answer', () => {
    const answers = traces().flatMap((t) =>
      t.messages
        .filter((m) => m.dir === 'from-daemon')
        .map((m) => m.msg['result'] as Record<string, unknown> | undefined)
        .filter((r) => r?.['protocolVersion'] === 2),
    )
    expect(answers.length).toBeGreaterThan(0)
    for (const answer of answers) {
      const daemon = readMeta('InitializeResponse', answer, 'ai.localix/daemon')
      expect(daemon.ok && daemon.value !== undefined).toBe(true)
    }
  })
})
