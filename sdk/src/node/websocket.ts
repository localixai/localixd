/**
 * The client's half of a WebSocket's frames (RFC 6455, section 5), as the daemon's socket speaks
 * them: one text message per JSON-RPC message (`site/content/docs/protocol.md`, "The Unix
 * socket"). Pure: bytes in, events out; the socket and the handshake are `socket.ts`'s. A client
 * masks every frame it sends (5.3); the daemon masks none. Bounded (S6): a message over the limit
 * ends the connection.
 */
import { ByteQueue } from './bytes.js'

/** A frame's kind (5.2). */
export const OPCODE = { continuation: 0, text: 1, binary: 2, close: 8, ping: 9, pong: 10 } as const

/** What the frames read so far say. */
export type WebSocketEvent =
  | { readonly kind: 'text'; readonly text: string }
  | { readonly kind: 'ping'; readonly payload: Uint8Array }
  | { readonly kind: 'close'; readonly code: number | null; readonly reason: string }
  | { readonly kind: 'error'; readonly message: string }

/** A frame to send, masked with `mask` (four bytes, fresh for each frame: 5.3). */
export function encodeFrame(opcode: number, payload: Uint8Array, mask: Uint8Array): Uint8Array {
  const length = payload.length
  const extra = length < 126 ? 0 : length <= 0xffff ? 2 : 8
  const frame = new Uint8Array(2 + extra + 4 + length)
  const view = new DataView(frame.buffer)
  frame[0] = 0x80 | opcode
  if (extra === 0) frame[1] = 0x80 | length
  else if (extra === 2) {
    frame[1] = 0x80 | 126
    view.setUint16(2, length)
  } else {
    frame[1] = 0x80 | 127
    view.setBigUint64(2, BigInt(length))
  }
  const at = 2 + extra
  frame.set(mask.subarray(0, 4), at)
  for (let i = 0; i < length; i += 1) {
    frame[at + 4 + i] = (payload[i] ?? 0) ^ (mask[i % 4] ?? 0)
  }
  return frame
}

/** One frame's head: what it is and how long its payload. */
interface Head {
  readonly fin: boolean
  readonly opcode: number
  readonly size: number
  readonly length: number
}

/** The head of the next frame, `null` until it is all there, or what is wrong with it. */
function readHead(bytes: ByteQueue): Head | null | string {
  const two = bytes.peek(2)
  if (two === null) return null
  const [b0 = 0, b1 = 0] = two
  if ((b0 & 0x70) !== 0) return 'a frame with reserved bits set'
  if ((b1 & 0x80) !== 0) return 'a masked frame from the server'
  const short = b1 & 0x7f
  const extra = short === 126 ? 2 : short === 127 ? 8 : 0
  const head = bytes.peek(2 + extra)
  if (head === null) return null
  const view = new DataView(head.buffer, head.byteOffset, head.byteLength)
  const length =
    extra === 0 ? short : extra === 2 ? view.getUint16(2) : Number(view.getBigUint64(2))
  return { fin: (b0 & 0x80) !== 0, opcode: b0 & 0x0f, size: 2 + extra, length }
}

/** Reads the daemon's frames into messages, a message's fragments joined. */
export class FrameReader {
  private readonly bytes = new ByteQueue()
  private readonly utf8 = new TextDecoder('utf-8', { fatal: true })
  private parts: Uint8Array[] = []
  private held = 0

  constructor(private readonly limit: number) {}

  /** What `chunk` completes. After an `error` or a `close` nothing more is read. */
  push(chunk: Uint8Array): WebSocketEvent[] {
    this.bytes.push(chunk)
    const events: WebSocketEvent[] = []
    for (;;) {
      const head = readHead(this.bytes)
      if (head === null) return events
      if (typeof head === 'string') return [...events, { kind: 'error', message: head }]
      if (head.length > this.limit) {
        return [...events, { kind: 'error', message: `a frame of ${head.length} bytes` }]
      }
      if (this.bytes.length < head.size + head.length) return events
      this.bytes.take(head.size)
      const event = this.frame(head, this.bytes.take(head.length) ?? new Uint8Array())
      if (event !== null) events.push(event)
      if (event?.kind === 'error' || event?.kind === 'close') return events
    }
  }

  private frame(head: Head, payload: Uint8Array): WebSocketEvent | null {
    switch (head.opcode) {
      case OPCODE.text:
      case OPCODE.continuation:
        return this.data(head, payload)
      case OPCODE.ping:
        return { kind: 'ping', payload }
      case OPCODE.pong:
        return null
      case OPCODE.close:
        return closed(payload, this.utf8)
      default:
        return { kind: 'error', message: `a frame of opcode ${head.opcode}` }
    }
  }

  private data(head: Head, payload: Uint8Array): WebSocketEvent | null {
    const first = head.opcode === OPCODE.text
    // A text frame starts a message and a continuation goes on with one (5.4).
    if (first === this.parts.length > 0)
      return { kind: 'error', message: 'a fragment out of order' }
    this.held += payload.length
    if (this.held > this.limit)
      return { kind: 'error', message: `a message over ${this.limit} bytes` }
    this.parts.push(payload)
    if (!head.fin) return null
    const whole = joined(this.parts, this.held)
    this.parts = []
    this.held = 0
    try {
      return { kind: 'text', text: this.utf8.decode(whole) }
    } catch {
      return { kind: 'error', message: 'a text message that is not UTF-8' }
    }
  }
}

function joined(parts: readonly Uint8Array[], size: number): Uint8Array {
  if (parts.length === 1 && parts[0] !== undefined) return parts[0]
  const out = new Uint8Array(size)
  let at = 0
  for (const part of parts) {
    out.set(part, at)
    at += part.length
  }
  return out
}

function closed(payload: Uint8Array, utf8: TextDecoder): WebSocketEvent {
  if (payload.length < 2) return { kind: 'close', code: null, reason: '' }
  const code = ((payload[0] ?? 0) << 8) | (payload[1] ?? 0)
  try {
    return { kind: 'close', code, reason: utf8.decode(payload.subarray(2)) }
  } catch {
    return { kind: 'close', code, reason: '' }
  }
}
