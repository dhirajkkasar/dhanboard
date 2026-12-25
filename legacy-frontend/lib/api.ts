import axios from 'axios'
import { AllocationTargets, Asset, AssetType, Transaction, Valuation, FDDetail, Goal, GoalInput, GoalProjection, HoldingShares, IncomeKind, HoldingsResponse, ReturnResult, OverviewReturns, LotsResponse, PaginatedTransactions, AllocationResponse, GainersResponse, FamilyCard, FamilyCardInput, MissingFamilyCard, TaxPayment, TaxPaymentInput, TaxSummaryResponse, HarvestResponse, PortfolioSnapshot, ItrReturnSummary, ItrReadiness, ItrReturnDetail, ItrDecision, ItrDraft, ItrInput, ItrValidation, ItrFiledImport, ItrForm16Upload, CheckResult, ImportBatch, InboxFile, InboxFileStatus, MissingStatement, ScheduleStatus } from '@/types'
import { Member } from '@/constants'

export class ApiError extends Error {
  status?: number
  code?: string
  data?: unknown
  constructor(message: string, opts?: { status?: number; code?: string; data?: unknown }) {
    super(message)
    this.name = 'ApiError'
    this.status = opts?.status
    this.code = opts?.code
    this.data = opts?.data
  }
}

const baseURL = process.env.NEXT_PUBLIC_API_URL || '/api'
if (!process.env.NEXT_PUBLIC_API_URL) {
  console.warn('[api] NEXT_PUBLIC_API_URL is not set — falling back to /api')
}

const client = axios.create({
  baseURL,
  timeout: 10000,
  headers: { 'Content-Type': 'application/json' },
})

// Optional API token: backend allows open access when API_TOKEN is empty,
// but send the header when a public token is configured.
if (process.env.NEXT_PUBLIC_API_TOKEN) {
  client.defaults.headers.common['X-API-Token'] = process.env.NEXT_PUBLIC_API_TOKEN
}

// Normalize errors
client.interceptors.response.use(
  (res) => res,
  (err) => {
    const message = err.response?.data?.error?.message || err.message || 'Request failed'
    return Promise.reject(
      new ApiError(message, {
        status: err.response?.status,
        code: err.response?.data?.error?.code ?? err.code,
        data: err.response?.data,
      })
    )
  }
)

const membersParam = (memberIds?: number[]) => (memberIds?.length ? { member_ids: memberIds.join(',') } : {})

export const api = {
  members: {
    list: (): Promise<Member[]> => client.get('/members').then((r) => r.data),
    create: (data: { pan: string; name: string }): Promise<Member> => client.post('/members', data).then((r) => r.data),
  },
  assets: {
    list: (params?: { type?: AssetType; active?: boolean; member_ids?: number[] }) => {
      const p: Record<string, string> = {}
      if (params?.type) p.type = params.type
      if (params?.active !== undefined) p.active = String(params.active)
      if (params?.member_ids?.length) p.member_ids = params.member_ids.join(',')
      return client.get<Asset[]>('/assets', { params: p }).then((r) => r.data)
    },
    get: (id: number) =>
      client.get<Asset>(`/assets/${id}`).then((r) => r.data),
    create: (data: Partial<Asset>) =>
      client.post<Asset>('/assets', data).then((r) => r.data),
    update: (id: number, data: Partial<Asset>) =>
      client.put<Asset>(`/assets/${id}`, data).then((r) => r.data),
    delete: (id: number) =>
      client.delete(`/assets/${id}`).then((r) => r.data),
  },
  transactions: {
    list: (assetId: number, page = 1, pageSize = 10) =>
      client.get<PaginatedTransactions>(`/assets/${assetId}/transactions`, {
        params: { page, page_size: pageSize },
      }).then((r) => r.data),
    create: (assetId: number, data: Partial<Transaction>) =>
      client.post<Transaction>(`/assets/${assetId}/transactions`, data).then((r) => r.data),
    delete: (assetId: number, txnId: number) =>
      client.delete(`/assets/${assetId}/transactions/${txnId}`).then((r) => r.data),
  },
  valuations: {
    list: (assetId: number) =>
      client.get<Valuation[]>(`/assets/${assetId}/valuations`).then((r) => r.data),
    /** Typed values carry a risk: without `confirm` the answer is a CONFIRMATION_NEEDED error that explains it. */
    create: (assetId: number, data: { date: string; value_inr: number }, confirm: boolean) =>
      client.post<Valuation>(`/assets/${assetId}/valuations`, data, { params: confirm ? { confirm: true } : {} }).then((r) => r.data),
  },
  fdDetail: {
    get: (assetId: number) =>
      client.get<FDDetail>(`/assets/${assetId}/fd-detail`).then((r) => r.data),
  },
  returns: {
    asset: (assetId: number) =>
      client.get<ReturnResult>(`/assets/${assetId}/returns`).then((r) => r.data),
    overview: (types?: AssetType[], memberIds?: number[]) => {
      const params: Record<string, string> = {}
      if (types?.length) params.types = types.join(',')
      if (memberIds?.length) params.member_ids = memberIds.join(',')
      return client.get<OverviewReturns>('/returns/overview', { params }).then((r) => r.data)
    },
    holdings: (types?: AssetType[], memberIds?: number[]) =>
      client.get<HoldingsResponse>('/returns/holdings', {
        params: { ...(types?.length ? { types: types.join(',') } : {}), ...membersParam(memberIds) },
      }).then((r) => r.data),
    lots: (assetId: number, openPage = 1, matchedPage = 1, pageSize = 10) =>
      client.get<LotsResponse>(`/assets/${assetId}/returns/lots`, {
        params: { open_page: openPage, matched_page: matchedPage, page_size: pageSize },
      }).then((r) => r.data),
    allocation: (memberIds?: number[]) =>
      client.get<AllocationResponse>('/overview/allocation', {
        params: memberIds?.length ? { member_ids: memberIds.join(',') } : {},
      }).then((r) => r.data),
    saveTargets: (targets: AllocationTargets, band: number) =>
      client.put<AllocationResponse>('/overview/allocation/targets', { targets, band }).then((r) => r.data),
    gainers: (n = 5, memberIds?: number[]) =>
      client.get<GainersResponse>('/overview/gainers', {
        params: memberIds?.length ? { n, member_ids: memberIds.join(',') } : { n },
      }).then((r) => r.data),
  },
  goals: {
    list: () => client.get<Goal[]>('/goals').then((r) => r.data),
    get: (id: number) => client.get<Goal>(`/goals/${id}`).then((r) => r.data),
    create: (data: GoalInput) => client.post<Goal>('/goals', data).then((r) => r.data),
    update: (id: number, data: Partial<GoalInput>) => client.put<Goal>(`/goals/${id}`, data).then((r) => r.data),
    delete: (id: number) => client.delete(`/goals/${id}`).then(() => undefined),
    /** Where the goal ends up with other numbers. Saves nothing. */
    tryProjection: (id: number, monthly: number, returnPct: number) =>
      client.get<GoalProjection>(`/goals/${id}/projection`, { params: { monthly, return_pct: returnPct } }).then((r) => r.data),
    shareOut: (holdings: HoldingShares[]) => client.put<Goal[]>('/goals/allocations', { holdings }).then((r) => r.data),
  },
  importantData: {
    list: () => client.get<FamilyCard[]>('/important-data').then((r) => r.data),
    gaps: () => client.get<MissingFamilyCard[]>('/important-data/gaps').then((r) => r.data),
    create: (data: FamilyCardInput) => client.post<FamilyCard>('/important-data', data).then((r) => r.data),
    update: (id: number, data: FamilyCardInput) => client.put<FamilyCard>(`/important-data/${id}`, data).then((r) => r.data),
    delete: (id: number) => client.delete(`/important-data/${id}`).then(() => undefined),
  },
  tax: {
    fiscalYears: () =>
      client.get<{ fiscal_years: string[] }>('/tax/fiscal-years').then((r) => r.data),
    summary: (fy: string, memberId: number) =>
      client.get<TaxSummaryResponse>('/tax/summary', { params: { fy, member_id: memberId } }).then((r) => r.data),
    /** Replaces what was typed for the year; an empty object clears it. */
    setOtherIncome: (fy: string, memberId: number, amounts: Partial<Record<IncomeKind, number>>) =>
      client.put('/tax/income', { fy, member_id: memberId, other_income: amounts }).then((r) => r.data),
    addPayment: (fy: string, memberId: number, data: TaxPaymentInput) =>
      client.post<TaxPayment>('/tax/payments', { fy, member_id: memberId, ...data }).then((r) => r.data),
    deletePayment: (id: number) => client.delete(`/tax/payments/${id}`).then(() => undefined),
    harvestOpportunities: (memberId: number) =>
      client.get<HarvestResponse>('/tax/harvest-opportunities', { params: { member_id: memberId } }).then((r) => r.data),
  },
  inbox: {
    status: () => client.get<ScheduleStatus>('/inbox/status').then((r) => r.data),
    files: (status?: InboxFileStatus) =>
      client.get<InboxFile[]>('/inbox/files', { params: status ? { status } : {} }).then((r) => r.data),
    missing: () => client.get<MissingStatement[]>('/inbox/missing').then((r) => r.data),
    remindLater: (memberId: number, kind: string) =>
      client.post<{ hidden_until: string }>('/inbox/missing/later', { member_id: memberId, kind }).then((r) => r.data),
    // opens every waiting email and imports it on a copy first, which takes far longer than other calls
    check: () => client.post<CheckResult>('/inbox/check', null, { timeout: 300000 }).then((r) => r.data),
    approve: (fileId: number, memberId?: number) =>
      client.post<InboxFile>(`/inbox/files/${fileId}/approve`, null, { params: memberId ? { member_id: memberId } : {} }).then((r) => r.data),
    dismiss: (fileId: number) => client.post<InboxFile>(`/inbox/files/${fileId}/dismiss`).then((r) => r.data),
  },
  importBatches: {
    list: () => client.get<ImportBatch[]>('/import/batches').then((r) => r.data),
    undo: (batchId: number) => client.post<ImportBatch>(`/import/batches/${batchId}/undo`).then((r) => r.data),
  },
  snapshots: {
    list: (from?: string, to?: string, memberIds?: number[]) =>
      client.get<PortfolioSnapshot[]>('/snapshots', {
        params: { from, to, ...(memberIds?.length ? { member_ids: memberIds.join(',') } : {}) },
      }).then((r) => r.data),
    take: () =>
      client.post<{ date: string; total_value_inr: number }>('/snapshots/take').then((r) => r.data),
  },
  itr: {
    fiscalYears: () =>
      client.get<{ fiscal_years: string[] }>('/itr/fiscal-years').then((r) => r.data),
    list: (memberId: number) =>
      client.get<{ returns: ItrReturnSummary[] }>('/itr/returns', {
        params: { member_id: memberId },
      }).then((r) => r.data),
    prepare: (memberId: number, fy: string) =>
      client.post<ItrReturnSummary>('/itr/returns', { member_id: memberId, fy }).then((r) => r.data),
    get: (id: number) =>
      client.get<ItrReturnDetail>(`/itr/returns/${id}`).then((r) => r.data),
    updateInput: (id: number, body: Partial<ItrInput>) =>
      client.put<ItrReturnDetail>(`/itr/returns/${id}/input`, body).then((r) => r.data),
    uploadForm16: (id: number, file: File) => {
      const form = new FormData()
      form.append('file', file)
      // The instance default is application/json, which would make axios serialise
      // the FormData; the browser sets the multipart boundary once it is cleared.
      return client.post<ItrForm16Upload>(`/itr/returns/${id}/form16`, form, {
        headers: { 'Content-Type': 'multipart/form-data' },
      }).then((r) => r.data)
    },
    uploadTaxStatement: (id: number, file: File) => {
      const form = new FormData()
      form.append('file', file)
      return client.post<ItrForm16Upload>(`/itr/returns/${id}/tax-statement`, form, {
        headers: { 'Content-Type': 'multipart/form-data' },
      }).then((r) => r.data)
    },
    uploadPrefill: (id: number, file: File) => {
      const form = new FormData()
      form.append('file', file)
      return client.post<ItrForm16Upload>(`/itr/returns/${id}/prefill`, form, {
        headers: { 'Content-Type': 'multipart/form-data' },
      }).then((r) => r.data)
    },
    settle: (id: number, key: string, body: ItrDecision) =>
      client.post<ItrReturnDetail>(`/itr/returns/${id}/differences/${key}`, body).then((r) => r.data),
    revise: (id: number) =>
      client.post<ItrReturnSummary>(`/itr/returns/${id}/revise`).then((r) => r.data),
    fillForeignValues: (id: number) =>
      client.post<ItrForm16Upload>(`/itr/returns/${id}/foreign-values`, null, { timeout: 180000 }).then((r) => r.data),
    importFiled: (memberId: number, file: File) => {
      const form = new FormData()
      form.append('file', file)
      return client.post<ItrFiledImport>('/itr/filed', form, {
        params: { member_id: memberId },
        headers: { 'Content-Type': 'multipart/form-data' },
      }).then((r) => r.data)
    },
    readiness: (id: number) =>
      client.get<ItrReadiness>(`/itr/returns/${id}/readiness`).then((r) => r.data),
    assemble: (id: number) =>
      client.post<ItrDraft>(`/itr/returns/${id}/assemble`).then((r) => r.data),
    validate: (id: number) =>
      client.get<ItrValidation>(`/itr/returns/${id}/validation`).then((r) => r.data),
    /** Undecided differences from the department's figures are a CONFIRMATION_NEEDED error until `confirm` is sent. */
    generate: (id: number, confirm = false) =>
      client.post<ItrReturnSummary>(`/itr/returns/${id}/generate`, null, { params: confirm ? { confirm: true } : {} }).then((r) => r.data),
  },
}

/** Absolute URL of an API path — used for links the browser fetches itself (downloads). */
export const apiUrl = (path: string): string => `${baseURL}${path}`
