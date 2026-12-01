/** `splitLines`: lines cut anywhere joined again, blank ones dropped, long ones dropped whole. */
import { describe, expect, test } from 'bun:test'

import { EMPTY_LINES, line, splitLines } from '../src/index.js'

function feed(chunks: readonly string[], limit?: number) {
  let buffer = EMPTY_LINES
  const lines: string[] = []
  let overflows = 0
  for (const chunk of chunks) {
    const read = splitLines(buffer, chunk, limit)
    buffer = read.buffer
    lines.push(...read.lines)
    overflows += read.overflows
  }
  return { lines, overflows, buffer }
}

describe('splitLines', () => {
  test('joins a line cut anywhere and keeps the tail', () => {
    const read = feed(['{"a"', ':1}\n{"b":2}\r\n\n{"c', '"'])
    expect(read.lines).toEqual(['{"a":1}', '{"b":2}'])
    expect(read.buffer).toEqual({ text: '{"c"', skipping: false })
  })

  test('every split point of a stream gives the same lines', () => {
    const stream = `${line('{"x":"é"}')}${line('{"y":[1,2]}')}`
    for (let at = 0; at <= stream.length; at += 1) {
      expect(feed([stream.slice(0, at), stream.slice(at)]).lines).toEqual([
        '{"x":"é"}',
        '{"y":[1,2]}',
      ])
    }
  })

  test('drops a line over the limit whole, across chunks, and goes on', () => {
    const read = feed(['12345', '678', '9\nok\n'], 4)
    expect(read.lines).toEqual(['ok'])
    expect(read.overflows).toBe(1)
  })
})
