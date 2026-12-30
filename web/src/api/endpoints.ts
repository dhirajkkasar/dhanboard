// Each call the screens make, by what it does. Paths are the Rust server's (see /docs).
import { ApiError, call, pathWith, send } from '@/api/client'
import type {
  AtLogin, BackupStatus, CorpActionsFetched, AllocationResponse, AllocationTargets, ChosenPreview, ImportCommitted, SetupChange, SetupState, NewEntry, NewTypedAsset, Transaction, Asset, AssetPage, ItrDecision, ItrDraft, ItrFiledImport, ItrForm16Upload, ItrInput, ItrReadiness, ItrReturnDetail, ItrReturnPage, ItrReturnSummary, ItrValidation, CheckResult, Retirement, ImportBatch, InboxFile, IncomeKind, TaxPayment, TaxPaymentInput, TaxSummaryResponse, UnrealisedResponse, FamilyCard, FamilyCardInput, GoalInput, GoalProjection, HoldingShares, MissingFamilyCard, MailboxSettings, MailboxSettingsInput, ConnectionTest, AssetType, LotsResponse, PaginatedTransactions, Valuation, Goal, HarvestResponse, HoldingsResponse, InboxPage, Loan, Member, Meta,
  Benchmark, PortfolioPage, PortfolioSnapshot, PricesRefreshed, SummaryEmail,
} from '@/api/types'

type Signal = AbortSignal | undefined

/** A form with one file, as the API takes a statement or a return. */
const withFile = (file: File) => {
  const form = new FormData()
  form.append('file', file, file.name)
  return form
}

/** One of a return's papers: Form 16, a tax statement (26AS or AIS), or the prefill. */
const paper = (id: number, kind: 'form16' | 'tax-statement' | 'prefill', file: File) =>
  call<ItrForm16Upload>(pathWith('/itr/returns/{id}/documents', { id }), { method: 'POST', query: { kind }, form: withFile(file), timeoutMs: 120_000 })

/** Member IDs as the API reads them; none means everyone. */
const who = (memberIds?: readonly number[]) => (memberIds && memberIds.length > 0 ? memberIds : undefined)

export const api = {
  members: {
    list: (signal?: Signal) => call<Member[]>('/members', { signal }),
    create: (person: { name: string; pan: string }) => call<Member>('/members', { method: 'POST', json: person }),
  },
  meta: (signal?: Signal) => call<Meta>('/meta', { signal }),
  assets: {
    get: (id: number, signal?: Signal) => call<AssetPage>(pathWith('/assets/{id}', { id }), { signal }),
    /** Property or gold, typed in. With `confirm`, the risk of typing was shown and accepted; so for each below. */
    create: (what: NewTypedAsset, confirm: boolean) => call<AssetPage>('/assets', { method: 'POST', json: what, query: { confirm: confirm || undefined } }),
    /** With its entries, for one typed in by mistake. */
    delete: (id: number) => call<Asset>(pathWith('/assets/{id}', { id }), { method: 'DELETE', query: { delete: true, confirm: true } }),
    /** The entries of property or gold; each change closes the holding once all is sold, and opens it when some is left. */
    addEntry: (id: number, entry: NewEntry, confirm: boolean) =>
      call<Transaction>(pathWith('/assets/{id}/transactions', { id }), { method: 'POST', json: entry, query: { settle: true, confirm: confirm || undefined } }),
    changeEntry: (id: number, entryId: number, entry: NewEntry, confirm: boolean) =>
      call<Transaction>(pathWith('/assets/{id}/transactions/{entryId}', { id, entryId }), { method: 'PUT', json: entry, query: { settle: true, confirm: confirm || undefined } }),
    deleteEntry: (id: number, entryId: number) =>
      call<undefined>(pathWith('/assets/{id}/transactions/{entryId}', { id, entryId }), { method: 'DELETE', query: { settle: true, confirm: true } }),
    transactions: (id: number, page: number, pageSize: number, signal?: Signal) =>
      call<PaginatedTransactions>(pathWith('/assets/{id}/transactions', { id }), { query: { page, page_size: pageSize }, signal }),
    /** Open lots and the sales matched to them, each a page. */
    lots: (id: number, openPage: number, matchedPage: number, pageSize: number, signal?: Signal) =>
      call<LotsResponse>(pathWith('/assets/{id}/lots', { id }), { query: { open_page: openPage, matched_page: matchedPage, page_size: pageSize }, signal }),
  },
  valuations: {
    delete: (assetId: number, id: number) =>
      call<undefined>(pathWith('/assets/{assetId}/valuations/{id}', { assetId, id }), { method: 'DELETE', query: { confirm: true } }),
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
    /** A retirement plan from everyone's open holdings; an assumption left out takes the default. */
    retirement: (asked: Record<string, number | undefined>, signal?: Signal) =>
      call<Retirement>('/retirement', { query: asked, signal }),
    saveTargets: (targets: AllocationTargets, band: number) =>
      call<AllocationResponse>('/portfolio/targets', { method: 'PUT', json: { targets, band } }),
    /** The same money in a Nifty 50 index fund: the members' holdings, or one holding. Reads the fund's prices from the web. */
    benchmark: (memberIds: readonly number[] | undefined, assetId: number | undefined, signal?: Signal) =>
      call<Benchmark>('/benchmark', { query: { member_ids: assetId === undefined ? who(memberIds) : undefined, asset_id: assetId }, signal, timeoutMs: 60_000 }),
  },
  prices: {
    /** Looks up every price, funds one by one: far longer than other calls when a site is slow. */
    refresh: () => call<PricesRefreshed>('/prices/refresh', { method: 'POST', timeoutMs: 360_000 }),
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
    /** The open loans: about what is owed today, and when the EMI pays each off. */
    loans: (signal?: Signal) => call<{ loans: Loan[] }>('/loans', { signal }),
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
  itr: {
    list: (memberId: number, signal?: Signal) => call<{ returns: ItrReturnSummary[] }>('/itr/returns', { query: { member_id: memberId }, signal }),
    prepare: (memberId: number, fy: string) => call<ItrReturnSummary>('/itr/returns', { method: 'POST', json: { member_id: memberId, fy } }),
    get: (id: number, signal?: Signal) => call<ItrReturnPage>(pathWith('/itr/returns/{id}', { id }), { signal }),
    /** The return, which must be readable: refused with the server's reason when it is not. */
    getReadable: async (id: number, signal?: Signal): Promise<ItrReturnDetail> => {
      const page = await call<ItrReturnPage>(pathWith('/itr/returns/{id}', { id }), { signal })
      if (page.input === null) throw new ApiError(page.input_message ?? 'This return cannot be read.', 422)
      return { ...page, input: page.input }
    },
    updateInput: (id: number, body: Partial<ItrInput>) =>
      call<ItrReturnDetail>(pathWith('/itr/returns/{id}/input', { id }), { method: 'PUT', json: body }),
    uploadForm16: (id: number, file: File) => paper(id, 'form16', file),
    uploadTaxStatement: (id: number, file: File) => paper(id, 'tax-statement', file),
    uploadPrefill: (id: number, file: File) => paper(id, 'prefill', file),
    settle: (id: number, key: string, body: ItrDecision) =>
      call<ItrReturnDetail>(pathWith('/itr/returns/{id}/differences/{key}', { id, key }), { method: 'POST', json: body }),
    revise: (id: number) => call<ItrReturnSummary>(pathWith('/itr/returns/{id}/revise', { id }), { method: 'POST' }),
    /** Asks price feeds for each foreign holding's values: slow. */
    fillForeignValues: (id: number) =>
      call<ItrForm16Upload>(pathWith('/itr/returns/{id}/foreign-values', { id }), { method: 'POST', timeoutMs: 180_000 }),
    importFiled: (memberId: number, file: File) =>
      call<ItrFiledImport>('/itr/returns', { method: 'POST', query: { member_id: memberId }, form: withFile(file), timeoutMs: 120_000 }),
    /** What is still missing; null when it cannot be worked out. */
    readiness: async (id: number, signal?: Signal) =>
      (await call<{ readiness: ItrReadiness | null }>(pathWith('/itr/returns/{id}', { id }), { query: { checks: true }, signal })).readiness,
    assemble: (id: number) => call<ItrDraft>(pathWith('/itr/returns/{id}/assemble', { id }), { method: 'POST', timeoutMs: 120_000 }),
    /** The check of the return's file against the official form; refused with the reason when it cannot be made. */
    validate: async (id: number) => {
      const page = await call<{ validation: ItrValidation | null; validation_message: string | null }>(pathWith('/itr/returns/{id}', { id }), { query: { checks: true }, timeoutMs: 120_000 })
      if (!page.validation) throw new ApiError(page.validation_message ?? 'The return could not be checked.', 422)
      return page.validation
    },
    /** Undecided differences from the department's figures are a CONFIRMATION_NEEDED error until `confirm` is sent. */
    generate: (id: number, confirm = false) =>
      call<ItrReturnSummary>(pathWith('/itr/returns/{id}/generate', { id }), { method: 'POST', query: { confirm: confirm || undefined }, timeoutMs: 120_000 }),
  },
  /** A new made-up household, beside the real one. */
  startDemo: () => send('/demo', { method: 'POST' }),
  corpActions: {
    /** Asks the exchange about every share ever held: far longer than other calls. */
    fetch: () => call<CorpActionsFetched>('/corp-actions/fetch', { method: 'POST', timeoutMs: 360_000 }),
  },
  login: {
    status: (signal?: Signal) => call<AtLogin>('/start-at-login', { signal, timeoutMs: 60_000 }),
    /** From the next login. The computer's own tools can take several seconds. */
    set: (on: boolean) => call<AtLogin>('/start-at-login', { method: 'PUT', json: { on }, timeoutMs: 90_000 }),
  },
  backup: {
    status: (signal?: Signal) => call<BackupStatus>('/backup', { signal }),
    choose: (place: string) => call<BackupStatus>('/backup/place', { method: 'PUT', json: { place } }),
    now: () => call<{ folder: string; name: string }>('/backup', { method: 'POST', timeoutMs: 300_000 }),
    /** Google's address to sign in at, only from the computer the server runs on. */
    signIn: () => call<{ url: string }>('/backup/sign-in', { method: 'POST' }),
  },
  setup: {
    change: (what: SetupChange) => call<SetupState>('/setup', { method: 'PUT', json: what }),
  },
  imports: {
    /** What a statement file is and what it would add; nothing is saved. A password is used once. */
    read: (file: File, memberId: number, typed: { password?: string; share?: string } = {}) => {
      const form = withFile(file)
      if (typed.password) form.append('password', typed.password)
      if (typed.share) form.append('share', typed.share)
      return call<ChosenPreview>('/imports/files', { method: 'POST', query: { member_id: memberId }, form, timeoutMs: 120_000 })
    },
    commit: (previewId: string, acceptRisks: boolean) =>
      call<ImportCommitted>(pathWith('/imports/{id}/commit', { id: previewId }), { method: 'POST', query: { accept_risks: acceptRisks || undefined }, timeoutMs: 120_000 }),
    batches: (signal?: Signal) => call<ImportBatch[]>('/imports/batches', { signal }),
    undo: (batchId: number) => call<ImportBatch>(pathWith('/imports/batches/{id}/undo', { id: batchId }), { method: 'POST' }),
  },
  inbox: {
    /** Opens every waiting email and imports it on a copy first: far longer than other calls. */
    check: () => call<CheckResult>('/inbox/check', { method: 'POST', timeoutMs: 300_000 }),
    approve: (fileId: number, memberId?: number) =>
      call<InboxFile>(pathWith('/inbox/files/{id}', { id: fileId }), { method: 'POST', json: { action: 'approve', member_id: memberId ?? null } }),
    restore: (fileId: number) => call<InboxFile>(pathWith('/inbox/files/{id}', { id: fileId }), { method: 'POST', json: { action: 'restore' } }),
    dismiss: (fileId: number) => call<InboxFile>(pathWith('/inbox/files/{id}', { id: fileId }), { method: 'POST', json: { action: 'dismiss' } }),
    remindLater: (memberId: number, kind: string) =>
      call<{ hidden_until: string }>('/inbox/missing/later', { method: 'POST', json: { member_id: memberId, kind } }),
    page: (status: string | undefined, signal?: Signal) => call<InboxPage>('/inbox', { query: { status }, signal }),
    summaryEmail: (signal?: Signal) => call<SummaryEmail | null>('/inbox/summary-email', { signal }),
    /** Secrets go to the server's secret store, and only whether each is saved comes back. */
    saveSettings: (input: MailboxSettingsInput) => call<MailboxSettings>('/inbox/settings', { method: 'PUT', json: input }),
    /** Signs in to the mailbox: up to the mail server's own wait. */
    test: () => call<ConnectionTest>('/inbox/test', { method: 'POST', timeoutMs: 120_000 }),
  },
}
