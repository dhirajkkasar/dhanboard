// Each call the screens make, by what it does. Paths are the Rust server's (see /docs).
import { call, pathWith } from '@/api/client'
import type {
  AllocationResponse, AllocationTargets, AssetPage, CheckResult, ImportBatch, InboxFile, IncomeKind, TaxPayment, TaxPaymentInput, TaxSummaryResponse, UnrealisedResponse, FamilyCard, FamilyCardInput, GoalInput, GoalProjection, HoldingShares, MissingFamilyCard, AssetType, LotsResponse, PaginatedTransactions, Valuation, Goal, HarvestResponse, HoldingsResponse, InboxPage, Member, Meta,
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
    get: (id: number, signal?: Signal) => call<Goal>(pathWith('/goals/{id}', { id }), { signal }),
    create: (data: GoalInput) => call<Goal>('/goals', { method: 'POST', json: data }),
    update: (id: number, data: Partial<GoalInput>) => call<Goal>(pathWith('/goals/{id}', { id }), { method: 'PUT', json: data }),
    delete: (id: number) => call<undefined>(pathWith('/goals/{id}', { id }), { method: 'DELETE' }),
    /** Where the goal ends up with other numbers. Saves nothing. */
    tryProjection: async (id: number, monthly: number, returnPct: number, signal?: Signal) => {
      const goal = await call<{ what_if: GoalProjection }>(pathWith('/goals/{id}', { id }), { query: { monthly, return_pct: returnPct }, signal })
      return goal.what_if
    },
    shareOut: (holdings: HoldingShares[]) => call<Goal[]>('/goals/allocations', { method: 'PUT', json: { holdings } }),
  },
  familyInfo: {
    /** The cards, and the holdings no card of their member mentions. */
    list: (signal?: Signal) => call<{ cards: FamilyCard[]; gaps: MissingFamilyCard[] }>('/family-info', { signal }),
    create: (data: FamilyCardInput) => call<FamilyCard>('/family-info', { method: 'POST', json: data }),
    update: (id: number, data: FamilyCardInput) => call<FamilyCard>(pathWith('/family-info/{id}', { id }), { method: 'PUT', json: data }),
    delete: (id: number) => call<undefined>(pathWith('/family-info/{id}', { id }), { method: 'DELETE' }),
  },
  tax: {
    /** The year's tax page: the summary, and for the year under way the gains not yet booked and the chances to save. */
    page: (memberId: number, fy: string, signal?: Signal) =>
      call<{ summary: TaxSummaryResponse; unrealised: UnrealisedResponse | null; harvest: HarvestResponse | null; harvest_message: string | null }>(
        pathWith('/tax/{member}/{fy}', { member: memberId, fy }), { signal }),
    /** Replaces what was typed for the year; an empty object clears it. */
    setOtherIncome: (fy: string, memberId: number, amounts: Partial<Record<IncomeKind, number>>) =>
      call<unknown>(pathWith('/tax/{member}/{fy}/income', { member: memberId, fy }), { method: 'PUT', json: { other_income: amounts } }),
    addPayment: (fy: string, memberId: number, data: TaxPaymentInput) =>
      call<TaxPayment>(pathWith('/tax/{member}/{fy}/payments', { member: memberId, fy }), { method: 'POST', json: data }),
    deletePayment: (id: number) => call<undefined>(pathWith('/tax/payments/{id}', { id }), { method: 'DELETE' }),
    /** This year's chances to book gains or losses; null when the year's page has none. */
    harvest: async (memberId: number, fy: string, signal?: Signal) => {
      const page = await call<{ harvest: HarvestResponse | null }>(pathWith('/tax/{member}/{fy}', { member: memberId, fy }), { signal })
      return page.harvest
    },
  },
  imports: {
    batches: (signal?: Signal) => call<ImportBatch[]>('/imports/batches', { signal }),
    undo: (batchId: number) => call<ImportBatch>(pathWith('/imports/batches/{id}/undo', { id: batchId }), { method: 'POST' }),
  },
  inbox: {
    /** Opens every waiting email and imports it on a copy first: far longer than other calls. */
    check: () => call<CheckResult>('/inbox/check', { method: 'POST', timeoutMs: 300_000 }),
    approve: (fileId: number, memberId?: number) =>
      call<InboxFile>(pathWith('/inbox/files/{id}', { id: fileId }), { method: 'POST', json: { action: 'approve', member_id: memberId ?? null } }),
    dismiss: (fileId: number) => call<InboxFile>(pathWith('/inbox/files/{id}', { id: fileId }), { method: 'POST', json: { action: 'dismiss' } }),
    remindLater: (memberId: number, kind: string) =>
      call<{ hidden_until: string }>('/inbox/missing/later', { method: 'POST', json: { member_id: memberId, kind } }),
    page: (status: string | undefined, signal?: Signal) => call<InboxPage>('/inbox', { query: { status }, signal }),
  },
}
