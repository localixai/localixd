/**
 * `stdioTransport`'s control of its process, against stand-ins: told its pid when it starts, after
 * its input ends a grace period before `SIGTERM` and another before `SIGKILL`, and detaching,
 * which ends the transport and leaves the process running.
 */
import { afterEach, describe, expect, test } from 'bun:test'

import type { TransportListener } from '../src/index.js'
import { stdioTransport } from '../src/node/index.js'
import type { TransportEnd } from '../src/node/index.js'

/** A program that exits when its input ends, as `localixd acp` does. */
const POLITE = `process.stdin.resume(); process.stdin.on('end', () => process.exit(0))`
/** A program that runs on when its input ends: only a kill stops it. */
const STUBBORN = `process.stdin.resume(); process.stdin.on('end', () => {}); setInterval(() => {}, 1000)`
/** `STUBBORN` that also ignores `SIGTERM`, and says so on a line once it does: only `SIGKILL` stops it. */
const DEAF = `process.on('SIGTERM', () => {}); ${STUBBORN}; process.stdout.write('ready\\n')`

const leftRunning: number[] = []
afterEach(() => {
  for (const pid of leftRunning.splice(0)) {
    try {
      process.kill(pid, 'SIGKILL')
    } catch {
      // Already gone: nothing to stop.
    }
  }
})

/** Starts a transport over `script`, its pid and its end. */
async function started(script: string) {
  const { promise: spawned, resolve: onSpawn } = Promise.withResolvers<number>()
  const { promise: ended, resolve: end } = Promise.withResolvers<unknown>()
  const { promise: first, resolve: line } = Promise.withResolvers<string>()
  const transport = stdioTransport({
    command: process.execPath,
    args: ['-e', script],
    windowsHide: true,
    onSpawn: ({ pid }) => onSpawn(pid),
  })
  const listener: TransportListener = { message: line, value: () => {}, end }
  transport.start(listener)
  const pid = await spawned
  leftRunning.push(pid)
  return { transport, pid, ended, first }
}

function alive(pid: number): boolean {
  try {
    process.kill(pid, 0)
    return true
  } catch {
    return false
  }
}

describe('stdioTransport, its process', () => {
  test('onSpawn tells the pid of the process started', async () => {
    const { transport, pid, ended } = await started(POLITE)
    expect(pid).toBeGreaterThan(0)
    expect(alive(pid)).toBe(true)
    transport.close()
    expect(await ended).toEqual({ kind: 'exit', code: 0, signal: null })
  })

  test('onSpawn is not called for a program that is not there', async () => {
    let told = false
    const { promise: ended, resolve: end } = Promise.withResolvers<unknown>()
    const transport = stdioTransport({
      command: '/nonexistent/localixd',
      onSpawn: () => (told = true),
    })
    transport.start({ message: () => {}, value: () => {}, end })
    expect(await ended).toMatchObject({ kind: 'failed' })
    expect(told).toBe(false)
  })

  test('close with a grace period leaves a polite process to exit on its own', async () => {
    const { transport, ended } = await started(POLITE)
    transport.close({ killAfterMs: 5_000 })
    expect(await ended).toEqual({ kind: 'exit', code: 0, signal: null })
  })

  test('close asks a process still running after the grace period to stop, and it does', async () => {
    const { transport, pid, ended } = await started(STUBBORN)
    transport.close({ killAfterMs: 50, forceAfterMs: 5_000 })
    expect(await ended).toEqual({ kind: 'exit', code: null, signal: 'SIGTERM' })
    expect(alive(pid)).toBe(false)
  })

  test('close kills a process that ignores SIGTERM after the second grace period', async () => {
    const { transport, pid, ended, first } = await started(DEAF)
    expect(await first).toBe('ready')
    const asked = Date.now()
    transport.close({ killAfterMs: 50, forceAfterMs: 150 })
    expect(await ended).toEqual({ kind: 'exit', code: null, signal: 'SIGKILL' })
    expect(Date.now() - asked).toBeGreaterThanOrEqual(150)
    expect(alive(pid)).toBe(false)
  })

  test('detach ends the transport and leaves the process running', async () => {
    const { transport, pid, ended } = await started(STUBBORN)
    transport.detach()
    const end = (await ended) as TransportEnd
    expect(end).toEqual({ kind: 'detached', pid })
    expect(alive(pid)).toBe(true)
    // Nothing more goes to it, and closing a detached transport does not stop it.
    transport.send('{}')
    transport.close({ killAfterMs: 10 })
    await new Promise((resolve) => setTimeout(resolve, 50))
    expect(alive(pid)).toBe(true)
  })
})
