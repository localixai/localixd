/**
 * The `initialize` handshake with no I/O: the params a client sends (ACP v2, the extension
 * advertised under `ai.localix/protocol`) and the judgement of the daemon's answer (its ACP
 * version, its extension number, what it said of itself). `connect` uses both; a core that owns
 * no transport (a webview's state machine, its tests) uses them on their own (P1, LS-CORE-1).
 */
import type { ConnectFailure } from './errors.js'
import type {
  ClientCapabilities,
  DaemonMeta,
  Implementation,
  InitializeRequest,
  InitializeResponse,
} from './generated/types.js'
import { readMeta } from './meta.js'

/**
 * The extension's protocol number this SDK speaks: the daemon's `LOCALIX_PROTOCOL`
 * (`crates/contracts/src/meta.rs`), which its tests hold this to.
 */
export const LOCALIX_PROTOCOL = 4

/** The ACP version this SDK speaks (D3: the daemon's core speaks v2). */
export const ACP_VERSION = 2

/** The `_meta` key each side advertises the extension under. */
export const PROTOCOL_KEY = 'ai.localix/protocol'

/** What judging an answer can find wrong with it: the failures that are not the transport's. */
export type AnswerFailure = Extract<
  ConnectFailure,
  { readonly kind: 'version' | 'protocol' | 'meta' }
>

/**
 * The daemon's answer judged: the extension with what the daemon said of itself, or plain ACP
 * (another ACP agent, which may still have said itself), or why the client cannot go on.
 */
export type InitializeVerdict =
  | { readonly ok: true; readonly extension: true; readonly daemon: DaemonMeta }
  | { readonly ok: true; readonly extension: false; readonly daemon: DaemonMeta | null }
  | { readonly ok: false; readonly failure: AnswerFailure }

/** The `initialize` params: this client, its capabilities, and the extension advertised. */
export function initializeParams(
  client: Implementation,
  capabilities: ClientCapabilities = {},
): InitializeRequest {
  return {
    protocolVersion: ACP_VERSION,
    info: client,
    capabilities: {
      ...capabilities,
      _meta: { ...capabilities._meta, [PROTOCOL_KEY]: LOCALIX_PROTOCOL },
    },
  }
}

/** Judges the daemon's `initialize` answer; pure, so a core and its tests call it directly. */
export function checkInitialize(answer: InitializeResponse): InitializeVerdict {
  if (answer.protocolVersion !== ACP_VERSION) {
    return { ok: false, failure: { kind: 'version', answered: answer.protocolVersion } }
  }
  const daemonRead = readMeta('InitializeResponse', answer, 'ai.localix/daemon')
  const protocolRead = readMeta('AgentCapabilities', answer.capabilities, PROTOCOL_KEY)
  if (!protocolRead.ok) {
    return { ok: false, failure: { kind: 'meta', key: PROTOCOL_KEY, error: protocolRead.error } }
  }
  const protocol = protocolRead.value
  if (protocol !== undefined && protocol !== LOCALIX_PROTOCOL) {
    const version = daemonRead.ok ? (daemonRead.value?.version ?? null) : null
    const failure = { kind: 'protocol', sdk: LOCALIX_PROTOCOL, daemon: protocol, version } as const
    return { ok: false, failure }
  }
  if (!daemonRead.ok) {
    return {
      ok: false,
      failure: { kind: 'meta', key: 'ai.localix/daemon', error: daemonRead.error },
    }
  }
  const daemon = daemonRead.value ?? null
  if (protocol === undefined) return { ok: true, extension: false, daemon }
  if (daemon === null) {
    const error = { path: '', message: 'the daemon advertised the extension without saying itself' }
    return { ok: false, failure: { kind: 'meta', key: 'ai.localix/daemon', error } }
  }
  return { ok: true, extension: true, daemon }
}
