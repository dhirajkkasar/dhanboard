import { lazy, Suspense, useState } from 'react'
import { useGoals } from '@/hooks/data'
import { useSnapshots } from '@/hooks/data'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { formatDate, formatPoints, formatXIRR, isoDate } from '@/lib/format'
import { GoalsProgress } from '@/components/domain/GoalsProgress'
import { ErrorBanner } from '@/components/ui/ErrorBanner'
import { Figure, tone } from '@/components/ui/Figure'
import { Segmented } from '@/components/ui/Segmented'
import { Skeleton } from '@/components/ui/Skeleton'
import { owedOn } from '@/lib/loans'
import type { HoldingTotals, Loan, PortfolioSnapshot } from '@/api/types'

// The chart library is large: it loads after the figures.
const NetWorthChart = lazy(() => import('@/components/charts/NetWorthChart').then((m) => ({ default: m.NetWorthChart })))

const PERIODS = [
  { value: 1, label: '1M', words: 'the past month' }, { value: 6, label: '6M', words: 'the past 6 months' },
  { value: 12, label: '1Y', words: 'the past year' }, { value: 24, label: '2Y', words: 'the past 2 years' },
]

function monthsAgo(months: number): string {
  const d = new Date()
  const day = d.getDate()
  d.setDate(1)
  d.setMonth(d.getMonth() - months)
  d.setDate(Math.min(day, new Date(d.getFullYear(), d.getMonth() + 1, 0).getDate()))
  return isoDate(d)
}

/** How much of the change was added and how much grew. Counts from the first day all holdings were entered. */
function Change({ rows, start, words }: { rows: PortfolioSnapshot[]; start: string; words: string }) {
  const { short, signedShort } = usePrivateMoney()
  const first = rows.find((s) => s.net_put_in_inr !== null)
  const last = rows.at(-1)
  if (!first || !last || first === last || last.net_put_in_inr === null) return <p className="text-secondary">Not enough history yet to show the change.</p>
  const change = last.total_value_inr - first.total_value_inr
  const added = last.net_put_in_inr - first.net_put_in_inr!
  const growth = change - added
  // The days between snapshots are uneven: within a week of the start it is still "the past month"
  const covers = Date.parse(first.date) - Date.parse(start) <= 7 * 86_400_000
  return (
    <div>
      <p>
        <b className={tone(change)}>{signedShort(change)}</b> {covers ? `in ${words}` : `since ${formatDate(first.date)}`}:{' '}
        <b>{short(Math.abs(added))}</b> you {added < 0 ? 'took out' : 'added'}, <b>{signedShort(growth)}</b> from {growth < 0 ? 'falling prices' : 'growth'}
      </p>
      {rows[0].net_put_in_inr === null && (
        <p className="text-sm text-secondary">The grey part is from before all older holdings were entered, so it does not show real growth.</p>
      )}
    </div>
  )
}

/** What the holdings are worth less what is owed on the loans, and the loans with no balance to take off yet. */
function AfterLoans({ holdings, loans }: { holdings: number; loans: readonly Loan[] }) {
  const { formatINR } = usePrivateMoney()
  const owed = owedOn(loans)
  const unknown = loans.filter((l) => l.owed === null || l.owed === undefined).length
  if (loans.length === 0) return null
  return (
    <>
      {owed > 0 && <p className="mt-1 text-sm text-secondary">{formatINR(holdings)} in holdings, less {formatINR(owed)} owed on loans.</p>}
      {unknown > 0 && <p className="mt-1 text-sm text-secondary">{unknown === 1 ? '1 loan has no balance yet, so it is not taken off.' : `${unknown} loans have no balance yet, so they are not taken off.`}</p>}
    </>
  )
}

export function NetWorthHero({ total, owner, loans = [], loansUnread = false }: { total: HoldingTotals | null; owner: string; loans?: readonly Loan[]; loansUnread?: boolean }) {
  const { formatINR, short, signedShort } = usePrivateMoney()
  const { data: snapshots, loading, error, reload } = useSnapshots()
  const { goals, loading: loadingGoals, error: goalsError, reload: reloadGoals } = useGoals()
  const [months, setMonths] = useState(12)
  const start = monthsAgo(months)
  const rows = snapshots.filter((s) => s.date >= start)
  return (
    <div className="border-b border-border bg-card pb-6 pt-8">
      <div className="wrap">
        <div className="flex flex-wrap items-end justify-between gap-x-10 gap-y-6">
          <div>
            <h1 className="text-xl text-secondary">Net worth{owner && `, ${owner}`}</h1>
            {total ? (
              <>
                <p className="mt-1 font-serif text-[clamp(44px,7vw,64px)] leading-none">{short(total.current_value - owedOn(loans))}</p>
                <p className="mt-2 text-sm text-secondary">{formatINR(total.current_value - owedOn(loans))}</p>
                {loansUnread ? <p className="mt-1 text-sm text-warn">Loans could not be read, so none are taken off.</p>
                  : <AfterLoans holdings={total.current_value} loans={loans} />}
              </>
            ) : <Skeleton className="mt-2 h-20 w-56" />}
          </div>
          {total && (
            <div className="grid grid-cols-2 gap-x-8 gap-y-4 sm:flex sm:flex-wrap">
              <Figure label="Invested" tip="What the holdings you have now cost">{short(total.invested)}</Figure>
              <Figure label="Gain on what you hold" tip="Today’s value minus what the current holdings cost" tone={tone(total.current_pnl)}>
                {signedShort(total.current_pnl)}{total.invested > 0 && <span className="ml-1.5 text-sm">{formatPoints((total.current_pnl / total.invested) * 100, true)}</span>}
              </Figure>
              <Figure label="All-time P&L" tone={tone(total.alltime_pnl)}
                tip="Everything you took out, plus today’s value, minus everything you put in. Includes closed holdings, dividends and interest">
                {total.alltime_pnl === null ? '—' : signedShort(total.alltime_pnl)}
              </Figure>
              <Figure label="XIRR" tip="The yearly rate that fits the dates and amounts of all your payments">{formatXIRR(total.xirr)}</Figure>
            </div>
          )}
        </div>
        {goalsError ? <div className="mt-7"><ErrorBanner message={goalsError} onRetry={reloadGoals} /></div>
          : loadingGoals && goals.length === 0 ? <Skeleton className="mt-7 h-[70px] w-full" />
            : <GoalsProgress goals={goals} href="/goals" className="mt-7" />}
        <div className="mb-4 mt-7 flex flex-wrap items-center justify-between gap-3">
          {loading ? <Skeleton className="h-6 w-72" /> : <Change rows={rows} start={start} words={PERIODS.find((p) => p.value === months)!.words} />}
          <Segmented label="Period" options={PERIODS} value={months} onChange={setMonths} />
        </div>
        {error ? <ErrorBanner message={error} onRetry={reload} /> : loading ? <Skeleton className="h-[260px] w-full" />
          : rows.length > 0 && (
            <>
              <Suspense fallback={<Skeleton className="h-[260px] w-full" />}><NetWorthChart data={rows} /></Suspense>
              <p className="mt-2 flex gap-5 text-sm text-secondary">
                <span className="flex items-center gap-2"><span className="h-[3px] w-5 bg-gold" />Holdings</span>
                <span className="flex items-center gap-2"><span className="w-5 border-t-2 border-dashed border-secondary" />Money put in, less what you took out</span>
              </p>
            </>
          )}
      </div>
    </div>
  )
}
