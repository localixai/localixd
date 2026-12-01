/**
 * What Node's transports share: why one ended, typed, and the hand-off of what arrives before the
 * connection started listening (a transport is made, then `connect` starts it).
 */
import type { TransportListener } from '../transport.js'

/** Why a transport made here ended; `listener.end` is given one of these. */
export type TransportEnd =
  /** `localixd acp` exited: 0 means it handed over or its input closed, 1 a crash (running.md). */
  | { readonly kind: 'exit'; readonly code: number | null; readonly signal: string | null }
  /** The socket's WebSocket was closed, by either side. */
  | { readonly kind: 'closed'; readonly code: number | null; readonly reason: string }
  /** The connection broke: an I/O error, or a frame or line the daemon should not send. */
  | { readonly kind: 'failed'; readonly message: string; readonly cause?: unknown }
  /** This side let go of `localixd acp` and left it running (`StdioTransport.detach`). */
  | { readonly kind: 'detached'; readonly pid: number | null }

/** Why a transport could not be made. */
export class TransportError extends Error {
  constructor(message: string, options?: { readonly cause?: unknown }) {
    super(message, options)
    this.name = 'TransportError'
  }
}

/** Holds what arrives until `start`, then hands it on; ends once. */
export class Inbox {
  private listener: TransportListener | null = null
  private early: string[] = []
  private ending: { readonly reason: TransportEnd } | null = null
  private done = false

  /** Starts handing over, what was held first. */
  start(listener: TransportListener): void {
    this.listener = listener
    for (const text of this.early.splice(0)) listener.message(text)
    if (this.ending !== null) this.finish(this.ending.reason)
  }

  /** One message. */
  message(text: string): void {
    if (this.done || this.ending !== null) return
    if (this.listener === null) this.early.push(text)
    else this.listener.message(text)
  }

  /** The end, once; the first reason wins. */
  end(reason: TransportEnd): void {
    if (this.done || this.ending !== null) return
    if (this.listener === null) this.ending = { reason }
    else this.finish(reason)
  }

  private finish(reason: TransportEnd): void {
    this.done = true
    this.listener?.end(reason)
  }
}
