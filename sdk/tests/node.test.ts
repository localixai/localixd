/**
 * Node's transports end to end against stand-ins of the daemon: a child process that speaks
 * lines on stdio as `localixd acp` does, and a Unix socket that upgrades `/acp` to a WebSocket as
 * `serve` does. `connect` runs over each.
 */
import { afterEach, describe, expect, test } from 'bun:test'
import { createHash } from 'node:crypto'
import { mkdtempSync, rmSync } from 'node:fs'
import { createServer, type Server, type Socket } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

import { connect } from '../src/index.js'
import { socketTransport, stdioTransport, TransportError } from '../src/node/index.js'
import { encodeFrame, FrameReader, OPCODE } from '../src/node/websocket.js'
import { DAEMON_VERSION, recordedInitializeAnswer } from './fake.js'

const client = { name: 'sdk-test', version: '0' }
const handlers = {
  'session/request_permission': async () => ({ outcome: { outcome: 'cancelled' as const } }),
}
const answer = JSON.stringify(recordedInitializeAnswer())

/** A program that answers each request line with the recorded `initialize` answer. */
const LINE_DAEMON = `
const answer = ${JSON.stringify(answer)}
let tail = ''
process.stdin.setEncoding('utf8')
process.stdin.on('data', (chunk) => {
  const lines = (tail + chunk).split('\\n')
  tail = lines.pop()
  for (const line of lines) {
    const id = JSON.parse(line).id
    process.stdout.write(JSON.stringify({ jsonrpc: '2.0', id, result: JSON.parse(answer) }) + '\\n')
  }
})
`

const cleanup: (() => void)[] = []
afterEach(() => {
  for (const undo of cleanup.splice(0)) undo()
})

describe('stdioTransport', () => {
  test('connects over a child speaking lines, and its end is its exit', async () => {
    const transport = stdioTransport({ command: process.execPath, args: ['-e', LINE_DAEMON] })
    const conn = await connect({ transport, client, handlers })
    expect(conn.localix?.daemon.version).toBe(DAEMON_VERSION)
    conn.close()
    expect(await conn.ended).toEqual({ kind: 'exit', code: 0, signal: null })
  })

  test('a program that is not there ends the transport as failed', async () => {
    const transport = stdioTransport({ command: '/nonexistent/localixd' })
    const failed = await connect({ transport, client, handlers }).then(
      () => null,
      (error: unknown) => error,
    )
    expect(failed).toMatchObject({ failure: { kind: 'peer' } })
  })
})

/** A `serve` stand-in: upgrades `/acp` and answers each text frame with the recorded answer. */
function serveStandIn(path: string): Promise<Server> {
  const server = createServer((socket: Socket) => {
    const reader = new FrameReader(1 << 20)
    let upgraded = false
    socket.on('data', (chunk: Buffer) => {
      if (!upgraded) {
        const key = /Sec-WebSocket-Key: (\S+)/i.exec(chunk.toString('latin1'))?.[1] ?? ''
        const accept = createHash('sha1')
          .update(`${key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`)
          .digest('base64')
        socket.write(
          `HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`,
        )
        upgraded = true
        return
      }
      // The client's frames are masked; this stand-in reads them by unmasking first.
      for (const event of reader.push(unmasked(chunk))) {
        if (event.kind !== 'text') continue
        const id = (JSON.parse(event.text) as { id: unknown }).id
        const reply = JSON.stringify({ jsonrpc: '2.0', id, result: JSON.parse(answer) as unknown })
        const bytes = new TextEncoder().encode(reply)
        const head =
          bytes.length < 126
            ? [0x81, bytes.length]
            : [0x81, 126, bytes.length >> 8, bytes.length & 0xff]
        socket.write(Uint8Array.from([...head, ...bytes]))
      }
    })
  })
  return new Promise((resolve) => server.listen(path, () => resolve(server)))
}

/** One masked client frame as the same frame unmasked (one frame per chunk in these tests). */
function unmasked(frame: Uint8Array): Uint8Array {
  const short = (frame[1] ?? 0) & 0x7f
  const at = short === 126 ? 4 : short === 127 ? 10 : 2
  const mask = frame.subarray(at, at + 4)
  const payload = frame.subarray(at + 4).map((b, i) => b ^ (mask[i % 4] ?? 0))
  return Uint8Array.from([
    frame[0] ?? 0,
    ...frame.subarray(1, at).map((b, i) => (i === 0 ? b & 0x7f : b)),
    ...payload,
  ])
}

describe('socketTransport', () => {
  test('connects over the socket WebSocket at /acp', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'lxd-sdk-'))
    const path = join(dir, 'daemon.sock')
    const server = await serveStandIn(path)
    cleanup.push(() => {
      server.close()
      rmSync(dir, { recursive: true, force: true })
    })
    const conn = await connect({ transport: await socketTransport({ path }), client, handlers })
    expect(conn.localix?.protocol).toBe(4)
    conn.close()
    expect(await conn.ended).toMatchObject({ kind: 'closed' })
  })

  test('no serve on the path is a TransportError', async () => {
    const path = join(tmpdir(), `lxd-sdk-none-${process.pid}.sock`)
    const failed = await socketTransport({ path }).then(
      () => null,
      (error: unknown) => error,
    )
    expect(failed).toBeInstanceOf(TransportError)
  })

  test('the client masks each frame it sends', () => {
    const frame = encodeFrame(
      OPCODE.text,
      new TextEncoder().encode('{}'),
      Uint8Array.of(9, 9, 9, 9),
    )
    expect((frame[1] ?? 0) & 0x80).toBe(0x80)
  })
})
