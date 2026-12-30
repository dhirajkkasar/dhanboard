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
import holdingsFd from '@/test/fixtures/holdings-FD.json'
import holdingsUs from '@/test/fixtures/holdings-STOCK_US.json'
import holdingsRe from '@/test/fixtures/holdings-REAL_ESTATE.json'
import holdingsEpf from '@/test/fixtures/holdings-EPF.json'
import asset52 from '@/test/fixtures/asset-52.json'
import asset52Txns from '@/test/fixtures/asset-52-transactions.json'
import asset54 from '@/test/fixtures/asset-54.json'
import asset54Txns from '@/test/fixtures/asset-54-transactions.json'
import asset54Lots from '@/test/fixtures/asset-54-lots.json'
import asset10 from '@/test/fixtures/asset-10.json'
import asset10Txns from '@/test/fixtures/asset-10-transactions.json'
import asset46 from '@/test/fixtures/asset-46.json'
import asset46Txns from '@/test/fixtures/asset-46-transactions.json'
import asset46Txns2 from '@/test/fixtures/asset-46-transactions-2.json'
import asset53 from '@/test/fixtures/asset-53.json'
import asset53Txns from '@/test/fixtures/asset-53-transactions.json'
import holdingsRd from '@/test/fixtures/holdings-RD.json'
import familyInfo from '@/test/fixtures/family-info.json'
import goal1 from '@/test/fixtures/goal-1.json'
import goal1WhatIf from '@/test/fixtures/goal-1-what-if.json'
import tax1Last from '@/test/fixtures/tax-1-2025-26.json'
import meta from '@/test/fixtures/meta.json'
import inboxAll from '@/test/fixtures/inbox-all.json'
import importBatches from '@/test/fixtures/import-batches.json'
import itrReturns1 from '@/test/fixtures/itr-returns-1.json'
import itrReturns2 from '@/test/fixtures/itr-returns-2.json'
import itrReturn3 from '@/test/fixtures/itr-return-3.json'
import itrReturn3Checks from '@/test/fixtures/itr-return-3-checks.json'
import itrAssemble3 from '@/test/fixtures/itr-assemble-3.json'

export const fixtures = { meta, members, holdings, holdingsMf, holdings2, portfolio, portfolio2, snapshots, goals, inbox, asset52, asset54, asset54Lots, asset10, asset46, familyInfo, goal1, tax1, tax1Last, inboxAll, importBatches, itrReturns1, itrReturns2, itrReturn3, itrReturn3Checks, itrAssemble3 }

const BY_TYPE: Record<string, unknown> = { MF: holdingsMf, FD: holdingsFd, STOCK_US: holdingsUs, REAL_ESTATE: holdingsRe, EPF: holdingsEpf, RD: holdingsRd }

export const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })

export type Handler = (query: URLSearchParams, init: RequestInit) => Response | Promise<Response>
export type Routes = Record<string, Handler>

/** The answers the screens ask for, keyed by path; a test changes one by setting it. */
export function demoRoutes(): Routes {
  const forMember = (all: unknown, two: unknown) => (q: URLSearchParams) => json(q.get('member_ids') === '2' ? two : all)
  return {
    '/api/members': () => json(members),
    '/api/holdings': (q) => json(BY_TYPE[q.get('types') ?? ''] ?? (q.get('member_ids') === '2' ? holdings2 : holdings)),
    '/api/assets/52': () => json(asset52),
    '/api/assets/52/transactions': () => json(asset52Txns),
    '/api/assets/54': () => json(asset54),
    '/api/assets/54/transactions': () => json(asset54Txns),
    '/api/assets/54/lots': () => json(asset54Lots),
    '/api/assets/10': () => json(asset10),
    '/api/assets/10/transactions': () => json(asset10Txns),
    '/api/assets/46': () => json(asset46),
    '/api/assets/46/transactions': (q) => json(q.get('page') === '2' ? asset46Txns2 : asset46Txns),
    '/api/assets/53': () => json(asset53),
    '/api/assets/53/transactions': () => json(asset53Txns),
    '/api/goals/1': (q) => json(q.has('monthly') ? goal1WhatIf : goal1),
    '/api/family-info': () => json(familyInfo),
    '/api/assets/999': () => json({ error: { code: 'NOT_FOUND', message: 'Asset 999 not found' } }, 404),
    '/api/portfolio': forMember(portfolio, portfolio2),
    '/api/snapshots': () => json(snapshots),
    '/api/goals': () => json(goals),
    '/api/tax/1/2026-27': () => json(tax1),
    '/api/tax/2/2026-27': () => json(tax2),
    '/api/tax/1/2025-26': () => json(tax1Last),
    '/api/meta': () => json(meta),
    '/api/setup': () => json({ owned: [], missing: [], accepted: false, incomplete: false, banner: false }),
    '/api/start-at-login': () => json({ available: true, on: false, note: null }),
    '/api/inbox/summary-email': () => json(null),
    '/api/inbox': (q) => json(q.get('status') === 'waiting' ? inbox : inboxAll),
    '/api/imports/batches': () => json(importBatches),
    '/api/itr/returns': (q) => json(q.get('member_id') === '2' ? itrReturns2 : itrReturns1),
    '/api/itr/returns/2': () => json({ ...itrReturns1.returns[1], input: null, input_message: 'The stored return cannot be read (line 1, column 12)', draft: null }),
    '/api/itr/returns/3': (q) => json(q.get('checks') === 'true' ? itrReturn3Checks : itrReturn3),
    '/api/itr/returns/3/input': () => json(itrReturn3),
    '/api/itr/returns/3/assemble': () => json(itrAssemble3),
    '/api/events': () => json({ error: { code: 'TOO_MANY_STREAMS', message: 'busy' } }, 503),
    // Made up by hand: the server fetches the fund's prices from the web, which these tests do not reach.
    // The holdings' own figures are the overview's.
    '/api/benchmark': (q) => json({
      fund: 'UTI Nifty 50 Index Fund, Direct Plan, Growth', scheme_code: '120716', dividends_included: true, message: null,
      compared: q.get('member_ids') === '2'
        ? { from: '2021-06-01', priced_on: '2026-12-24', your_value: portfolio2.overview.total_current_value, your_xirr: portfolio2.overview.xirr, fund_value: 950000, fund_xirr: 0.112 }
        : { from: '2019-04-01', priced_on: '2026-12-24', your_value: portfolio.overview.total_current_value, your_xirr: portfolio.overview.xirr, fund_value: 19700000, fund_xirr: 0.081 },
    }),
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
