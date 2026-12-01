/**
 * What must not compile, held by `tsc` (`bun run typecheck`): each `@ts-expect-error` line is an
 * error the types must give, so a type that grew lax fails the check as "unused". Never run.
 */
import type {
  AcpApi,
  Connection,
  InitializeVerdict,
  KnownSessionUpdate,
  LocalixApi,
  SessionUpdate,
} from '../src/index.js'
import { isKnownSessionUpdate, readMeta } from '../src/index.js'

declare const conn: Connection
declare const acp: AcpApi
declare const localix: LocalixApi

export async function wrongCalls(): Promise<void> {
  // @ts-expect-error -- the extension may be absent: `localix` is used only after the null check.
  await conn.localix.request('_ai.localix/machine/info')
  if (conn.localix !== null) await conn.localix.request('_ai.localix/machine/info')

  // @ts-expect-error -- no such method.
  await acp.request('session/nope', {})
  // @ts-expect-error -- an extension method is not plain ACP's.
  await acp.request('_ai.localix/machine/info')
  // @ts-expect-error -- and a plain method is not the extension's.
  await localix.request('session/list')
  // @ts-expect-error -- `session/new` needs its params.
  await acp.request('session/new')
  // @ts-expect-error -- `cwd` is a string.
  await acp.request('session/new', { cwd: 1, mcpServers: [] })
  // @ts-expect-error -- the daemon handles no request a client handles.
  await acp.request('session/request_permission', {})

  const list = await acp.request('session/list')
  // @ts-expect-error -- a result is its method's type.
  list.sessions.push('a session id')
}

export function wrongMeta(): number {
  // @ts-expect-error -- `ai.localix/daemon` rides on the initialize answer, not on an update.
  readMeta('UpdateSessionNotification', {}, 'ai.localix/daemon')
  // @ts-expect-error -- no such carrier.
  readMeta('Nothing', {}, 'ai.localix/at')
  // @ts-expect-error -- a carrier only a client sends is not read: the module has no decoder for it.
  readMeta('NewSessionRequest', {}, 'ai.localix/harness')
  const at = readMeta('UpdateSessionNotification', {}, 'ai.localix/at')
  // @ts-expect-error -- a read may have failed: its value is reached after `ok`.
  const ms: number = at.value
  if (at.ok && at.value !== undefined) {
    const when: number = at.value
    return when
  }
  return ms
}

export function knownUpdates(update: SessionUpdate): string {
  // @ts-expect-error -- the open union keeps a catch-all: a tag alone does not narrow it.
  const narrowed: KnownSessionUpdate = update
  if (!isKnownSessionUpdate(update)) return 'unknown'
  if (update.sessionUpdate === 'available_commands_update')
    return `${update.availableCommands.length}`
  return narrowed.sessionUpdate
}

export function verdicts(verdict: InitializeVerdict): string {
  // @ts-expect-error -- a failed verdict has no daemon: it is reached after `ok`.
  const daemon = verdict.daemon
  if (!verdict.ok) return verdict.failure.kind
  // The extension is never there without what the daemon said of itself.
  if (verdict.extension) return verdict.daemon.version
  return String(daemon)
}
