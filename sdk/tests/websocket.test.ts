/**
 * The WebSocket frames: what the client writes is masked and read back the same (RFC 6455's own
 * examples, 5.7), what the daemon writes is read whole across any split, and what it must not
 * write ends the read.
 */
import { describe, expect, test } from 'bun:test'

import { checkHead } from '../src/node/index.js'
import { encodeFrame, FrameReader, OPCODE } from '../src/node/websocket.js'

const utf8 = new TextEncoder()

/** An unmasked frame, as a server writes one. */
function serverFrame(opcode: number, payload: Uint8Array, fin = true): Uint8Array {
  const n = payload.length
  const head =
    n < 126
      ? [n]
      : n <= 0xffff
        ? [126, n >> 8, n & 0xff]
        : [127, 0, 0, 0, 0, n >>> 24, (n >> 16) & 0xff, (n >> 8) & 0xff, n & 0xff]
  return Uint8Array.from([(fin ? 0x80 : 0) | opcode, ...head, ...payload])
}

function unmask(frame: Uint8Array): { opcode: number; payload: Uint8Array } {
  const short = (frame[1] ?? 0) & 0x7f
  const at = short === 126 ? 4 : short === 127 ? 10 : 2
  const mask = frame.subarray(at, at + 4)
  const payload = frame.subarray(at + 4).map((b, i) => b ^ (mask[i % 4] ?? 0))
  return { opcode: (frame[0] ?? 0) & 0x0f, payload }
}

describe('encodeFrame', () => {
  test('RFC 6455 5.7: a masked "Hello"', () => {
    const frame = encodeFrame(
      OPCODE.text,
      utf8.encode('Hello'),
      Uint8Array.of(0x37, 0xfa, 0x21, 0x3d),
    )
    expect([...frame]).toEqual([0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58])
  })

  test('the three lengths round-trip', () => {
    for (const size of [0, 125, 126, 65535, 65536, 70000]) {
      const payload = new Uint8Array(size).fill(7)
      const read = unmask(encodeFrame(OPCODE.text, payload, Uint8Array.of(1, 2, 3, 4)))
      expect(read.payload).toEqual(payload)
    }
  })
})

describe('FrameReader', () => {
  test('a message split at every byte, and fragments joined', () => {
    const text = '{"jsonrpc":"2.0","method":"é"}'
    const bytes = utf8.encode(text)
    const stream = Uint8Array.from([
      ...serverFrame(OPCODE.text, bytes.subarray(0, 5), false),
      ...serverFrame(OPCODE.ping, utf8.encode('p')),
      ...serverFrame(OPCODE.continuation, bytes.subarray(5)),
    ])
    for (let at = 0; at <= stream.length; at += 1) {
      const reader = new FrameReader(1024)
      const events = [...reader.push(stream.subarray(0, at)), ...reader.push(stream.subarray(at))]
      expect(events).toEqual([
        { kind: 'ping', payload: utf8.encode('p') },
        { kind: 'text', text },
      ])
    }
  })

  test('a 64 KiB message', () => {
    const text = 'x'.repeat(70000)
    expect(new FrameReader(1 << 20).push(serverFrame(OPCODE.text, utf8.encode(text)))).toEqual([
      { kind: 'text', text },
    ])
  })

  test('a close with its code and reason', () => {
    const payload = Uint8Array.from([0x03, 0xe8, ...utf8.encode('bye')])
    expect(new FrameReader(64).push(serverFrame(OPCODE.close, payload))).toEqual([
      { kind: 'close', code: 1000, reason: 'bye' },
    ])
  })

  test('what the daemon must not send ends the read', () => {
    const over = new FrameReader(4).push(serverFrame(OPCODE.text, utf8.encode('12345')))
    expect(over).toMatchObject([{ kind: 'error' }])
    const masked = Uint8Array.of(0x81, 0x81, 1, 2, 3, 4, 0)
    expect(new FrameReader(64).push(masked)).toMatchObject([{ kind: 'error' }])
    const stray = serverFrame(OPCODE.continuation, utf8.encode('x'))
    expect(new FrameReader(64).push(stray)).toMatchObject([{ kind: 'error' }])
    const binary = serverFrame(OPCODE.binary, utf8.encode('x'))
    expect(new FrameReader(64).push(binary)).toMatchObject([{ kind: 'error' }])
    const notUtf8 = serverFrame(OPCODE.text, Uint8Array.of(0xff))
    expect(new FrameReader(64).push(notUtf8)).toMatchObject([{ kind: 'error' }])
  })
})

describe('checkHead', () => {
  // RFC 6455 1.3's example key and its accept value.
  const accept = 's3pPLMBiTxaQ9kYGzzhZRbK+xOo='
  test('a 101 that accepts the key', () => {
    const head = `HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}`
    expect(checkHead(head, accept)).toBeNull()
  })
  test('a refusal, and another key', () => {
    expect(checkHead('HTTP/1.1 404 Not Found\r\n', accept)).toContain('404')
    const other =
      'HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nSec-WebSocket-Accept: x'
    expect(checkHead(other, accept)).toContain('another key')
  })
})
