import { afterEach, describe, expect, it, vi } from 'vitest'
import { ApiError, NEEDS_TOKEN, call, pathWith, queryString, token } from '@/api/client'
import { listen, parseEvents } from '@/api/events'
import { areasOfChange, staleAfter } from '@/api/keys'
import { shouldRetry } from '@/queryClient'

const answer = (status: number, body: unknown) =>
  new Response(typeof body === 'string' ? body : JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })

afterEach(() => {
  vi.unstubAllGlobals()
  sessionStorage.clear()
})

describe('addresses', () => {
  it('writes a query, lists comma separated, empty values left out', () => {
    expect(queryString({ member_ids: [1, 2], status: undefined, fy: '2026-27', checks: true, x: null })).toBe('?member_ids=1%2C2&fy=2026-27&checks=true')
    expect(queryString({ member_ids: [] })).toBe('')
  })
  it('encodes each part of a path', () => {
    expect(pathWith('/tax/{member}/{fy}', { member: 'all', fy: '2026-27' })).toBe('/tax/all/2026-27')
    expect(pathWith('/goals/{id}', { id: '../x' })).toBe('/goals/..%2Fx')
    expect(() => pathWith('/goals/{id}')).toThrow()
  })
})

describe('calls', () => {
  it('sends the token in a header, never in the address', async () => {
    const fetch = vi.fn(async (_url: string, _init?: RequestInit) => answer(200, []))
    vi.stubGlobal('fetch', fetch)
    token.set('  made-up-token ')
    await call('/members', { query: { member_ids: [1] } })
    const [url, init] = fetch.mock.calls[0] as [string, RequestInit]
    expect(url).toBe('/api/members?member_ids=1')
    expect((init.headers as Record<string, string>).Authorization).toBe('Bearer made-up-token')
  })
  it('sends JSON with its type', async () => {
    const fetch = vi.fn(async (_url: string, _init?: RequestInit) => answer(201, { id: 3 }))
    vi.stubGlobal('fetch', fetch)
    expect(await call<{ id: number }>('/goals', { method: 'POST', json: { name: 'House' } })).toEqual({ id: 3 })
    const init = fetch.mock.calls[0][1] as RequestInit
    expect(init.body).toBe('{"name":"House"}')
    expect((init.headers as Record<string, string>)['Content-Type']).toBe('application/json')
  })
  it('gives the server’s words and code for a refusal', async () => {
    vi.stubGlobal('fetch', async () => answer(422, { error: { code: 'INVALID', message: 'Write the year as 2026-27.' } }))
    const e = await call('/tax/1/x').catch((x: unknown) => x)
    expect(e).toBeInstanceOf(ApiError)
    expect(e).toMatchObject({ message: 'Write the year as 2026-27.', status: 422, code: 'INVALID' })
  })
  it('keeps the status text when a refusal is not JSON', async () => {
    vi.stubGlobal('fetch', async () => new Response('<html>', { status: 502, statusText: 'Bad Gateway' }))
    await expect(call('/meta')).rejects.toMatchObject({ message: 'Bad Gateway', status: 502, code: null })
  })
  it('asks for the token when the server wants it', async () => {
    vi.stubGlobal('fetch', async () => answer(401, { error: { code: 'UNAUTHORIZED', message: 'Give the token.' } }))
    const heard = vi.fn()
    window.addEventListener(NEEDS_TOKEN, heard)
    await expect(call('/members')).rejects.toMatchObject({ needsToken: true })
    window.removeEventListener(NEEDS_TOKEN, heard)
    expect(heard).toHaveBeenCalledOnce()
  })
  it('says the server could not be reached', async () => {
    vi.stubGlobal('fetch', async () => {
      throw new TypeError('fetch failed')
    })
    await expect(call('/members')).rejects.toMatchObject({ message: 'The server could not be reached.', status: null })
  })
  it('tries again after a lost connection, never after a refusal', () => {
    expect(shouldRetry(0, new ApiError('lost'))).toBe(true)
    expect(shouldRetry(0, new ApiError('busy', 503))).toBe(true)
    expect(shouldRetry(2, new ApiError('lost'))).toBe(false)
    expect(shouldRetry(0, new ApiError('no', 404))).toBe(false)
    expect(shouldRetry(0, new ApiError('no', 401))).toBe(false)
  })
})

describe('events', () => {
  it('reads change events and keeps an unfinished one', () => {
    const { changes, rest } = parseEvents('event: change\ndata: {"area":"prices"}\n\n: keep-alive\n\nevent: change\r\ndata: {"area":"ta')
    expect(changes).toEqual([{ area: 'prices' }])
    expect(rest).toBe('event: change\ndata: {"area":"ta')
  })
  it('skips events it does not know', () => {
    const { changes } = parseEvents('data: {"area":"x"}\n\nevent: change\ndata: not json\n\nevent: change\ndata: {"area": 5}\n\n')
    expect(changes).toEqual([])
  })
  it('loads again what a change makes stale', () => {
    expect(staleAfter('prices')).toContain('portfolio')
    expect(staleAfter('prices')).toContain('tax')
    expect(staleAfter('itr')).toEqual(['itr', 'tax'])
    expect(staleAfter('something new')).toContain('inbox')
    expect(staleAfter('all')).toHaveLength(13)
  })
})

describe('the event stream, cut anywhere', () => {
  it('keeps an event whose CRLF falls between two pieces', () => {
    const first = parseEvents('event: change\r\ndata: {"area":"tax"}\r\n\r')
    expect(first.changes).toEqual([])
    const second = parseEvents(first.rest + '\nevent: change\r\n')
    expect(second.changes).toEqual([{ area: 'tax' }])
  })
})

describe('a token that cannot be sent', () => {
  it('is dropped, and asked for again', async () => {
    token.set('made-up-token')
    vi.stubGlobal('fetch', async () => {
      throw new TypeError("Failed to execute 'fetch': Invalid value in header")
    })
    const heard = vi.fn()
    window.addEventListener(NEEDS_TOKEN, heard)
    await expect(call('/members')).rejects.toMatchObject({ status: null })
    window.removeEventListener(NEEDS_TOKEN, heard)
    expect(heard).toHaveBeenCalledOnce()
    expect(token.get()).toBeNull()
  })
})

describe('listening', () => {
  it('passes each change on, in a header-only call, and lets go when stopped', async () => {
    const enc = new TextEncoder()
    let cancelled = false
    const body = new ReadableStream<Uint8Array>({
      start(c) {
        c.enqueue(enc.encode('event: change\ndata: {"area":"go'))
        c.enqueue(enc.encode('als"}\n\n'))
      },
      cancel() {
        cancelled = true
      },
    })
    const fetch = vi.fn(async (_url: string, _init?: RequestInit) => new Response(body, { status: 200 }))
    vi.stubGlobal('fetch', fetch)
    token.set('made-up-token')
    const stop = new AbortController()
    const seen: string[] = []
    const opened = vi.fn()
    const done = listen((c) => { seen.push(c.area); stop.abort() }, opened, stop.signal)
    await done
    expect(seen).toEqual(['goals'])
    expect(opened).toHaveBeenCalledOnce()
    expect(fetch.mock.calls[0][0]).toBe('/api/events')
    expect((fetch.mock.calls[0][1]?.headers as Record<string, string>).Authorization).toBe('Bearer made-up-token')
    await vi.waitFor(() => expect(cancelled).toBe(true))
  })
})

describe('what a change touches', () => {
  it('names the areas as the server does', () => {
    expect(areasOfChange('/goals/allocations')).toEqual(['goals'])
    expect(areasOfChange('/portfolio/targets')).toEqual(['portfolio'])
    expect(areasOfChange('/imports/3/commit')).toEqual(['imports', 'assets'])
    expect(areasOfChange('/itr/returns/2/generate?confirm=true')).toEqual(['itr', 'tax'])
    expect(areasOfChange('/imports/preview?source=cas')).toEqual([])
    expect(areasOfChange('/inbox/check?dry_run=true')).toEqual([])
    expect(areasOfChange('/inbox/check')).toEqual(['inbox', 'assets'])
  })
})
