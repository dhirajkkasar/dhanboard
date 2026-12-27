// A made-up server for screen tests: the Rust server's own answers on the made-up demo
// database (fixtures/, captured with curl), served to the app's fetch calls.
import { vi } from 'vitest'
import { render } from '@testing-library/react'
import { createMemoryHistory } from '@tanstack/react-router'
import { App } from '@/App'
import { makeRouter } from '@/router'
import { makeQueryClient } from '@/queryClient'
import members from '@/test/fixtures/members.json'
import holdings from '@/test/fixtures/holdings.json'
import holdingsMf from '@/test/fixtures/holdings-mf.json'
import holdings2 from '@/test/fixtures/holdings-2.json'
import portfolio from '@/test/fixtures/portfolio.json'
import portfolio2 from '@/test/fixtures/portfolio-2.json'
import snapshots from '@/test/fixtures/snapshots.json'
import goals from '@/test/fixtures/goals.json'
import tax1 from '@/test/fixtures/tax-1.json'
import tax2 from '@/test/fixtures/tax-2.json'
import inbox from '@/test/fixtures/inbox-waiting.json'

export const fixtures = { members, holdings, holdingsMf, holdings2, portfolio, portfolio2, snapshots, goals, inbox }

export const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })

export type Handler = (query: URLSearchParams, init: RequestInit) => Response
export type Routes = Record<string, Handler>

/** The answers the screens ask for, keyed by path; a test changes one by setting it. */
export function demoRoutes(): Routes {
  const forMember = (all: unknown, two: unknown) => (q: URLSearchParams) => json(q.get('member_ids') === '2' ? two : all)
  return {
    '/api/members': () => json(members),
    '/api/holdings': (q) => json(q.get('types') === 'MF' ? holdingsMf : q.get('member_ids') === '2' ? holdings2 : holdings),
    '/api/portfolio': forMember(portfolio, portfolio2),
    '/api/snapshots': () => json(snapshots),
    '/api/goals': () => json(goals),
    '/api/tax/1/2026-27': () => json(tax1),
    '/api/tax/2/2026-27': () => json(tax2),
    '/api/inbox': () => json(inbox),
    '/api/events': () => json({ error: { code: 'TOO_MANY_STREAMS', message: 'busy' } }, 503),
  }
}

export interface Served {
  routes: Routes
  calls: { url: string; init: RequestInit }[]
}

/** Serves `routes` to fetch; anything else answers 404 as the server would. */
export function serve(routes: Routes = demoRoutes()): Served {
  const served: Served = { routes, calls: [] }
  vi.stubGlobal('fetch', async (url: string, init: RequestInit = {}) => {
    served.calls.push({ url, init })
    const [path, query = ''] = url.split('?')
    const route = served.routes[path]
    return route ? route(new URLSearchParams(query), init) : json({ error: { code: 'NOT_FOUND', message: 'Not Found' } }, 404)
  })
  return served
}

/** The whole app at `path`. */
export function openApp(path = '/') {
  const router = makeRouter(createMemoryHistory({ initialEntries: [path] }))
  render(<App client={makeQueryClient()} router={router} />)
  return router
}
