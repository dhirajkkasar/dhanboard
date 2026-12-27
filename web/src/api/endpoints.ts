// Each call the screens make, by what it does. Paths are the Rust server's (see /docs).
import { call, pathWith } from '@/api/client'
import type {
  AllocationResponse, AllocationTargets, AssetPage, AssetType, LotsResponse, PaginatedTransactions, Valuation, Goal, HarvestResponse, HoldingsResponse, InboxPage, Member, Meta,
  PortfolioPage, PortfolioSnapshot,
} from '@/api/types'

type Signal = AbortSignal | undefined

/** Member IDs as the API reads them; none means everyone. */
const who = (memberIds?: readonly number[]) => (memberIds && memberIds.length > 0 ? memberIds : undefined)

export const api = {
  members: {
    list: (signal?: Signal) => call<Member[]>('/members', { signal }),
  },
  meta: (signal?: Signal) => call<Meta>('/meta', { signal }),
  assets: {
    get: (id: number, signal?: Signal) => call<AssetPage>(pathWith('/assets/{id}', { id }), { signal }),
    transactions: (id: number, page: number, pageSize: number, signal?: Signal) =>
      call<PaginatedTransactions>(pathWith('/assets/{id}/transactions', { id }), { query: { page, page_size: pageSize }, signal }),
    /** Open lots and the sales matched to them, each a page. */
    lots: (id: number, openPage: number, matchedPage: number, pageSize: number, signal?: Signal) =>
      call<LotsResponse>(pathWith('/assets/{id}/lots', { id }), { query: { open_page: openPage, matched_page: matchedPage, page_size: pageSize }, signal }),
  },
  valuations: {
    /** With `confirm`, the risk of typing a value in was shown and accepted. */
    create: (assetId: number, body: { date: string; value_inr: number }, confirm: boolean) =>
      call<Valuation>(pathWith('/assets/{id}/valuations', { id: assetId }), { method: 'POST', json: body, query: { confirm: confirm || undefined } }),
  },
  portfolio: {
    /** The overview, breakdown, allocation and best and worst `n` holdings, read together. */
    page: (memberIds: readonly number[] | undefined, n: number, signal?: Signal) =>
      call<PortfolioPage>('/portfolio', { query: { member_ids: who(memberIds), n }, signal }),
    holdings: (types: readonly AssetType[] | undefined, memberIds: readonly number[] | undefined, signal?: Signal) =>
      call<HoldingsResponse>('/holdings', { query: { types, member_ids: who(memberIds) }, signal }),
    saveTargets: (targets: AllocationTargets, band: number) =>
      call<AllocationResponse>('/portfolio/targets', { method: 'PUT', json: { targets, band } }),
  },
  snapshots: {
    list: (from: string | undefined, to: string | undefined, memberIds: readonly number[] | undefined, signal?: Signal) =>
      call<PortfolioSnapshot[]>('/snapshots', { query: { from, to, member_ids: who(memberIds) }, signal }),
  },
  goals: {
    list: (signal?: Signal) => call<Goal[]>('/goals', { signal }),
  },
  tax: {
    /** This year's chances to book gains or losses; null when the year's page has none. */
    harvest: async (memberId: number, fy: string, signal?: Signal) => {
      const page = await call<{ harvest: HarvestResponse | null }>(pathWith('/tax/{member}/{fy}', { member: memberId, fy }), { signal })
      return page.harvest
    },
  },
  inbox: {
    page: (status: string | undefined, signal?: Signal) => call<InboxPage>('/inbox', { query: { status }, signal }),
  },
}
