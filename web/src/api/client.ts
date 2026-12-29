// Every call to the server goes through here: one place adds the token, reads errors the
// same way, and gives up on a call that hangs.

import { base } from '@/api/demo'

/** An answer the server refused, or no answer at all. `code` is the server's error code. */
export class ApiError extends Error {
  readonly status: number | null
  readonly code: string | null
  constructor(message: string, status: number | null = null, code: string | null = null) {
    super(message)
    this.name = 'ApiError'
    this.status = status
    this.code = code
  }

  /** The server wants a token this page has not given, or a wrong one. */
  get needsToken(): boolean {
    return this.status === 401
  }
}

/** Sent on the window, with the call's path, when a call that changes data has worked. */
export const CHANGED = 'dhanboard:changed'
/** Sent on the window when the server refuses a call for want of its token. */
export const NEEDS_TOKEN = 'dhanboard:needs-token'
const TOKEN_KEY = 'dhanboard.apiToken'
/** A call with no answer after this long is given up. */
export const TIMEOUT_MS = 30_000

/** The token from API_TOKEN, as the person gave it to this browser. Kept for this tab only. */
export const token = {
  get: (): string | null => sessionStorage.getItem(TOKEN_KEY),
  set: (value: string) => sessionStorage.setItem(TOKEN_KEY, value.trim()),
  clear: () => sessionStorage.removeItem(TOKEN_KEY),
}

export type QueryValue = string | number | boolean | null | undefined | readonly (string | number)[]

/** `?a=1&b=x`, leaving out empty values; a list is written comma separated, as the API reads it. */
export function queryString(params: Record<string, QueryValue> = {}): string {
  const q = new URLSearchParams()
  for (const [key, value] of Object.entries(params)) {
    if (value === null || value === undefined) continue
    if (Array.isArray(value)) {
      if (value.length > 0) q.set(key, value.join(','))
    } else {
      q.set(key, String(value))
    }
  }
  const s = q.toString()
  return s ? `?${s}` : ''
}

/** A path with each `{name}` replaced by its value, encoded. */
export function pathWith(template: string, values: Record<string, string | number> = {}): string {
  return template.replace(/\{(\w+)\}/g, (_, name: string) => {
    const value = values[name]
    if (value === undefined) throw new Error(`No value for {${name}}`)
    return encodeURIComponent(String(value))
  })
}

export function headers(extra: Record<string, string> = {}): Record<string, string> {
  const h: Record<string, string> = { Accept: 'application/json', ...extra }
  const t = token.get()
  if (t) h.Authorization = `Bearer ${t}`
  return h
}

/** A signal that ends when the caller's does, or after `ms`. */
export function withTimeout(signal: AbortSignal | undefined, ms = TIMEOUT_MS): AbortSignal {
  const timeout = AbortSignal.timeout(ms)
  return signal ? AbortSignal.any([signal, timeout]) : timeout
}

/** What became of a call that got no whole answer. The caller's own abort stays as it is. */
function lost(e: unknown, signal: AbortSignal | undefined): unknown {
  if (signal?.aborted) return e
  if (e instanceof DOMException && e.name === 'TimeoutError') return new ApiError('The server took too long to answer.')
  // A token that cannot go in a header (a line break pasted in, say) fails before sending.
  if (e instanceof TypeError && token.get() !== null && /header/i.test(e.message)) {
    token.clear()
    window.dispatchEvent(new Event(NEEDS_TOKEN))
    return new ApiError('That token cannot be sent. Give it again.')
  }
  return new ApiError('The server could not be reached.')
}

/** The server's own words for a refusal, when it sent some. */
async function errorOf(res: Response): Promise<ApiError> {
  let message = res.statusText || `The server answered ${res.status}`
  let code: string | null = null
  try {
    const body = (await res.json()) as { error?: { code?: unknown; message?: unknown } }
    if (typeof body.error?.message === 'string') message = body.error.message
    if (typeof body.error?.code === 'string') code = body.error.code
  } catch {
    // Not JSON: keep the status text.
  }
  return new ApiError(message, res.status, code)
}

export interface CallOptions {
  method?: 'GET' | 'POST' | 'PUT' | 'DELETE'
  query?: Record<string, QueryValue>
  /** Sent as JSON. */
  json?: unknown
  /** Sent as it is (a form with files). */
  form?: FormData
  signal?: AbortSignal
  timeoutMs?: number
}

/** The raw answer to a call the server accepted; refusals throw ApiError. */
export async function send(path: string, opts: CallOptions = {}): Promise<Response> {
  const extra: Record<string, string> = {}
  let body: BodyInit | undefined
  if (opts.json !== undefined) {
    extra['Content-Type'] = 'application/json'
    body = JSON.stringify(opts.json)
  } else if (opts.form) {
    body = opts.form
  }
  let res: Response
  try {
    res = await fetch(`${base()}${path}${queryString(opts.query)}`, {
      method: opts.method ?? 'GET',
      headers: headers(extra),
      body,
      signal: withTimeout(opts.signal, opts.timeoutMs),
      credentials: 'same-origin',
    })
  } catch (e) {
    throw lost(e, opts.signal)
  }
  if (!res.ok) {
    // The screens make way for the token field (see state/token.tsx).
    if (res.status === 401) window.dispatchEvent(new Event(NEEDS_TOKEN))
    throw await errorOf(res)
  }
  // The screens reload what this changed at once, not only when the server's event comes.
  if ((opts.method ?? 'GET') !== 'GET') window.dispatchEvent(new CustomEvent(CHANGED, { detail: `${path}${queryString(opts.query)}` }))
  return res
}

/** A call whose answer is JSON. */
export async function call<T>(path: string, opts: CallOptions = {}): Promise<T> {
  const res = await send(path, opts)
  if (res.status === 204) return undefined as T
  try {
    return (await res.json()) as T
  } catch (e) {
    if (e instanceof DOMException) throw lost(e, opts.signal)
    throw new ApiError('The server sent an answer this page cannot read.', res.status)
  }
}
