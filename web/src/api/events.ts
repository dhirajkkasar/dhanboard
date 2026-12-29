// GET /api/events, read with fetch rather than EventSource, so the token goes in a header
// and never in the address, where logs and history would keep it.
import { base } from '@/api/demo'
import { headers } from '@/api/client'
import type { Change } from '@/api/types'

/** The `change` events in a piece of the stream; `rest` is an event not yet complete. */
export function parseEvents(buffer: string): { changes: Change[]; rest: string } {
  // A lone \r at the end may be the first half of \r\n: it waits for the next piece.
  const held = buffer.endsWith('\r') ? '\r' : ''
  const text = (held ? buffer.slice(0, -1) : buffer).replace(/\r\n?/g, '\n')
  const blocks = text.split('\n\n')
  const rest = (blocks.pop() ?? '') + held
  const changes: Change[] = []
  for (const block of blocks) {
    let event = 'message'
    const data: string[] = []
    for (const line of block.split('\n')) {
      if (line.startsWith(':')) continue
      const colon = line.indexOf(':')
      const field = colon === -1 ? line : line.slice(0, colon)
      const value = colon === -1 ? '' : line.slice(colon + 1).replace(/^ /, '')
      if (field === 'event') event = value
      else if (field === 'data') data.push(value)
    }
    if (event !== 'change' || data.length === 0) continue
    try {
      const parsed = JSON.parse(data.join('\n')) as unknown
      if (parsed && typeof parsed === 'object' && typeof (parsed as Change).area === 'string') {
        changes.push({ area: (parsed as Change).area })
      }
    } catch {
      // Not an event this page knows.
    }
  }
  return { changes, rest }
}

/** The most an event may grow before the stream is dropped as broken. */
const MOST_PENDING = 64 * 1024
/** The server says something at least every 15 s; silence this long means the line is dead. */
const SILENCE_MS = 45_000
/** A stream that lasted this long worked: the next break starts again from a short pause. */
const HEALTHY_MS = 30_000

/**
 * Calls `onChange` for each change until `signal` ends. When the stream breaks, or goes
 * silent (a laptop that slept), it is opened again after a pause that grows to a minute;
 * `onOpen` runs each time it opens, so a screen can load again whatever it missed meanwhile.
 */
export async function listen(onChange: (c: Change) => void, onOpen: () => void, signal: AbortSignal): Promise<void> {
  let pause = 1_000
  while (!signal.aborted) {
    const line = new AbortController()
    let reader: ReadableStreamDefaultReader<string> | null = null
    // Ends the call and its reading: a read waiting on a dead line returns at once.
    const stop = () => {
      line.abort()
      reader?.cancel().catch(() => {})
    }
    signal.addEventListener('abort', stop)
    let silence = setTimeout(stop, SILENCE_MS)
    const heard = () => {
      clearTimeout(silence)
      silence = setTimeout(stop, SILENCE_MS)
    }
    let opened = 0
    try {
      const res = await fetch(`${base()}/events`, { headers: headers({ Accept: 'text/event-stream' }), signal: line.signal, credentials: 'same-origin' })
      // A refusal (no token, too many tabs) waits like any break.
      if (!res.ok || !res.body) throw new Error(String(res.status))
      opened = Date.now()
      heard()
      onOpen()
      reader = res.body.pipeThrough(new TextDecoderStream()).getReader()
      let pending = ''
      for (;;) {
        const { value, done } = await reader.read()
        if (done) break
        heard()
        const { changes, rest } = parseEvents(pending + value)
        pending = rest
        if (pending.length > MOST_PENDING) throw new Error('event too long')
        changes.forEach(onChange)
      }
    } catch {
      // Broken, refused or silent: tried again below.
    } finally {
      clearTimeout(silence)
      signal.removeEventListener('abort', stop)
      // Let go of this connection before opening another: the server keeps few slots.
      stop()
    }
    if (signal.aborted) return
    if (opened && Date.now() - opened >= HEALTHY_MS) pause = 1_000
    await new Promise((r) => setTimeout(r, pause))
    pause = Math.min(pause * 2, 60_000)
  }
}
