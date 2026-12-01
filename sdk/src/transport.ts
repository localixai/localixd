/**
 * What a connection needs of its host: a way to send one message and the messages that arrive.
 * The core never opens a socket or a process (P1): `@localix-ai/localixd-sdk/node` gives the two
 * ways in on Node (`localixd acp` on stdio, the shared `serve`'s socket), and any other host (a
 * webview behind `postMessage`, a browser's WebSocket) passes its own. What arrives is handed over
 * as JSON text (`message`) or, by a host whose channel already parsed it, as the value (`value`);
 * both go into one queue, in the order they were handed over.
 */

/** What arrives on a transport, handed to the connection. */
export interface TransportListener {
  /** One JSON-RPC message (or batch), as its JSON text. */
  readonly message: (text: string) => void
  /**
   * One JSON-RPC message (or batch) already parsed from JSON, as a webview's `postMessage` or a
   * structured clone hands it over: checked and ordered as `message` is, without a second parse.
   */
  readonly value: (message: unknown) => void
  /** The transport ended, once, with why when it knows. Nothing arrives after it. */
  readonly end: (reason?: unknown) => void
}

/** A way to the daemon that carries one JSON-RPC message at a time. */
export interface Transport {
  /** Sends one message's JSON text. */
  readonly send: (text: string) => void
  /** Starts handing over what arrives; called once, before anything is sent. */
  readonly start: (listener: TransportListener) => void
  /** Ends it from this side; `listener.end` follows. */
  readonly close: () => void
}
