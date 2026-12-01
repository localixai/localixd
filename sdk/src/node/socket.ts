/**
 * The shared `serve`'s Unix socket (`daemon.sock` in the daemon's folder, LXD-016): a WebSocket at
 * `/acp`, one text frame per message (`site/content/docs/protocol.md`, "The Unix socket"). Whoever
 * can open the socket is the device `local`. Unlike `localixd acp`, this starts no `serve`: it
 * reaches one that runs.
 */
import { createHash, randomBytes } from 'node:crypto'
import { connect as dial } from 'node:net'
import type { Socket } from 'node:net'
import { homedir } from 'node:os'
import { join } from 'node:path'

import type { Transport } from '../transport.js'
import { ByteQueue } from './bytes.js'
import { Inbox, TransportError } from './ended.js'
import { encodeFrame, FrameReader, OPCODE } from './websocket.js'

/** 64 MiB, the most the daemon sends in one message (S6). */
const MOST_IN = 64 * 1024 * 1024
/** The longest answer head to an upgrade that is read before giving up. */
const MOST_HEAD = 16 * 1024
/** RFC 6455's key suffix (1.3). */
const GUID = '258EAFA5-E914-47DA-95CA-C5AB0DC85B11'

/** Where the daemon's socket is: `$LOCALIXD_HOME/daemon.sock`, else `~/.localixd/daemon.sock`. */
export function daemonSocketPath(env: NodeJS.ProcessEnv = process.env): string {
  return join(env['LOCALIXD_HOME'] ?? join(homedir(), '.localixd'), 'daemon.sock')
}

/** Which socket to open. */
export interface SocketOptions {
  /** The socket's path; `daemonSocketPath()` when not given. */
  readonly path?: string
}

/** Opens the WebSocket at `/acp` on the daemon's socket; rejects with a `TransportError`. */
export async function socketTransport(options: SocketOptions = {}): Promise<Transport> {
  const path = options.path ?? daemonSocketPath()
  const socket = await opened(path)
  const key = randomBytes(16).toString('base64')
  socket.write(
    `GET /acp HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n` +
      `Sec-WebSocket-Key: ${key}\r\nSec-WebSocket-Version: 13\r\n\r\n`,
  )
  const rest = await upgraded(socket, key)
  return over(socket, rest)
}

function opened(path: string): Promise<Socket> {
  return new Promise((resolve, reject) => {
    const socket = dial({ path })
    socket.once('connect', () => resolve(socket))
    socket.once('error', (cause) => {
      reject(new TransportError(`no localixd serve on ${path}: ${cause.message}`, { cause }))
    })
  })
}

/** Reads the answer's head; resolves with the bytes after it once it is a checked `101`. */
function upgraded(socket: Socket, key: string): Promise<Uint8Array> {
  const accept = createHash('sha1')
    .update(key + GUID)
    .digest('base64')
  return new Promise((resolve, reject) => {
    const bytes = new ByteQueue()
    const fail = (message: string, cause?: unknown): void => {
      socket.destroy()
      reject(new TransportError(`localixd's socket: ${message}`, { cause }))
    }
    const onData = (chunk: Buffer): void => {
      bytes.push(chunk)
      const all = bytes.peek(bytes.length) ?? new Uint8Array()
      const end = Buffer.from(all).indexOf('\r\n\r\n')
      if (end === -1) {
        if (bytes.length > MOST_HEAD) fail('an answer head over 16 KiB')
        return
      }
      socket.off('data', onData)
      socket.off('error', onError)
      socket.off('close', onClose)
      const problem = checkHead(Buffer.from(all.subarray(0, end)).toString('latin1'), accept)
      if (problem !== null) fail(problem)
      else resolve(all.subarray(end + 4))
    }
    const onError = (cause: Error): void => fail(cause.message, cause)
    const onClose = (): void => fail('closed before the upgrade')
    socket.on('data', onData)
    socket.on('error', onError)
    socket.on('close', onClose)
  })
}

/** What is wrong with an upgrade's answer, or `null`. */
export function checkHead(head: string, accept: string): string | null {
  const [status = '', ...lines] = head.split('\r\n')
  if (!/^HTTP\/1\.1 101\b/.test(status)) return `the upgrade was answered ${status}`
  const headers = new Map(
    lines.map((l) => [
      l.slice(0, l.indexOf(':')).trim().toLowerCase(),
      l.slice(l.indexOf(':') + 1).trim(),
    ]),
  )
  if (headers.get('upgrade')?.toLowerCase() !== 'websocket')
    return 'the answer upgrades to no WebSocket'
  if (headers.get('sec-websocket-accept') !== accept) return 'the answer accepts another key'
  return null
}

/** The transport over an upgraded socket, `rest` the bytes that came with the head. */
function over(socket: Socket, rest: Uint8Array): Transport {
  const inbox = new Inbox()
  const reader = new FrameReader(MOST_IN)
  const write = (opcode: number, payload: Uint8Array): void => {
    if (!socket.destroyed) socket.write(encodeFrame(opcode, payload, randomBytes(4)))
  }
  const read = (chunk: Uint8Array): void => {
    for (const event of reader.push(chunk)) {
      if (event.kind === 'text') inbox.message(event.text)
      else if (event.kind === 'ping') write(OPCODE.pong, event.payload)
      else if (event.kind === 'close') {
        write(OPCODE.close, new Uint8Array())
        socket.end()
        inbox.end({ kind: 'closed', code: event.code, reason: event.reason })
      } else {
        write(OPCODE.close, Uint8Array.of(0x03, 0xea)) // 1002, a protocol error (7.4.1)
        socket.destroy()
        inbox.end({ kind: 'failed', message: `localixd's socket sent ${event.message}` })
      }
    }
  }
  socket.on('data', read)
  socket.on('error', (cause) => inbox.end({ kind: 'failed', message: cause.message, cause }))
  socket.on('close', () => inbox.end({ kind: 'closed', code: null, reason: '' }))
  read(rest)
  return {
    send: (text) => write(OPCODE.text, new TextEncoder().encode(text)),
    start: (listener) => inbox.start(listener),
    close: () => {
      write(OPCODE.close, Uint8Array.of(0x03, 0xe8)) // 1000, a normal closure
      socket.end()
    },
  }
}
