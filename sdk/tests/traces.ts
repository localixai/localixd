/**
 * The daemon's recorded conformance traces (`crates/localixd/tests/conformance/traces/`, V3), read
 * for the SDK's tests: each message with the way it went.
 */
import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'

export const TRACES = join(import.meta.dir, '../../crates/localixd/tests/conformance/traces')

/** One message of a trace. */
export interface Recorded {
  readonly dir: 'to-daemon' | 'from-daemon'
  readonly msg: Record<string, unknown>
}

/** One trace by its file's name. */
export interface Trace {
  readonly name: string
  readonly messages: readonly Recorded[]
}

/** Every trace, by name. */
export function traces(): Trace[] {
  return readdirSync(TRACES)
    .filter((file) => file.endsWith('.jsonl'))
    .toSorted()
    .map((file) => ({
      name: file.replace(/\.jsonl$/, ''),
      messages: readFileSync(join(TRACES, file), 'utf8')
        .split('\n')
        .filter((line) => line.trim() !== '')
        .map((line) => JSON.parse(line) as Recorded),
    }))
}

/** The ACP version a trace's client asked for in its first `initialize`, if it sent one. */
export function askedVersion(trace: Trace): number | undefined {
  const init = trace.messages.find((m) => m.dir === 'to-daemon' && m.msg['method'] === 'initialize')
  const params = init?.msg['params'] as { protocolVersion?: unknown } | undefined
  return typeof params?.protocolVersion === 'number' ? params.protocolVersion : undefined
}
