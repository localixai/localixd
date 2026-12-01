/**
 * Newline-delimited JSON, as `localixd acp` speaks on stdio: one message a line, the text arriving
 * cut anywhere. Pure, so a host with its own byte stream frames with it too. Bounded (S6,
 * LS-EVT-6): a line longer than the limit is dropped whole, up to its newline, and counted, so a
 * runaway peer cannot grow the buffer without end.
 */

/** 64 MiB, the most the daemon sends in one message (S6), counted in UTF-16 units of the text. */
export const MAX_LINE = 64 * 1024 * 1024

/** What is kept between chunks: the tail of a line not ended yet, or that one is being dropped. */
export interface LineBuffer {
  readonly text: string
  /** The line in progress went over the limit: everything up to its newline is dropped. */
  readonly skipping: boolean
}

/** What one chunk completed. */
export interface Lines {
  readonly buffer: LineBuffer
  /** Complete lines, without their newline or a trailing `\r`; blank ones are left out. */
  readonly lines: readonly string[]
  /** How many lines were dropped for being over the limit. */
  readonly overflows: number
}

/** Nothing held yet. */
export const EMPTY_LINES: LineBuffer = { text: '', skipping: false }

function cleaned(whole: string): string | null {
  const text = whole.endsWith('\r') ? whole.slice(0, -1) : whole
  return text.trim().length === 0 ? null : text
}

/** The lines `chunk` completes after what `buffer` held. */
export function splitLines(buffer: LineBuffer, chunk: string, limit: number = MAX_LINE): Lines {
  const parts = chunk.split('\n')
  const lines: string[] = []
  let overflows = 0
  let skipping = buffer.skipping
  let head = buffer.text
  const last = parts.length - 1
  for (let at = 0; at < last; at += 1) {
    const whole = head + (parts[at] ?? '')
    head = ''
    if (skipping || whole.length > limit) {
      if (!skipping) overflows += 1
      skipping = false
      continue
    }
    const kept = cleaned(whole)
    if (kept !== null) lines.push(kept)
  }
  const tail = head + (parts[last] ?? '')
  if (skipping) return { buffer: { text: '', skipping: true }, lines, overflows }
  if (tail.length > limit) {
    return { buffer: { text: '', skipping: true }, lines, overflows: overflows + 1 }
  }
  return { buffer: { text: tail, skipping: false }, lines, overflows }
}

/** One message as a line to send: its text and the newline. */
export function line(text: string): string {
  return `${text}\n`
}
