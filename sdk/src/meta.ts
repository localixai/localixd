/**
 * The daemon's `_meta` keys read from the types that carry them (`MetaCarriers`), each decoded by
 * the schema's own decoder for that key on that carrier. Our keys ride inside ACP's open `_meta`,
 * which the peer's decoders pass as they are (D4: only the daemon writes `ai.localix/*`), so the
 * key is decoded where it is read. The module is the client's (`scripts/gen.ts`, `as: 'client'`),
 * so it has decoders only for what a client receives, and the generated `ReceivedCarriers` lists
 * those carriers. The table below is typed by it: a carrier or key the schemas add, or a decoder
 * of the wrong shape, does not compile.
 */
import {
  decodeApprovalsMeta,
  decodeAt,
  decodeCursor,
  decodeDaemonMeta,
  decodeHarnessMeta,
  decodeHarnessPick,
  decodeHistoryMeta,
  decodeListMeta,
  decodePlaceMeta,
  decodePromptMeta,
  decodeProtocolMeta,
  decodeSubagentMeta,
  decodeTurnMeta,
} from './generated/decoders.js'
import type { ReceivedCarriers } from './generated/protocol.js'
import type { Decoded, Decoder } from './generated/runtime/decode.js'

/** The carriers a client receives, each with its keys: what `readMeta` reads. */
export type { ReceivedCarriers }

/** A carrier's keys, each with the decoder of its value there. */
type CarrierDecoders = {
  readonly [C in keyof ReceivedCarriers]: {
    readonly [K in keyof ReceivedCarriers[C]]-?: Decoder<NonNullable<ReceivedCarriers[C][K]>>
  }
}

/** What every `session/update` kind carries. */
const update = { 'ai.localix/subagent': decodeSubagentMeta, 'ai.localix/place': decodePlaceMeta }
/** A user's message or chunk: also the prompt it reports. */
const userUpdate = { ...update, 'ai.localix/prompt': decodePromptMeta }
const harness = { 'ai.localix/harness': decodeHarnessMeta }

const carriers: CarrierDecoders = {
  InitializeResponse: { 'ai.localix/daemon': decodeDaemonMeta },
  AgentCapabilities: { 'ai.localix/protocol': decodeProtocolMeta },
  NewSessionResponse: harness,
  ResumeSessionResponse: harness,
  SessionInfo: { ...harness, 'ai.localix/turn': decodeTurnMeta },
  SessionConfigSelectGroup: harness,
  AuthStatusUpdateNotification: { 'ai.localix/harness': decodeHarnessPick },
  ContentChunk: userUpdate,
  UserMessage: userUpdate,
  AgentMessage: update,
  AgentThought: update,
  RunningStateUpdate: update,
  IdleStateUpdate: update,
  RequiresActionStateUpdate: update,
  UnknownStateUpdate: update,
  ToolCallContentChunk: update,
  ToolCallUpdate: update,
  TerminalUpdate: update,
  TerminalOutputChunk: update,
  PlanUpdate: update,
  PlanRemoved: update,
  AvailableCommandsUpdate: update,
  SessionInfoUpdate: update,
  UsageUpdate: update,
  Notice: update,
  CompactionUpdate: update,
  CompactionSummaryChunk: update,
  PromptSuggestionsUpdate: update,
  CursorUpdate: update,
  SubagentUpdate: update,
  SessionMessage: update,
  SessionMessageChunk: update,
  UpdateSessionNotification: {
    'ai.localix/cursor': decodeCursor,
    'ai.localix/at': decodeAt,
    'ai.localix/history': decodeHistoryMeta,
  },
  SessionEntry: { ...harness, 'ai.localix/turn': decodeTurnMeta },
  ListSessionsResponse: { 'ai.localix/list': decodeListMeta },
  ConfigOptionUpdate: { 'ai.localix/place': decodePlaceMeta },
  SessionConfigSelectOption: { 'ai.localix/approvals': decodeApprovalsMeta },
}

/** A value that may carry `_meta`, as every generated carrier type does. */
export interface WithMeta {
  readonly _meta?: { readonly [key: string]: unknown } | null
}

/** A key's value on a carrier: absent (`undefined`), or decoded, or where it does not fit. */
export type MetaRead<T> = Decoded<T | undefined>

/**
 * Reads the key `key` of `owner._meta`, where `owner` is a `carrier` (the generated type's name):
 * `{ ok: true, value: undefined }` when it is not there, its value when it fits the schema, and
 * the error when it does not. A key the schemas do not put on that carrier, or a carrier a client
 * only sends, does not compile.
 *
 * `readMeta('InitializeResponse', answer, 'ai.localix/daemon')`
 */
export function readMeta<
  C extends keyof ReceivedCarriers,
  K extends keyof ReceivedCarriers[C] & string,
>(
  carrier: C,
  owner: WithMeta | null | undefined,
  key: K,
): MetaRead<NonNullable<ReceivedCarriers[C][K]>> {
  const meta = owner?._meta
  if (meta === undefined || meta === null || !Object.hasOwn(meta, key)) {
    return { ok: true, value: undefined }
  }
  const decode = carriers[carrier][key] as unknown as Decoder<NonNullable<ReceivedCarriers[C][K]>>
  return decode(meta[key])
}
