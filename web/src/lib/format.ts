export const formatINR = (amount: number): string =>
  new Intl.NumberFormat('en-IN', {
    style: 'currency',
    currency: 'INR',
    maximumFractionDigits: 0,
  }).format(Math.round(amount) || 0)       // no "-₹0"

export const formatINR2 = (amount: number): string =>
  new Intl.NumberFormat('en-IN', {
    style: 'currency',
    currency: 'INR',
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
  }).format(amount)

const MINUS = '\u2212'

/** Short rupees: ₹4.67 Cr, ₹12.5 L, ₹8,500. */
export const formatINRShort = (n: number): string => {
  const a = Math.abs(n)
  const text = a >= 9_999_500 ? `${(a / 1_00_00_000).toFixed(2)} Cr`
    : a >= 99_999.5 ? `${(a / 1_00_000).toFixed(1)} L`
    : Math.round(a).toLocaleString('en-IN')
  return `${n < 0 && Math.round(a) > 0 ? MINUS : ''}₹${text}`
}

/** "+" for a gain, a real minus for a loss, nothing for zero. */
export const withSign = (n: number, format: (n: number) => string): string =>
  `${Math.round(n) > 0 ? '+' : ''}${format(n).replace(/^-/, MINUS)}`

/** A share or rate in percent points: 12.4%, or +12.4% when signed. */
export const formatPoints = (points: number, signed = false): string => {
  const text = Math.abs(points).toFixed(1)
  if (text === '0.0') return '0.0%'
  return `${points < 0 ? MINUS : signed ? '+' : ''}${text}%`
}

/** A yearly rate from the API (0.124) as +12.4%. */
export const formatXIRR = (value: number | null | undefined): string =>
  value === null || value === undefined ? '—' : formatPoints(value * 100, true)

/**
 * absolute_return_pct from /overview/gainers is already in percent points
 * (e.g. 15.2 means +15.2%), NOT a decimal. Do not multiply by 100.
 * Null (no computable return) renders as '—', never '+undefined%'.
 */
export const formatAbsolutePct = (value: number | null | undefined, signed = true): string => {
  if (value === null || value === undefined) return '—'
  return formatPoints(value, signed)
}

/** A plain day as the API writes it: `2026-12-22`. */
const PLAIN_DAY = /^\d{4}-\d{2}-\d{2}$/

/**
 * A time from the API. The server writes stored times in UTC without a zone
 * (`2026-12-22T11:27:00`, as Python's `isoformat()` did), so one without a zone is read as UTC.
 */
const apiTime = (iso: string): Date =>
  new Date(/^\d{4}-\d{2}-\d{2}[T ][\d:.]+$/.test(iso) ? iso.replace(' ', 'T') + 'Z' : iso)

/**
 * A day as the API writes it, wherever the browser is: a plain day is shown as it stands; a
 * time is shown as the day it is where the browser is. The old app read a plain day as
 * midnight where the browser was, then wrote it in India's time, so east of India every day
 * showed as the day before (owner's decision, migration log item 23).
 */
export const formatDate = (iso: string): string => {
  const plain = PLAIN_DAY.test(iso)
  const d = plain ? new Date(iso + 'T00:00:00Z') : apiTime(iso)
  if (isNaN(d.getTime())) return '—'
  return d.toLocaleDateString('en-IN', {
    day: 'numeric', month: 'short', year: 'numeric',
    ...(plain ? { timeZone: 'UTC' } : {}),
  })
}

/** Strip mfapi.in scheme_category prefix and return the sub-type label.
 *  "Equity Scheme - Large Cap Fund" → "Large Cap Fund"
 *  "Debt Scheme - Liquid Fund"      → "Liquid Fund"
 *  null / undefined                 → "—"
 */
export function formatMFCategory(raw: string | null | undefined): string {
  if (!raw) return '—'
  const match = raw.match(/^[^-]+-\s*(.+)$/)
  return match ? match[1].trim() : raw
}

/**
 * Mask a PAN for display: keep the 5th-8th characters and the check letter, so
 * two PANs are still distinguishable without revealing the number.
 */
export function maskPan(pan: string): string {
  return pan.length >= 6 ? `XXXX${pan.slice(4, 8)}${pan.slice(-1)}` : pan
}

/** Day, month and time, e.g. "22 Dec 2026, 11:27". Null shows as "—". */
export const formatDateTime = (iso: string | null | undefined): string => {
  if (!iso) return '—'
  const d = apiTime(iso)
  if (isNaN(d.getTime())) return '—'
  return d.toLocaleString('en-IN', { day: 'numeric', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit', hour12: false })
}


/** Whole days from today: "today", "tomorrow", "16 days". */
export const formatDaysAhead = (days: number): string =>
  days <= 0 ? 'Today' : days === 1 ? 'Tomorrow' : `${days} days`

/** Local date as the API and date inputs write it. */
export const isoDate = (d: Date): string =>
  `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`

/** Whole months from a past day to today. */
export const monthsSince = (iso: string): number => {
  const [y, m, d] = iso.split('-').map(Number)
  const now = new Date()
  return Math.max(0, (now.getFullYear() - y) * 12 + now.getMonth() + 1 - m - (now.getDate() < d ? 1 : 0))
}

/** Today, yesterday, or the date. */
export const formatDayAgo = (iso: string): string => {
  const day = isoDate(new Date(iso))
  const now = new Date()
  if (day === isoDate(now)) return 'today'
  return day === isoDate(new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1)) ? 'yesterday' : formatDate(day)
}

/** "a", "a and b", "a, b and c" */
export const formatList = (items: string[]): string =>
  items.length < 2 ? items.join('') : `${items.slice(0, -1).join(', ')} and ${items.at(-1)}`

export const formatUnits = (units: number): string => units.toLocaleString('en-IN', { maximumFractionDigits: 4 })

/** Midnight, local time, of a day from the API. */
export const parseDay = (iso: string): Date => new Date(`${iso}T00:00:00`)
