/**
 * Bytes that arrive in chunks, read from the front: a frame's head is peeked before its whole
 * length is there, and its payload copied once when it is. Pure, no platform type.
 */
export class ByteQueue {
  private chunks: Uint8Array[] = []
  private size = 0

  /** How many bytes are held. */
  get length(): number {
    return this.size
  }

  /** Adds a chunk at the back. */
  push(chunk: Uint8Array): void {
    if (chunk.length === 0) return
    this.chunks.push(chunk)
    this.size += chunk.length
  }

  /** The first `n` bytes, left in place; `null` until that many are held. */
  peek(n: number): Uint8Array | null {
    return n > this.size ? null : this.copy(n, false)
  }

  /** The first `n` bytes, taken out; `null` until that many are held. */
  take(n: number): Uint8Array | null {
    return n > this.size ? null : this.copy(n, true)
  }

  private copy(n: number, consume: boolean): Uint8Array {
    const out = new Uint8Array(n)
    let filled = 0
    let index = 0
    while (filled < n) {
      const chunk = this.chunks[index]
      if (chunk === undefined) break
      const part = chunk.subarray(0, n - filled)
      out.set(part, filled)
      filled += part.length
      if (consume && part.length === chunk.length) {
        this.chunks.shift()
      } else if (consume) {
        this.chunks[index] = chunk.subarray(part.length)
      } else {
        index += 1
      }
    }
    if (consume) this.size -= n
    return out
  }
}
