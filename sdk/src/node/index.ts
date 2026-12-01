/**
 * `@localix-ai/localixd-sdk/node`: Node's two ways to the daemon, each a `Transport` for
 * `connect`. `stdioTransport` starts `localixd acp` (which reaches or starts the shared `serve`);
 * `socketTransport` opens the running `serve`'s socket. The rest of the SDK does no I/O (P1).
 */
export { FORCE_AFTER_MS, stdioTransport } from './stdio.js'
export type { StdioCloseOptions, StdioOptions, StdioTransport } from './stdio.js'
export { checkHead, daemonSocketPath, socketTransport } from './socket.js'
export type { SocketOptions } from './socket.js'
export { TransportError } from './ended.js'
export type { TransportEnd } from './ended.js'
