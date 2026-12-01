/**
 * `localixd acp` as a child process, ACP on its stdin and stdout, one message a line
 * (`site/content/docs/protocol.md`, "stdio"). It reaches the folder's shared `serve`, starting one
 * when none runs, so every client shares the sessions (LXD-016). Ending its input ends it: every
 * request read before is still answered, and a turn goes on in `serve` for whoever watches.
 */
import { spawn } from 'node:child_process'

import { EMPTY_LINES, line, MAX_LINE, splitLines } from '../lines.js'
import type { Transport } from '../transport.js'
import { Inbox, TransportError } from './ended.js'

/** How to start `localixd acp`. */
export interface StdioOptions {
  /** The program; `localixd` on PATH when not given. */
  readonly command?: string
  /** Its arguments; `['acp']` when not given (`['acp', '--embedded']` serves on its own). */
  readonly args?: readonly string[]
  readonly cwd?: string
  /** Its environment; this process's when not given. */
  readonly env?: NodeJS.ProcessEnv
  /** Its log on stderr: passed through (the default), let go, or handed over as text. */
  readonly stderr?: 'inherit' | 'ignore' | ((text: string) => void)
  /** Each line dropped for being over `MAX_LINE` (S6). */
  readonly onDropped?: (count: number) => void
  /** Told once the process has started, with its pid; not called when it could not start. */
  readonly onSpawn?: (started: { readonly pid: number }) => void
  /** On Windows, no console window for it (Node's `windowsHide`); nothing elsewhere. */
  readonly windowsHide?: boolean
}

/** How long a process asked to stop (`SIGTERM`) has before it is killed, when not given. */
export const FORCE_AFTER_MS = 2_000

/** How `close` stops the process. */
export interface StdioCloseOptions {
  /**
   * After its input ends, how long it has to exit before it is asked to stop (`SIGTERM`). Not
   * given, no signal is sent: its input ending is what stops it.
   */
  readonly killAfterMs?: number
  /**
   * After `SIGTERM`, how long it has to exit before it is killed (`SIGKILL`); `FORCE_AFTER_MS`
   * when not given. Read only with `killAfterMs`.
   */
  readonly forceAfterMs?: number
}

/** A transport over a new `localixd acp`, with the process's own controls. */
export interface StdioTransport extends Transport {
  /**
   * Ends its input, which stops it. With `killAfterMs`: still running that long later, it is
   * sent `SIGTERM`, and still running `forceAfterMs` after that, `SIGKILL`.
   */
  readonly close: (options?: StdioCloseOptions) => void
  /**
   * Ends the transport and leaves the process running: nothing more is sent or handed over, the
   * end is `{ kind: 'detached' }`, and this process no longer waits for it to exit. Its pipes stay
   * open while this process lives; `localixd acp` ends when its input does (this process exiting).
   */
  readonly detach: () => void
}

/** A transport over a new `localixd acp`; its end is a `TransportEnd`. */
export function stdioTransport(options: StdioOptions = {}): StdioTransport {
  const err = options.stderr ?? 'inherit'
  const child = spawn(options.command ?? 'localixd', [...(options.args ?? ['acp'])], {
    stdio: ['pipe', 'pipe', typeof err === 'function' ? 'pipe' : err],
    ...(options.cwd === undefined ? {} : { cwd: options.cwd }),
    ...(options.env === undefined ? {} : { env: options.env }),
    ...(options.windowsHide === undefined ? {} : { windowsHide: options.windowsHide }),
  })
  const { stdin, stdout } = child
  if (stdin === null || stdout === null) throw new TransportError('localixd acp has no stdio pipes')
  const inbox = new Inbox()
  let buffer = EMPTY_LINES
  let detached = false
  let exited = false
  stdout.setEncoding('utf8')
  stdout.on('data', (chunk: string) => {
    const read = splitLines(buffer, chunk, MAX_LINE)
    buffer = read.buffer
    if (read.overflows > 0) options.onDropped?.(read.overflows)
    for (const text of read.lines) inbox.message(text)
  })
  if (typeof err === 'function') {
    child.stderr?.setEncoding('utf8')
    child.stderr?.on('data', (text: string) => err(text))
  }
  child.on('spawn', () => {
    if (child.pid !== undefined) options.onSpawn?.({ pid: child.pid })
  })
  child.on('error', (cause) => {
    inbox.end({ kind: 'failed', message: `localixd acp: ${cause.message}`, cause })
  })
  stdin.on('error', (cause) => {
    inbox.end({ kind: 'failed', message: `localixd acp's input: ${cause.message}`, cause })
  })
  child.on('close', (code, signal) => {
    exited = true
    inbox.end({ kind: 'exit', code, signal })
  })
  return {
    send: (text) => {
      if (!detached) stdin.write(line(text))
    },
    start: (listener) => inbox.start(listener),
    close: (closing = {}) => {
      if (detached) return
      stdin.end()
      const ms = closing.killAfterMs
      if (ms === undefined || exited) return
      const force = closing.forceAfterMs ?? FORCE_AFTER_MS
      // One timer for each known moment (E5), at most one armed at a time: the next signal is
      // armed only when the one before was sent, and the armed one is cleared when it exits.
      let timer = setTimeout(() => {
        if (exited) return
        child.kill('SIGTERM')
        timer = setTimeout(() => {
          if (!exited) child.kill('SIGKILL')
        }, force)
        timer.unref()
      }, ms)
      timer.unref()
      child.once('close', () => clearTimeout(timer))
    },
    detach: () => {
      if (detached || exited) return
      detached = true
      inbox.end({ kind: 'detached', pid: child.pid ?? null })
      for (const stream of [stdin, stdout, child.stderr]) unref(stream)
      child.unref()
    },
  }
}

/** Lets this process exit without waiting on a pipe: Node's pipes are sockets, which unref. */
function unref(stream: unknown): void {
  const socket = stream as { readonly unref?: () => void } | null
  socket?.unref?.()
}
