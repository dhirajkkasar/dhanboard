// The shapes of the API's answers. Where the server describes a shape (schema.d.ts, generated
// from its OpenAPI document by `npm run api:types`) the type comes from there; the rest are
// written out by hand because the server describes them in words only.
import type { components } from '@/api/schema'

/** A shape the server describes, by its name there. */
export type Schema<K extends keyof components['schemas']> = components['schemas'][K]

export type AssetType =
  | 'STOCK_IN' | 'STOCK_US' | 'MF' | 'FD' | 'RD'
  | 'PPF' | 'EPF' | 'NPS' | 'GOLD' | 'SGB' | 'REAL_ESTATE' | 'RSU'

export type AssetClass = 'EQUITY' | 'DEBT' | 'GOLD' | 'REAL_ESTATE' | 'MIXED'

export type TransactionType =
  | 'BUY' | 'SELL' | 'SIP' | 'REDEMPTION' | 'DIVIDEND' | 'INTEREST'
  | 'CONTRIBUTION' | 'WITHDRAWAL' | 'SWITCH_IN' | 'SWITCH_OUT'
  | 'BONUS' | 'SPLIT' | 'VEST' | 'TRANSFER' | 'BILLING'

export type GoalStatus = 'REACHED' | 'ON_TRACK' | 'BEHIND'
export type TaxRowKey = 'stcg_111a' | 'stcg_slab' | 'ltcg_112a' | 'ltcg_other_12_5' | 'interest' | 'dividends' | 'rent' | 'other'
export type PaymentKind = 'TDS' | 'TCS' | 'ADVANCE' | 'SELF_ASSESSMENT'
export type IncomeKind = 'SALARY' | 'RENT' | 'OTHER'

/** GET /api/members */
export type Member = Schema<'MemberView'>

/** GET /api/meta */
export type Meta = Schema<'Meta'>

export type InboxFileStatus = 'waiting' | 'saved' | 'matched' | 'dismissed' | 'duplicate'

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

export interface JobStatus {
  last_ok: string | null
  last_error: string | null
}

export interface ScheduleStatus {
  enabled: boolean
  prices: JobStatus
  statements: JobStatus & { next: string }
  backup?: JobStatus
}

export interface MissingStatement {
  member_id: number
  kind: string
  last_received: string
}

/** GET /api/inbox: the settings (never a secret), the jobs, the files read, what has not come. */
export interface InboxPage {
  /** Null where the Keychain cannot be read; settings_message says why. */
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
