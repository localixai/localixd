/**
 * Why `connect` gave up, each kind with what it knows, so a client can say which side to update
 * or what to fix (P4, LS-ERR-1: typed, with the cause).
 */
import type { DecodeError } from './generated/runtime/decode.js'
import type { PeerError, RpcError } from './generated/runtime/errors.js'

/** Why a connection could not be made. */
export type ConnectFailure =
  /** The daemon answered `initialize` with an error. */
  | { readonly kind: 'refused'; readonly error: RpcError }
  /** No answer came: the transport ended, the time ran out, the signal aborted, or the answer did
   * not fit `InitializeResponse`. */
  | { readonly kind: 'peer'; readonly error: PeerError }
  /** It answered an ACP version this SDK does not speak (it speaks v2 alone, D3). */
  | { readonly kind: 'version'; readonly answered: number }
  /** It speaks another number of the extension than this SDK: the older side updates. */
  | {
      readonly kind: 'protocol'
      readonly sdk: number
      readonly daemon: number
      /** The daemon's version, when its answer says it. */
      readonly version: string | null
    }
  /** One of our `_meta` keys on the answer does not fit the schema, or one it needs is missing. */
  | { readonly kind: 'meta'; readonly key: string; readonly error: DecodeError }

/** `connect` gave up; `failure` says why. */
export class ConnectError extends Error {
  readonly failure: ConnectFailure

  constructor(failure: ConnectFailure) {
    super(describe(failure), { cause: cause(failure) })
    this.name = 'ConnectError'
    this.failure = failure
  }
}

function cause(failure: ConnectFailure): unknown {
  return failure.kind === 'refused' || failure.kind === 'peer' ? failure.error : undefined
}

function describe(failure: ConnectFailure): string {
  if (failure.kind === 'refused') {
    return `localixd refused initialize: ${failure.error.code} ${failure.error.message}`
  }
  if (failure.kind === 'peer')
    return `localixd gave no answer to initialize: ${failure.error.message}`
  if (failure.kind === 'version') {
    return `localixd answered ACP version ${failure.answered}; this SDK speaks 2`
  }
  if (failure.kind === 'protocol') {
    const daemon = failure.version === null ? 'localixd' : `localixd ${failure.version}`
    return `${daemon} speaks extension protocol ${failure.daemon}; this SDK speaks ${failure.sdk}`
  }
  const at = failure.error.path || '/'
  return `${failure.key} on the initialize answer does not fit at ${at}: ${failure.error.message}`
}
