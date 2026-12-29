import { MATURING_WITHIN_DAYS, VALUE_IS_OLD_AFTER_MONTHS } from '@/lib/labels'
import { formatDaysAhead, monthsSince, parseDay } from '@/lib/format'
import type { HoldingRow } from '@/api/types'

/** Days until a deposit ends, negative once it is past; null when it has no end. */
export const daysLeft = (h: HoldingRow): number | null =>
  h.matures_on ? Math.round((parseDay(h.matures_on).getTime() - new Date().setHours(0, 0, 0, 0)) / 86_400_000) : null

/** An open deposit that ends soon, or ended and is still open. */
export const maturesSoon = (h: HoldingRow): boolean => h.is_active && (daysLeft(h) ?? Infinity) <= MATURING_WITHIN_DAYS

/** Whole months since a property was valued, once that is long ago; null otherwise. */
export const monthsUnvalued = (h: HoldingRow): number | null => {
  if (!h.is_active || h.asset_type !== 'REAL_ESTATE' || !h.valued_on) return null
  const months = monthsSince(h.valued_on)
  return months >= VALUE_IS_OLD_AFTER_MONTHS ? months : null
}

/** Held now, but with no value, so net worth leaves it out: a price that was never found. */
export const hasNoValue = (h: HoldingRow): boolean => h.is_active && h.current_value === null

/** What someone should know before trusting or keeping this holding as it is. */
export function holdingWarning(h: HoldingRow): string | null {
  if (maturesSoon(h)) {
    const days = daysLeft(h)!
    return days < 0 ? 'Past its maturity date' : days < 2 ? `Matures ${formatDaysAhead(days).toLowerCase()}` : `Matures in ${days} days`
  }
  const months = monthsUnvalued(h)
  if (months) return `Last valued ${months} months ago`
  if (h.message) return h.message
  return h.price_is_stale ? 'Latest price could not be fetched' : null
}

export const sumOf = (rows: HoldingRow[], key: 'invested' | 'current_value' | 'current_pnl' | 'put_in' | 'cashed_out' | 'alltime_pnl') =>
  rows.reduce((sum, h) => sum + (h[key] ?? 0), 0)
