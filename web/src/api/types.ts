// The shapes of the API's answers, as the old app's types had them (the Rust API answers as the
// Python one did). Where the server describes a shape itself (schema.d.ts, generated from its
// OpenAPI document by `npm run api:types`), the type comes from there.
import type { components } from '@/api/schema'

/** A shape the server describes, by its name there. */
export type Schema<K extends keyof components['schemas']> = components['schemas'][K]

/** GET /api/members */
export type Member = Schema<'MemberView'>

/** GET /api/meta */
export type Meta = Schema<'Meta'>

/** GET /api/benchmark: the holdings beside a Nifty 50 index fund, or why not. */
export type Benchmark = Schema<'BenchmarkView'>

/** GET /api/loans: an open loan on the Family page, today. */
export type Loan = Schema<'LoanView'>

/** GET /api/retirement: the plan's starting money, its assumptions and what it comes to. */
export type Retirement = Schema<'RetirementView'>

export type AssetType =
  | 'STOCK_IN' | 'STOCK_US' | 'MF' | 'FD' | 'RD'
  | 'PPF' | 'EPF' | 'NPS' | 'GOLD' | 'SGB' | 'REAL_ESTATE' | 'RSU'

export type AssetClass = 'EQUITY' | 'DEBT' | 'GOLD' | 'REAL_ESTATE' | 'MIXED'

export type TransactionType =
  | 'BUY' | 'SELL' | 'SIP' | 'REDEMPTION' | 'DIVIDEND' | 'INTEREST'
  | 'CONTRIBUTION' | 'WITHDRAWAL' | 'SWITCH_IN' | 'SWITCH_OUT'
  | 'BONUS' | 'SPLIT' | 'VEST' | 'TRANSFER' | 'BILLING'

export interface GoalRef {
  id: number
  name: string
}

export interface Asset {
  id: number
  member_id: number | null
  name: string
  identifier: string | null
  asset_type: AssetType
  asset_class: AssetClass
  currency: string
  is_active: boolean
  scheme_category: string | null
  notes: string | null
  created_at: string
  goals: GoalRef[]
}

export interface Transaction {
  id: number
  txn_id: string
  asset_id: number
  type: TransactionType
  date: string
  units: number | null
  price_per_unit: number | null
  forex_rate: number | null
  amount_inr: number   // INR decimal
  charges_inr: number  // INR decimal
  lot_id: string | null
  notes: string | null
  created_at: string
}

export interface Valuation {
  id: number
  asset_id: number
  date: string
  value_inr: number  // INR decimal
  source: string
  notes: string | null
}

export interface FDDetail {
  id: number
  asset_id: number
  bank: string
  fd_type: 'FD' | 'RD'
  principal_amount: number  // INR decimal
  interest_rate_pct: number
  compounding: 'MONTHLY' | 'QUARTERLY' | 'HALF_YEARLY' | 'YEARLY'
  start_date: string
  maturity_date: string
  maturity_amount: number | null
  is_matured: boolean
  tds_applicable: boolean
  notes: string | null
}

export interface GoalAllocationWithAsset {
  id: number
  goal_id: number
  asset_id: number
  asset_name: string
  asset_type: AssetType
  allocation_pct: number
  current_value_inr: number | null
  value_toward_goal: number | null
}

export type GoalStatus = 'REACHED' | 'ON_TRACK' | 'BEHIND'

export interface GoalProjection {
  projected_inr: number                 // on the target date
  status: GoalStatus
  extra_monthly_inr: number | null      // what closes the gap when behind
}

export interface GoalInput {
  name: string
  target_amount_inr: number
  target_date: string
  monthly_contribution_inr: number
  assumed_return_pct: number
}

/** How much of one holding counts towards each goal: goal ID -> percent, together 100 or nothing. */
export interface HoldingShares {
  asset_id: number
  shares: Record<number, number>
}

export interface Goal {
  id: number
  name: string
  target_amount_inr: number  // INR decimal
  target_date: string
  notes: string | null
  created_at: string
  current_value_inr: number
  remaining_inr: number
  progress_pct: number
  monthly_contribution_inr: number
  assumed_return_pct: number
  projection: GoalProjection
  allocations: GoalAllocationWithAsset[]
}

export interface GoalAllocation {
  id: number
  goal_id: number
  asset_id: number
  allocation_pct: number
}

export interface ReturnResult {
  asset_id: number
  asset_type: string
  xirr: number | null
  cagr: number | null
  absolute_return: number | null  // current P&L (unrealised only)
  alltime_pnl?: number | null     // unrealised + realised + dividends − fees; null when not computable
  total_invested: number | null
  current_value: number | null
  message: string | null
  maturity_amount: number | null
  accrued_value_today: number | null
  days_to_maturity: number | null
  // Currently held units and average cost (market-based assets only)
  total_units?: number | null
  avg_price?: number | null
  current_price?: number | null
  // Lot-based gain breakdown (null for non-lot assets or SGB)
  st_unrealised_gain?: number | null
  lt_unrealised_gain?: number | null
  st_realised_gain?: number | null
  lt_realised_gain?: number | null
  // FD/RD tax fields
  taxable_interest?: number | null
  potential_tax_30pct?: number | null
  // EPF: paid into the pension scheme (EPS), in none of the figures above
  pension_contributed?: number | null
  // Price cache metadata
  price_is_stale?: boolean | null
  price_fetched_at?: string | null
}

export interface PortfolioSnapshot {
  date: string
  total_value_inr: number
  net_put_in_inr: number | null   // money put in less what came back; null while older holdings were still being entered
}

export interface BulkReturnResponse {
  returns: ReturnResult[]
}

export interface OverviewReturns {
  total_invested: number
  total_current_value: number
  current_pnl?: number | null     // unrealised, open holdings
  alltime_pnl?: number | null     // unrealised + realised + dividends − fees, closed holdings included
  absolute_return: number
  xirr: number | null
  st_unrealised_gain?: number | null
  lt_unrealised_gain?: number | null
  st_realised_gain?: number | null
  lt_realised_gain?: number | null
  total_taxable_interest?: number | null
  total_potential_tax?: number | null
}

export interface AssetTypeBreakdownEntry {
  asset_type: AssetType
  total_invested: number
  total_current_value: number
  xirr: number | null
  current_pnl: number | null
  alltime_pnl: number | null
}

export interface BreakdownResponse {
  breakdown: AssetTypeBreakdownEntry[]
}

export interface LotEntry {
  lot_id: string
  buy_date: string
  units_remaining: number
  buy_price_per_unit: number
  buy_amount_inr: number
  current_value: number | null
  unrealised_gain: number | null
  holding_days: number
  is_short_term: boolean
}

export interface MatchedSell {
  lot_id: string
  sell_date: string
  buy_date: string
  units_sold: number
  units_remaining: number
  buy_price_per_unit: number
  sell_price_per_unit: number
  realised_gain_inr: number
}

export interface PaginatedItems<T> {
  items: T[]
  total: number
  page: number
  page_size: number
  total_pages: number
}

export interface LotsResponse {
  open_lots: PaginatedItems<LotEntry>
  matched_sells: PaginatedItems<MatchedSell>
}

export interface PaginatedTransactions {
  items: Transaction[]
  total: number
  page: number
  page_size: number
  total_pages: number
}

export interface AllocationEntry {
  asset_class: string
  value_inr: number
  pct_of_total: number
}

export interface ClassAgainstTarget {
  asset_class: AssetClass
  value_inr: number
  pct: number                     // of everything held
  target_pct: number | null
  drift_pts: number | null
  outside_range: boolean
  move_inr: number | null         // into (negative: out of) the class to reach its target
  new_money_inr: number | null    // or added: to the class when below, to the others when above
}

export interface AllocationPlan {
  targets_apply: boolean          // false when some members are left out
  band: number
  classes: ClassAgainstTarget[]
}

export type AllocationTargets = Partial<Record<AssetClass, number>>

export interface AllocationResponse {
  total_value: number
  allocations: AllocationEntry[]
  plan: AllocationPlan
}

/** Invested, value and current P&L are what is held; all-time P&L and XIRR count closed holdings too. */
export interface HoldingTotals {
  invested: number
  current_value: number
  current_pnl: number
  alltime_pnl: number | null
  xirr: number | null
  open_count: number
  closed_count: number
  closed: { put_in: number; cashed_out: number; alltime_pnl: number | null; xirr: number | null }
}

export interface HoldingGroup extends HoldingTotals { key: string }

export interface HoldingRow {
  asset_id: number
  name: string
  asset_type: AssetType
  asset_class: AssetClass
  member_id: number | null
  is_active: boolean
  scheme_category: string | null
  invested: number | null         // these three are null once closed
  current_value: number | null
  current_pnl: number | null
  put_in: number | null           // over the whole life; null when the history cannot support a figure
  cashed_out: number | null
  alltime_pnl: number | null
  xirr: number | null
  message: string | null
  price_is_stale: boolean | null
  closed_on: string | null
  opened_on: string | null
  matures_on: string | null
  maturity_amount: number | null
  days_to_maturity: number | null
  valued_on: string | null
}

export type HoldingGrouping = 'asset_type' | 'asset_class' | 'member'

export interface HoldingsResponse {
  holdings: HoldingRow[]
  groups: Record<HoldingGrouping, HoldingGroup[]>
  total: HoldingTotals
}

export interface GainerEntry {
  asset_id: number
  name: string
  asset_type: AssetType
  total_invested: number | null
  current_value: number | null
  absolute_return_pct: number | null
  xirr: number | null
}

export interface GainersResponse {
  gainers: GainerEntry[]
  losers: GainerEntry[]
}

export type FamilyCardCategory =
  | 'IDENTITY' | 'EMPLOYER' | 'BANK' | 'CARD' | 'ACCOUNT' | 'MF_FOLIO' | 'INSURANCE' | 'LOAN' | 'PROPERTY'
  | 'VEHICLE' | 'UTILITY' | 'CONTACT' | 'DOCUMENT' | 'LINK' | 'OTHER'

export interface FamilyCardInput {
  category: FamilyCardCategory
  label: string
  member_id: number | null    // null: shared by the household
  fields: Record<string, string> | null
  notes: string | null
}

export interface FamilyCard extends FamilyCardInput { id: number }

/** A holding none of the member's cards mention, and the kind of card to add. */
export interface MissingFamilyCard {
  member_id: number | null
  category: FamilyCardCategory
  holding: string
}

// ── Tax types ──────────────────────────────────────────────────────────────

export type TaxRowKey = 'stcg_111a' | 'stcg_slab' | 'ltcg_112a' | 'ltcg_other_12_5' | 'interest' | 'dividends' | 'rent' | 'other'

/** One kind of income; the tax includes surcharge and cess. */
export interface TaxRow {
  key: TaxRowKey
  rate_pct: number
  is_slab: boolean
  amount_inr: number
  taxable_inr: number
  tax_inr: number
  holdings: { asset_id: number; asset_name: string; asset_type: AssetType; amount_inr: number }[]
}

export type PaymentKind = 'TDS' | 'TCS' | 'ADVANCE' | 'SELF_ASSESSMENT'

export interface TaxPayment {
  id: number
  kind: PaymentKind
  description: string | null
  paid_on: string | null
  reference: string | null
  amount_inr: number
}

export type TaxPaymentInput = Omit<TaxPayment, 'id'>

export interface TaxEstimate {
  rows: TaxRow[]
  rebate_inr: number              // negative: this income costs the salary its rebate
  exemption_used_inr: number
  total_tax_inr: number
  payments: TaxPayment[]
  paid_inr: number
  still_to_pay_inr: number        // negative: more was paid than is due
  advance_tax_applies: boolean    // Rs 10,000 or more is due after TDS
  next_advance_tax_date: string | null
}

export type IncomeKind = 'SALARY' | 'RENT' | 'OTHER'

export interface IncomeLine {
  kind: IncomeKind | 'UNSPLIT'    // UNSPLIT: what a typed total holds besides the holdings
  amount_inr: number
  taxable_inr: number
  source: 'TYPED' | 'FORM16'
  fy: string                      // the year it was given for; an earlier one stands in
}

export interface OtherIncome {
  lines: IncomeLine[]
  entered: Partial<Record<IncomeKind, number>> | null   // typed for this very year
}

export interface TaxSummaryResponse {
  estimate: TaxEstimate
  total_income_inr: number
  tracked_income_inr: number
  other_income: OtherIncome
  fy: string
}

export interface UnrealisedLot {
  asset_id: number
  asset_name: string
  asset_type: AssetType
  asset_class: AssetClass
  lot_id: string
  buy_date: string
  units_remaining: number
  buy_price_per_unit: number
  buy_amount_inr: number
  current_value: number | null
  unrealised_gain: number | null
  holding_days: number
  is_short_term: boolean
  near_ltcg_threshold: boolean
}

export interface UnrealisedTotals {
  total_st_unrealised: number
  total_lt_unrealised: number
  total_unrealised: number
  near_threshold_count: number
}

export interface UnrealisedResponse {
  lots: UnrealisedLot[]
  totals: UnrealisedTotals
}

interface HarvestRow {
  asset_id: number
  asset_name: string
  asset_type: AssetType
  asset_class: AssetClass
  units_to_sell: number
  sale_value: number
  tax_saved: number
}

export interface LossOpportunity extends HarvestRow {
  unrealised_loss: number
  st_loss: number
  lt_loss: number
}

export interface ProfitOpportunity extends HarvestRow {
  gain: number
}

export interface HarvestResponse {
  fy: string
  opportunities: LossOpportunity[]
  loss_totals: { loss: number; tax_saved: number }
  profit: {
    exemption_limit: number
    exemption_used: number
    exemption_remaining: number
    opportunities: ProfitOpportunity[]   // alternatives: each alone fits in exemption_remaining
  }
}

// ── ITR preparation ───────────────────────────────────────────────────────────

export interface ItrReturnSummary {
  id: number
  member_id: number
  fy_label: string
  ay_label: string
  revision: number           // above 0: a copy that revises a filed return
  form_type: string          // "ITR1" | "ITR2"
  status: string             // "draft" | "generated"
  schema_version: string | null
  generated_at: string | null
  created_at: string
  updated_at: string
}

/** One employer's Form 16 as parsed (or hand-entered). */
export interface Form16SummaryInput {
  employer_name?: string
  employer_tan?: string
  period_from?: string | null
  period_to?: string | null
  gross_salary?: number
  basic_salary?: number | null     // with dearness allowance; no document has it
  exemptions_10?: number
  exemptions_10_new_regime?: number | null    // the part still exempt under s.115BAC
  employer_address?: string
  employer_city?: string
  employer_state_code?: string
  employer_pin?: number | null
  standard_deduction?: number
  professional_tax?: number
  total_taxable_income?: number
  tds?: number
  chapter_via?: Record<string, number>
  source?: '' | 'prefill'          // made from the pre-filled file; a Form 16 takes its place
}

export interface OtherIncomeInput {
  savings_interest?: number
  other_interest?: number
  dividends?: number
  interest_on_it_refund?: number
  term_deposit_interest_override?: number | null
  dividend_quarters?: Record<string, number>
}

export interface PaymentInput {
  reference?: string
  amount?: number
}

export interface HealthInsuranceInput {
  self_premium?: number
  self_insurer?: string
  self_policy?: string
  self_checkup?: number
  parents_premium?: number
  parents_insurer?: string
  parents_policy?: string
  parents_checkup?: number
  parents_senior?: boolean
}

export interface DeductionsInput {
  section_80c?: PaymentInput[]
  health?: HealthInsuranceInput
  other?: Record<string, number>      // schema section name -> amount
}

export interface PropertyInput {
  description?: string
  line1?: string
  area?: string
  city?: string
  state_code?: string
  pin?: number | null
  amount?: number
}

/** Schedule AL, at cost on 31 March. */
export interface AssetsLiabilitiesInput {
  immovable?: PropertyInput[]
  deposits?: number
  savings?: number | null       // typed each year
  shares?: number
  insurance?: number
  loans_given?: number
  cash?: number
  jewellery?: number
  art?: number
  vehicles?: number
  liabilities?: number
  typed?: string[]              // changed by hand: what was found does not replace them
  confirmed_fy?: string
}

/** What the tracker and the Family page know of it, with where each figure comes from. */
export interface FoundAssets extends AssetsLiabilitiesInput {
  sources?: Record<string, string[]>
}

/** What a return still lacks. Advice only. */
export interface ItrReadiness {
  ready: boolean
  missing: string[]
  suggestions: string[]
  sold: string[]
}

export interface ItrAddressInput {
  line1?: string
  building?: string
  road?: string
  line2?: string
  city?: string
  state_code?: string
  pin?: number | null
  mobile?: string | null
  email?: string | null
}

export interface BankAccountInput {
  bank_name?: string
  account_number?: string
  ifsc?: string
  account_type?: string
  is_refund_account?: boolean | string
}

export interface ItrFiledImport extends ItrReturnSummary {
  warnings: string[]
}

export interface TdsCreditInput {
  deductor_name?: string
  tan?: string
  section?: string
  gross_amount?: number
  tds?: number
}

export interface TcsCreditInput {
  collector_name?: string
  tan?: string
  amount?: number
}

export interface ChallanInput {
  bsr_code?: string
  date?: string
  serial?: string
  amount?: number
}

/** A foreign holding the portfolio found for Schedule FA. */
export interface ForeignHolding {
  asset_id: number
  name: string
  identifier: string
  units_opening: number
  units_closing: number
  first_acquired: string
  initial_inr: number
  gross_proceeds_inr: number
}

export interface ForeignAssetOverride {
  asset?: string            // portfolio asset this row describes
  country: string
  entity: string
  address?: string
  zip_code?: string
  currency?: string
  fx_rate?: number | null
  initial?: number
  peak?: number
  closing?: number
  gross_paid?: number
  gross_proceeds?: number
  lot?: string              // the vesting or purchase this row is, when the app made a row for each
  acquire_date?: string
  derived?: string[]        // cells the app filled; typing in one makes it yours
}

/** A foreign account shares are held in (Schedule FA, Table A2). */
export interface ForeignAccountInput {
  institution?: string
  address?: string
  zip_code?: string
  country?: string
  account_number?: string
  status?: 'OWNER' | 'BENEFICIAL_OWNER' | 'BENIFICIARY'   // as the department spells it
  opened?: string
  peak?: number
  closing?: number
  gross_paid?: number
  nature?: string
  derived?: string[]
}

export interface ForeignInput {
  country?: string
  tin?: string
  dividends?: number
  tax_paid_abroad?: number
  relief_section?: '90' | '90A' | '91'
  fa_asset_overrides?: ForeignAssetOverride[]
}

/** What the department's pre-filled file reported. */
export interface PrefillInput {
  deductions?: Record<string, number>
  [key: string]: unknown
}

export interface FilingInput {
  kind?: 'original' | 'late' | 'revised'
  receipt_no?: string
  filed_on?: string
}

/** One figure of the return beside the department's. */
export interface ItrComparisonRow {
  key: string
  label: string
  ours: number
  theirs: number
  used: number
  difference: number
  open: boolean            // they differ and nothing was decided
  reason: string
  can_type: boolean
  can_take: boolean
  note: string
}

export interface ItrDecision { use: 'ours' | 'theirs' | 'typed'; amount?: number; reason?: string }

export interface ItrInput {
  member_id: number
  fy_label: string
  ay_label: string
  regime?: 'new' | 'old'
  residential_status?: 'RES' | 'NRI' | 'NOR'
  residence_condition?: string     // the form's own code; empty = the usual one
  company_director?: boolean
  unlisted_shares?: boolean
  pan?: string
  name?: string
  dob?: string | null
  first_name?: string
  middle_name?: string
  last_name?: string
  aadhaar?: string
  address?: ItrAddressInput
  bank_accounts?: BankAccountInput[]
  salary?: Form16SummaryInput[]
  other_income?: OtherIncomeInput
  foreign?: ForeignInput
  foreign_accounts?: ForeignAccountInput[]
  tds_credits?: TdsCreditInput[]
  tcs_credits?: TcsCreditInput[]
  challans?: ChallanInput[]
  prefill?: PrefillInput | null
  filing?: FilingInput
  deductions?: DeductionsInput
  assets_liabilities?: AssetsLiabilitiesInput | null
  verification?: Record<string, unknown>
}

export interface ItrReturnDetail extends ItrReturnSummary {
  input: ItrInput
  /** Why `input` is null: the stored return cannot be read. */
  input_message?: string | null
  draft?: ItrDraft | null
}

/** A return as GET /api/itr/returns/{id} answers it: `input` is null when it cannot be read. */
export type ItrReturnPage = Omit<ItrReturnDetail, 'input'> & { input: ItrInput | null }

export interface ItrRegimeTax {
  regime: string
  normal_income: number
  total_tax_inr: number
  chapter_via_inr: number
  [key: string]: number | string
}

export interface ItrRegimeComparison {
  new: ItrRegimeTax
  old: ItrRegimeTax
  better: 'new' | 'old'
  saving_inr: number
}

export interface ItrDraft {
  member_id: number
  fy_label: string
  ay_label: string
  form: string               // "ITR1" | "ITR2"
  form_reasons: string[]
  salary_taxable: number
  buckets: Record<string, number>
  gross: Record<string, number>
  tax: Record<string, number | string>
  schedule_112a: Record<string, unknown>
  setoff: Record<string, number>
  carryforward: Record<string, unknown>
  cyl: Record<string, number>
  foreign_assets: unknown[]
  foreign_income: unknown[]
  foreign_holdings: ForeignHolding[]
  blockers: string[]         // subset of warnings; generation is refused until resolved
  regime_comparison: ItrRegimeComparison
  comparison: ItrComparisonRow[]
  dividend_periods: Record<string, number>
  portfolio_assets: FoundAssets
  needs_assets_liabilities: boolean
  warnings: string[]
}

export interface ItrValidationIssue {
  path: string
  message: string
  rule: string
}

export interface ItrValidation {
  ok: boolean
  form: string
  schema_version: string
  issues: ItrValidationIssue[]
}

export interface ItrForm16Upload {
  input: ItrInput
  warnings: string[]
}

// ── Statements inbox ────────────────────────────────────────────────────────

export type InboxFileStatus = 'saved' | 'matched' | 'waiting' | 'duplicate' | 'dismissed'

export interface InboxFile {
  id: number | null
  filename: string
  sender: string
  subject: string
  received_at: string | null
  kind: string | null
  member_id: number | null
  status: InboxFileStatus
  reasons: string[]
  added: number
  matched: number
  batch_id: number | null
}

export interface CheckResult {
  dry_run: boolean
  files: InboxFile[]
  ignored: number
  /** Why emails were ignored, and which; both left out when none was. */
  ignored_by?: { reason: string; count: number }[]
  ignored_emails?: IgnoredEmail[]
}

/** Whether Dhanboard starts at each login on the computer it runs on. */
export interface AtLogin {
  available: boolean
  on: boolean
  /** Why it cannot be changed, or what to know. */
  note: string | null
}

/** The last summary email tried since the server started. */
export interface SummaryEmail {
  at: string
  outcome: 'no_address' | { sent_to: string } | { not_sent: string }
}

/** An email a check did not use. Known only from the check's answer: it is not stored. */
export interface IgnoredEmail {
  reason: string
  domain: string
  subject: string
  received_at: string | null
  may_have_file: boolean
  /** It reads like a statement; only then is the sender's full address given. */
  likely_statement: boolean
  sender?: string
}

/** What a refresh of every price did. */
export interface PricesRefreshed {
  refreshed: number
  skipped?: number
  failed: number
}

export interface JobStatus {
  last_ok: string | null
  last_error: string | null
}

export interface ScheduleStatus {
  enabled: boolean
  prices: JobStatus
  statements: JobStatus & { next: string }
  backup: JobStatus
}

export interface MissingStatement {
  member_id: number
  kind: string
  last_received: string
}

export interface ImportBatch {
  id: number
  source: string
  filename: string | null
  member_id: number | null
  period_start: string | null
  period_end: string | null
  inserted: number
  skipped: number
  pruned: number
  changes: number
  created_at: string
  undone_at: string | null
}

/** What no statement brings, so it is typed in. */
export type TypedKind = 'REAL_ESTATE' | 'GOLD'

/** A purchase or sale typed in; the server gives the amount its sign. */
export interface NewEntry { type: TransactionType; date: string; amount_inr: number; units?: number; price_per_unit?: number }

/** POST /api/assets: the holding, its first purchase and its value, saved together. */
export interface NewTypedAsset {
  name: string
  member_id: number
  asset_type: TypedKind
  asset_class: TypedKind
  identifier?: string
  first_txn: NewEntry
  valuation?: { date: string; value_inr: number }
}

export type OwnedKind = 'MF' | 'STOCK_IN' | 'NPS' | 'EPF' | 'PPF' | 'FD' | 'STOCK_US'
export interface Owned { member_id: number; kind: OwnedKind }

/** GET /api/setup: what the household ticked in the first-time setup, and what is not in yet. */
export interface SetupState {
  owned: Owned[]
  missing: Owned[]
  accepted: boolean
  /** Something is known to be missing, so gains and tax may be wrong. */
  incomplete: boolean
  /** Whether to say so on every screen. */
  banner: boolean
}

/** PUT /api/setup: anything left out stays. */
export interface SetupChange { tick?: Owned & { on: boolean }; skipped?: boolean; accepted?: boolean }

/** GET /api/backup: where copies of the database go. `places` is left out when the server's settings name the folder. */
export interface BackupStatus {
  place: string
  configured: boolean
  signed_in: boolean
  message: string | null
  folder: string
  account: string | null
  /** The file everything is kept in. */
  database?: string
  places?: { key: string; name: string; folder: string }[]
  chosen?: string
}

/** POST /api/corp-actions/fetch: what was added; the skipped ones were here already. */
export interface CorpActionsFetched { bonus_created: number; split_applied: number; dividend_created: number; dividend_updated: number }

/** POST /api/imports/files: what a chosen file is, and what it would add. */
export interface ChosenPreview {
  kind: string
  preview_id: string
  new_count: number
  duplicate_count: number
  transactions: { txn_id: string; asset_name: string; date: string; amount_inr: number; is_duplicate: boolean }[]
  warnings: string[]
  /** To be accepted before it is saved. */
  risks: string[]
  notes: string[]
}

/** POST /api/imports/{id}/commit */
export interface ImportCommitted {
  inserted: number
  skipped: number
  errors: string[]
}

/** The mailbox's settings: never a secret, only whether each one is saved. */
export interface MailboxSettings {
  address: string | null
  app_password_set: boolean
  cams_password_set: boolean
  members_with_birth_date: number[]
  member_addresses: Record<string, string[]>
}

/** PUT /api/inbox/settings: anything left out keeps its saved value. */
export interface MailboxSettingsInput {
  address?: string
  app_password?: string
  cams_password?: string
  birth_dates?: Record<string, string>
  member_addresses?: Record<string, string[]>
}

/** POST /api/inbox/test: whether the mailbox can be read, and how many emails wait. */
export interface ConnectionTest {
  ok: boolean
  reason: string | null
  unprocessed: number | null
}

/** GET /api/inbox: the settings (never a secret), the jobs, the files read, what has not come. */
export interface InboxPage {
  /** Null where the secret store cannot be read; settings_message says why. */
  settings: Record<string, unknown> | null
  settings_message: string | null
  status: ScheduleStatus
  files: InboxFile[]
  missing: MissingStatement[]
}

/** One event of GET /api/events: which part of the data changed. */
export interface Change {
  area: string
}

/** GET /api/portfolio: the overview screen's figures, read together. */
export interface PortfolioPage {
  overview: OverviewReturns
  breakdown: BreakdownResponse
  allocation: AllocationResponse
  gainers: GainersResponse
}

/** GET /api/assets/{id}: the holding with its deposit terms, values, returns and price. */
export interface AssetPage extends Asset {
  mfapi_scheme_code: string | null
  deposit: FDDetail | null
  valuations: Valuation[]
  /** Null when they cannot be worked out; returns_message says why. */
  returns: ReturnResult | null
  returns_message: string | null
  price: unknown
}
