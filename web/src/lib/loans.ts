import type { Loan } from '@/api/types'

/** The open loans of the people chosen. A loan that is nobody's in particular counts only when everyone is chosen. */
export function loansOf(loans: readonly Loan[], chosen: readonly number[], everyone: boolean): Loan[] {
  return loans.filter((l) => (l.member_id === null || l.member_id === undefined ? everyone : chosen.includes(l.member_id)))
}

/** What is owed on `loans` today, leaving out those with no balance yet. */
export const owedOn = (loans: readonly Loan[]): number => loans.reduce((sum, l) => sum + (l.owed ?? 0), 0)

/** The month a loan's last EMI falls in, as `Aug 2038`. */
export const paidOffMonth = (iso: string): string =>
  new Date(`${iso}T00:00:00Z`).toLocaleDateString('en-IN', { month: 'short', year: 'numeric', timeZone: 'UTC' })
