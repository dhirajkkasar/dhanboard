// Names the screens give to the API's codes, and the app's tabs.
import type { AssetClass, AssetType, GoalStatus, IncomeKind, PaymentKind, TaxRowKey, TransactionType } from '@/api/types'

export const ASSET_TYPE_LABELS: Record<AssetType, string> = {
  STOCK_IN: 'Indian stocks',
  STOCK_US: 'US stocks',
  MF: 'Mutual funds',
  FD: 'Fixed deposit',
  RD: 'Recurring deposit',
  PPF: 'PPF',
  EPF: 'EPF',
  NPS: 'NPS',
  GOLD: 'Gold',
  SGB: 'Gold',   // taxed as a bond, shown as gold everywhere
  REAL_ESTATE: 'Real estate',
  RSU: 'RSU',
}

export const ASSET_CLASS_LABELS: Record<AssetClass, string> = {
  EQUITY: 'Equity', DEBT: 'Debt', GOLD: 'Gold', REAL_ESTATE: 'Real estate', MIXED: 'Mixed',
}

// The headings of the Holdings page. The API lists the types of one heading under its key.
export interface HoldingType { key: AssetType; types: AssetType[]; label: string }

export const HOLDING_TYPES: readonly HoldingType[] = [
  { key: 'MF', types: ['MF'], label: 'Mutual funds' },
  { key: 'STOCK_IN', types: ['STOCK_IN'], label: 'Indian stocks' },
  { key: 'STOCK_US', types: ['STOCK_US', 'RSU'], label: 'US stocks' },
  { key: 'NPS', types: ['NPS'], label: 'NPS' },
  { key: 'FD', types: ['FD', 'RD'], label: 'Deposits' },
  { key: 'EPF', types: ['EPF'], label: 'EPF' },
  { key: 'PPF', types: ['PPF'], label: 'PPF' },
  { key: 'GOLD', types: ['GOLD', 'SGB'], label: 'Gold' },
  { key: 'REAL_ESTATE', types: ['REAL_ESTATE'], label: 'Real estate' },
]

export const holdingTypeOf = (type: AssetType): HoldingType =>
  HOLDING_TYPES.find((t) => t.types.includes(type)) ?? { key: type, types: [type], label: ASSET_TYPE_LABELS[type] }

export const holdingsHref = (type?: AssetType) => (type ? `/holdings?type=${encodeURIComponent(holdingTypeOf(type).key)}` : '/holdings')
export const assetHref = (id: number) => `/assets/detail?id=${id}`

export interface NavTab { label: string; href: string; pages: readonly string[] }

// Main tabs, and the addresses that belong to each. Addresses never change: the ones of single asset types
// (/stocks, /deposits, …) open Holdings with that type.
export const NAV_TABS: readonly NavTab[] = [
  { label: 'Overview', href: '/', pages: [] },
  { label: 'Holdings', href: '/holdings', pages: ['/holdings', '/assets', '/mutual-funds', '/stocks', '/us-stocks', '/deposits',
    '/ppf', '/epf', '/nps', '/gold', '/real-estate'] },
  { label: 'Goals', href: '/goals', pages: ['/goals'] },
  { label: 'Tax', href: '/tax', pages: ['/tax', '/itr'] },
  { label: 'Family', href: '/personal-info', pages: ['/personal-info'] },
]

// Pages whose figures do not follow the member selection: their own one-PAN picker, or not per member
export const NO_MEMBER_FILTER = ['/tax', '/itr', '/goals', '/imports', '/assets']

// When something is worth mentioning under "Needs attention"
export const MATURING_WITHIN_DAYS = 30
export const VALUE_IS_OLD_AFTER_MONTHS = 6

// Growth a year assumed for a new goal, as the backend does
export const DEFAULT_GOAL_GROWTH_PCT = 12

export const GOAL_STATUS: Record<GoalStatus, { label: string; tone: string }> = {
  REACHED: { label: 'Reached', tone: 'text-gain' },
  ON_TRACK: { label: 'On track', tone: 'text-gain' },
  BEHIND: { label: 'Behind', tone: 'text-warn' },
}

export const TAX_ROW_LABELS: Record<TaxRowKey, string> = {
  ltcg_112a: 'Long-term gains, Indian shares and funds',
  ltcg_other_12_5: 'Long-term gains, other holdings',
  stcg_111a: 'Short-term gains, Indian shares and funds',
  stcg_slab: 'Gains taxed at your slab',
  interest: 'Interest',
  dividends: 'Dividends',
  rent: 'Rent',
  other: 'Other income',
}

export const INCOME_KIND_LABELS: Record<IncomeKind | 'UNSPLIT', string> = {
  SALARY: 'Salary', RENT: 'Rent', OTHER: 'Other income', UNSPLIT: 'Salary and other income',
}

export const PAYMENT_KIND_LABELS: Record<PaymentKind, string> = {
  TDS: 'Tax deducted (TDS)', TCS: 'Tax collected (TCS)', ADVANCE: 'Advance tax', SELF_ASSESSMENT: 'Self-assessment tax',
}

export const TRANSACTION_LABELS: Record<TransactionType, string> = {
  BUY: 'Bought', SELL: 'Sold', SIP: 'SIP', REDEMPTION: 'Redeemed', DIVIDEND: 'Dividend', INTEREST: 'Interest',
  CONTRIBUTION: 'Paid in', WITHDRAWAL: 'Withdrawn', SWITCH_IN: 'Switched in', SWITCH_OUT: 'Switched out', BONUS: 'Bonus units',
  SPLIT: 'Split', VEST: 'Vested', TRANSFER: 'Transferred out', BILLING: 'Fee',
}

// What each kind of statement or import is called on the Imports page
export const STATEMENT_LABELS: Record<string, string> = {
  cas: 'CAMS statement', cdsl: 'CDSL eCAS', mfcentral: 'MF Central CAS', mfu: 'MFU statement',
  nps: 'NPS statement', epf: 'EPF passbook', epf_pdf: 'EPF passbook', ppf: 'PPF statement', ppf_csv: 'PPF statement', zerodha: 'Zerodha trades', contract_note: 'Contract note',
  ibkr: 'IBKR trades', fidelity_open: 'Fidelity open lots', fidelity_closed: 'Fidelity closed lots',
  hdfc_fd: 'HDFC FD advice', icici_fd: 'ICICI FD advice', sbi_fd: 'SBI FD advice', paasa: 'Paasa weekly snapshot', paasa_order: 'Paasa order',
}

export const statementLabel = (kind: string | null): string => (kind ? STATEMENT_LABELS[kind] ?? kind : 'Unrecognised file')

// The addresses of single asset types, each opening Holdings with that type
export const TYPE_OF_PAGE: Record<string, AssetType> = {
  '/mutual-funds': 'MF', '/stocks': 'STOCK_IN', '/us-stocks': 'STOCK_US', '/deposits': 'FD', '/ppf': 'PPF', '/epf': 'EPF',
  '/nps': 'NPS', '/gold': 'GOLD', '/real-estate': 'REAL_ESTATE',
}

/** Members, as the old app's constants named them. */
export type { Member } from '@/api/types'
