import {
  AssetsLiabilitiesInput, FoundAssets,
  BankAccountInput, ChallanInput, ForeignAccountInput, ForeignAssetOverride, ItrDraft, ItrInput, PaymentInput, PropertyInput, TcsCreditInput, TdsCreditInput,
} from '@/api/types'

/** One box of a repeated record: a number unless `type` says otherwise, or a choice. */
export type Column<T> = { key: keyof T & string; text: string; type?: string; options?: [string, string][] }

/** What was typed as an amount: never negative, which no box of a return takes. */
export function num(value: string): number {
  const n = Number(value)
  return Number.isFinite(n) ? Math.max(0, n) : 0
}

// The official form's state codes.
export const STATES = [
  'Andaman and Nicobar Islands', 'Andhra Pradesh', 'Arunachal Pradesh', 'Assam', 'Bihar', 'Chandigarh',
  'Dadra and Nagar Haveli', 'Daman and Diu', 'Delhi', 'Goa', 'Gujarat', 'Haryana', 'Himachal Pradesh',
  'Jammu and Kashmir', 'Karnataka', 'Kerala', 'Lakshadweep', 'Madhya Pradesh', 'Maharashtra', 'Manipur',
  'Meghalaya', 'Mizoram', 'Nagaland', 'Odisha', 'Puducherry', 'Punjab', 'Rajasthan', 'Sikkim',
  'Tamil Nadu', 'Tripura', 'Uttar Pradesh', 'West Bengal', 'Chhattisgarh', 'Uttarakhand', 'Jharkhand',
  'Telangana', 'Ladakh',
]

export const STATE_OPTIONS: [string, string][] = [
  ['', 'Select'], ...STATES.map((s, i): [string, string] => [String(i + 1).padStart(2, '0'), s]),
]

export const BANK_COLUMNS: Column<BankAccountInput>[] = [
  { key: 'bank_name', text: 'Bank', type: 'text' },
  { key: 'account_number', text: 'Account number', type: 'password' },
  { key: 'ifsc', text: 'IFSC', type: 'text' },
  {
    key: 'account_type', text: 'Type', options: [
      ['SBA', 'Savings'], ['CA', 'Current'], ['NRO', 'NRO'], ['NRE', 'NRE'], ['OTH', 'Other'],
    ],
  },
  { key: 'is_refund_account', text: 'Refund here', options: [['false', 'No'], ['true', 'Yes']] },
]

export const TDS_COLUMNS: Column<TdsCreditInput>[] = [
  { key: 'deductor_name', text: 'Deductor', type: 'text' },
  { key: 'tan', text: 'TAN', type: 'text' },
  {
    key: 'section', text: 'Section', options: [
      ['194A', '194A: deposit interest'], ['194', '194: dividends'], ['194K', '194K: mutual funds'],
      ['193', '193: bonds'], ['192A', '192A: PF withdrawal'], ['194DA', '194DA: life insurance'],
    ],
  },
  { key: 'gross_amount', text: 'Amount paid to you' },
  { key: 'tds', text: 'Tax deducted' },
]
export const TCS_COLUMNS: Column<TcsCreditInput>[] = [
  { key: 'collector_name', text: 'Collector', type: 'text' },
  { key: 'tan', text: 'TAN', type: 'text' },
  { key: 'amount', text: 'Tax collected' },
]
export const CHALLAN_COLUMNS: Column<ChallanInput>[] = [
  { key: 'bsr_code', text: 'BSR code', type: 'text' },
  { key: 'date', text: 'Date paid', type: 'date' },
  { key: 'serial', text: 'Challan number', type: 'text' },
  { key: 'amount', text: 'Amount' },
]

export const PAYMENT_COLUMNS: Column<PaymentInput>[] = [
  { key: 'reference', text: 'Policy, account or receipt no.', type: 'text' },
  { key: 'amount', text: 'Amount paid' },
]

// Claims the form takes as one figure. The keys are the official schema's names.
export const OTHER_SECTIONS: [string, string][] = [
  ['Section80CCD1B', '80CCD(1B): own NPS, extra'],
  ['Section80CCDEmployer', "80CCD(2): employer's NPS"],
  ['Section80E', '80E: education loan interest'],
  ['Section80G', '80G: donations'],
  ['Section80GG', '80GG: rent without HRA'],
]

// Everything else counts only under the old regime.
export const IN_BOTH_REGIMES = new Set(['Section80CCDEmployer', 'AnyOthSec80CCH'])

export const PROPERTY_COLUMNS: Column<PropertyInput>[] = [
  { key: 'description', text: 'Property', type: 'text' },
  { key: 'line1', text: 'Flat or house', type: 'text' },
  { key: 'area', text: 'Area', type: 'text' },
  { key: 'city', text: 'City', type: 'text' },
  { key: 'state_code', text: 'State', options: STATE_OPTIONS },
  { key: 'pin', text: 'PIN code' },
  { key: 'amount', text: 'Cost' },
]

export const MOVABLE: ['deposits' | 'savings' | 'shares' | 'insurance' | 'loans_given' | 'cash' | 'jewellery' | 'art' | 'vehicles' | 'liabilities', string][] = [
  ['deposits', 'Fixed and recurring deposits'],
  ['savings', 'Savings balances, all accounts'],
  ['shares', 'Shares and funds'],
  ['insurance', 'Insurance: premiums paid, not the cover'],
  ['loans_given', 'Loans given'],
  ['cash', 'Cash in hand'],
  ['jewellery', 'Jewellery and bullion'],
  ['art', 'Art and collections'],
  ['vehicles', 'Vehicles'],
  ['liabilities', 'Loans owed on these'],
]

/** What Schedule AL shows: what was found, except in boxes changed by hand, until the list is confirmed for the year. */
export function assetsToShow(stored: AssetsLiabilitiesInput, found: FoundAssets, fy: string): AssetsLiabilitiesInput {
  if (stored.confirmed_fy === fy) return stored
  const kept = Object.fromEntries(Object.entries(found).filter(([key]) => key !== 'sources' && !stored.typed?.includes(key)))
  // An address already typed for the same property stays
  const immovable = (kept.immovable as PropertyInput[] | undefined)?.map((p) => ({ ...stored.immovable?.find((v) => v.description === p.description), ...p }))
  return { ...stored, ...kept, ...(immovable?.length ? { immovable } : { immovable: stored.immovable ?? [] }) }
}

// The form's advance-tax periods.
export const DIVIDEND_PERIODS: [string, string][] = [
  ['Upto15Of6', 'Up to 15 June'],
  ['Upto15Of9', '16 June to 15 September'],
  ['Up16Of9To15Of12', '16 September to 15 December'],
  ['Up16Of12To15Of3', '16 December to 15 March'],
  ['Up16Of3To31Of3', '16 to 31 March'],
]

/** One editable row per foreign holding: those already saved, plus any the portfolio found. */
export function foreignRows(form: ItrInput, draft: ItrDraft | null): ForeignAssetOverride[] {
  const saved = form.foreign?.fa_asset_overrides ?? []
  const known = new Set(
    saved.flatMap((r) => [r.asset, r.entity]).filter(Boolean).map((k) => k!.trim().toLowerCase()),
  )
  const found = (draft?.foreign_holdings ?? []).filter(
    (h) => ![h.name, h.identifier].some((k) => k && known.has(k.trim().toLowerCase())),
  )
  return [
    ...saved,
    ...found.map((h) => ({ asset: h.name, country: 'UNITED STATES OF AMERICA', entity: h.name })),
  ]
}

/** The rows of one company together: each vesting or purchase of it is a row of its own. */
export function byCompany(rows: ForeignAssetOverride[]): { row: ForeignAssetOverride; i: number }[][] {
  const groups = new Map<string, { row: ForeignAssetOverride; i: number }[]>()
  rows.forEach((row, i) => {
    const key = row.lot && row.asset ? row.asset : `row ${i}`
    groups.set(key, [...(groups.get(key) ?? []), { row, i }])
  })
  return [...groups.values()]
}

export const ACCOUNT_COLUMNS: Column<ForeignAccountInput>[] = [
  { key: 'institution', text: 'Broker or bank', type: 'text' },
  { key: 'account_number', text: 'Account number', type: 'password' },
  { key: 'address', text: 'Its address', type: 'text' },
  { key: 'zip_code', text: 'ZIP code', type: 'text' },
  { key: 'country', text: 'Country', type: 'text' },
  { key: 'opened', text: 'Opened on', type: 'date' },
  { key: 'status', text: 'You are its', options: [['OWNER', 'Owner'], ['BENEFICIAL_OWNER', 'Beneficial owner'], ['BENIFICIARY', 'Beneficiary']] },
  { key: 'peak', text: 'Highest value (INR)' },
  { key: 'closing', text: 'Value on 31 Dec (INR)' },
  { key: 'gross_paid', text: 'Paid or credited (INR)' },
  { key: 'nature', text: 'What was paid', options: [['', 'Not chosen'], ['N', 'Nothing'], ['D', 'Dividends'], ['S', 'Sale proceeds'], ['I', 'Interest'], ['O', 'Other income']] },
]

/** Accounts as edited: a figure typed over is the person's own from then on. */
export function ownFigures(before: ForeignAccountInput[], after: ForeignAccountInput[]): ForeignAccountInput[] {
  // A removed row moves the others: nothing was typed then.
  if (before.length !== after.length) return after
  return after.map((a, i) => ({
    ...a,
    derived: a.derived?.filter((k) => a[k as keyof ForeignAccountInput] === before[i][k as keyof ForeignAccountInput] && !(k === 'gross_paid' && a.nature !== before[i].nature)),
  }))
}

/** Everything already paid towards the year: by the employer, by banks and others, and by the member. */
export const taxPaid = (form: ItrInput) => {
  const sum = (amounts: (number | undefined)[]) => amounts.reduce<number>((total, n) => total + (n ?? 0), 0)
  const employer = sum((form.salary ?? []).map((s) => s.tds))
  const others = sum((form.tds_credits ?? []).map((t) => t.tds)) + sum((form.tcs_credits ?? []).map((t) => t.amount))
  const self = sum((form.challans ?? []).map((c) => c.amount))
  return { employer, others, self, total: employer + others + self }
}
