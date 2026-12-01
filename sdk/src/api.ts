/**
 * The two faces of one connection: plain ACP (`AcpApi`) and the daemon's extension (`LocalixApi`,
 * the `_ai.localix/*` methods, D3). Both call through the one client-role peer; they differ only in
 * which methods their types name, so an extension call is reached only through a connection's
 * `localix`, which is `null` unless the daemon advertised the extension.
 */
import type {
  AgentNotifications,
  AgentRequests,
  ClientRequests,
  ProtocolTables,
} from './generated/protocol.js'
import type {
  Handlers,
  NotificationHandlers,
  NotificationsOf,
  NotifyArgs,
  Peer,
  RequestArgs,
  ResultOf,
} from './generated/runtime/types.js'
import type { DaemonMeta } from './generated/types.js'

/** What every method of the extension is named with. */
export const METHOD_PREFIX = '_ai.localix/'

type Ours = `_ai.localix/${string}`
/** The methods of a table that are ACP's own. */
export type PlainOf<T> = { [K in keyof T as K extends Ours ? never : K]: T[K] }
/** The methods of a table that are the extension's. */
export type OursOf<T> = { [K in keyof T as K extends Ours ? K : never]: T[K] }

/** The client-role peer: a client of ACP talking to the agent side, the daemon. */
export type ClientPeer = Peer<ProtocolTables, 'client', 'agent'>

/** Calls the requests of table `R`, each typed by its params and result. */
export interface Requester<R> {
  request<M extends keyof R & string>(
    method: M,
    ...args: RequestArgs<R[M]>
  ): Promise<ResultOf<R[M]>>
}

/** Sends the notifications of table `N`. */
export interface Notifier<N> {
  notify<M extends keyof N & string>(method: M, ...args: NotifyArgs<N[M]>): void
}

/** Plain ACP v2 to the daemon: every agent method and notification but the extension's. */
export interface AcpApi
  extends Requester<PlainOf<AgentRequests>>, Notifier<PlainOf<AgentNotifications>> {}

/**
 * The daemon's extension, present only when its `initialize` answer advertised
 * `ai.localix/protocol` with the number this SDK speaks.
 */
export interface LocalixApi extends Requester<OursOf<AgentRequests>> {
  /** The extension's protocol number the daemon and this SDK both speak. */
  readonly protocol: number
  /** What the daemon said of itself and this device in its `initialize` answer. */
  readonly daemon: DaemonMeta
}

/**
 * The requests the daemon may send a client. A permission question is ACP's one every client
 * answers; the rest are answered "method not found" when the client has no handler for them, as
 * a client that does not advertise elicitation or MCP over ACP is never sent them.
 */
export type ClientHandlers = Pick<Handlers<ClientRequests>, 'session/request_permission'> &
  Partial<Omit<Handlers<ClientRequests>, 'session/request_permission'>>

/** A handler for any notification the daemon sends, ACP's and the extension's. */
export type ClientNotificationHandlers = NotificationHandlers<
  NotificationsOf<ProtocolTables, 'client'>,
  ProtocolTables['cancel']
>

/** The peer as its runtime is: a method's name and its arguments. */
interface Untyped {
  request(method: string, ...args: unknown[]): Promise<unknown>
  notify(method: string, ...args: unknown[]): void
}

/** The plain face of `peer`: the peer's own calls, named by fewer methods. */
export function acpOf(peer: ClientPeer): AcpApi {
  const untyped = peer as unknown as Untyped
  return {
    request: ((method: string, ...args: unknown[]) =>
      untyped.request(method, ...args)) as AcpApi['request'],
    notify: (method: string, ...args: unknown[]) => untyped.notify(method, ...args),
  }
}

/** The extension's face of `peer`, with what the daemon said of itself. */
export function localixOf(peer: ClientPeer, protocol: number, daemon: DaemonMeta): LocalixApi {
  const untyped = peer as unknown as Untyped
  const request = (method: string, ...args: unknown[]) => untyped.request(method, ...args)
  return { request: request as LocalixApi['request'], protocol, daemon }
}
