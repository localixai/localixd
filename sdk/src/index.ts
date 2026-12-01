/**
 * `@localix-ai/localixd-sdk`: the typed client of localixd. Everything here is free of I/O (P1):
 * `connect` takes a host's `Transport`; `@localix-ai/localixd-sdk/node` has Node's ways in. The
 * protocol itself (types, method tables, decoders, the peer) is generated from the daemon's two
 * schemas (`src/generated/`, `bun run gen`) and re-exported as it is.
 */
export * from './generated/index.js'
export * as decode from './generated/decoders.js'

export { acpOf, localixOf, METHOD_PREFIX } from './api.js'
export type {
  AcpApi,
  ClientHandlers,
  ClientNotificationHandlers,
  ClientPeer,
  LocalixApi,
  Notifier,
  OursOf,
  PlainOf,
  Requester,
} from './api.js'
export { connect } from './connect.js'
export type { Connection, ConnectOptions } from './connect.js'
export {
  ACP_VERSION,
  checkInitialize,
  initializeParams,
  LOCALIX_PROTOCOL,
  PROTOCOL_KEY,
} from './handshake.js'
export type { AnswerFailure, InitializeVerdict } from './handshake.js'
export { ConnectError } from './errors.js'
export type { ConnectFailure } from './errors.js'
export { EMPTY_LINES, line, MAX_LINE, splitLines } from './lines.js'
export type { LineBuffer, Lines } from './lines.js'
export { readMeta } from './meta.js'
export type { MetaRead, ReceivedCarriers, WithMeta } from './meta.js'
export type { Transport, TransportListener } from './transport.js'
