import { Link } from '@/components/ui/Link'
import { useAllocation } from '@/hooks/data'
import { useGainers } from '@/hooks/data'
import { useHoldings, useLoans } from '@/hooks/data'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { useMembers } from '@/state/members'
import { assetHref, holdingTypeOf, holdingsHref } from '@/lib/labels'
import { formatAbsolutePct, formatPoints } from '@/lib/format'
import { loansOf } from '@/lib/loans'
import { AllocationSection } from '@/components/domain/AllocationSection'
import { GetStarted } from '@/components/domain/GetStarted'
import { HouseholdIndexComparison } from '@/components/domain/IndexComparison'
import { LoansSection } from '@/components/domain/LoansSection'
import { NeedsAttention } from '@/components/domain/NeedsAttention'
import { NetWorthHero } from '@/components/domain/NetWorthHero'
import { ErrorBanner } from '@/components/ui/ErrorBanner'
import { tone } from '@/components/ui/Figure'
import { RowsSkeleton } from '@/components/ui/Skeleton'
import type { AssetType } from '@/api/types'

export default function OverviewPage() {
  const { members, selectedMemberIds } = useMembers()
  const holdings = useHoldings()
  const allocation = useAllocation()
  const gainers = useGainers()
  const { loans: allLoans, error: loansError } = useLoans()
  const { short, signedShort, hideAmounts } = usePrivateMoney()

  const total = holdings.data?.total ?? null
  const types = (holdings.data?.groups.asset_type ?? []).filter((t) => t.current_value > 0).sort((a, b) => b.current_value - a.current_value)
  const owner = selectedMemberIds.length === members.length ? ''
    : selectedMemberIds.length === 1 ? members.find((m) => m.id === selectedMemberIds[0])?.name ?? '' : `${selectedMemberIds.length} people`
  const loans = loansOf(allLoans, selectedMemberIds, selectedMemberIds.length === members.length)
  const ownerOf = (id: number | null | undefined) => (members.length > 1 && id !== null && id !== undefined ? members.find((m) => m.id === id)?.name ?? null : null)
  const best = gainers.data?.gainers ?? []
  const worst = (gainers.data?.losers ?? []).filter((l) => !best.some((g) => g.asset_id === l.asset_id)).reverse()
  // Nothing saved for the whole household (not only for the people chosen).
  const empty = owner === '' && holdings.data !== null && holdings.data.holdings.length === 0

  return (
    <>
      <NetWorthHero total={total} owner={owner} loans={loans} loansUnread={loansError !== null} />
      <div className="wrap">
        {holdings.error && <div className="mt-8"><ErrorBanner message={holdings.error} onRetry={holdings.reload} /></div>}
        {empty && <GetStarted />}
        <NeedsAttention holdings={holdings.data?.holdings ?? []} plan={allocation.data?.plan ?? null} />
        {allocation.data ? <AllocationSection plan={allocation.data.plan} owner={owner} onSaved={allocation.reload} />
          : <div className="mt-12">{allocation.error ? <ErrorBanner message={allocation.error} onRetry={allocation.reload} /> : <RowsSkeleton rows={3} />}</div>}

        {!empty && <section className="mt-12">
          <div className="mb-4 flex items-baseline justify-between gap-4"><h2>What each type returned</h2><Link href="/holdings" className="lnk whitespace-nowrap">All holdings</Link></div>
          <div className="types only-wide border-0! pb-2! pt-0! text-sm text-secondary"><span>Type</span><span>Share of holdings</span><span /><span>Value</span><span>All-time P&amp;L</span></div>
          {types.map((t) => {
            const pct = total ? (t.current_value / total.current_value) * 100 : 0
            return (
              <Link href={holdingsHref(t.key as AssetType)} className="types hover:bg-soft/50" key={t.key}>
                <b>{holdingTypeOf(t.key as AssetType).label}</b>
                <span className="bar"><i style={{ width: `${pct}%` }} /></span>
                <span className="only-wide text-secondary">{formatPoints(pct)}</span>
                <b>{short(t.current_value)}</b>
                <span className="text-sm text-secondary only-phone text-left!">{formatPoints(pct)} of holdings</span>
                <span className={tone(t.alltime_pnl)}>{t.alltime_pnl === null ? '—' : signedShort(t.alltime_pnl)}</span>
              </Link>
            )
          })}
        </section>}

        <LoansSection loans={loans} ownerOf={ownerOf} />

        {!empty && <HouseholdIndexComparison />}

        {best.length + worst.length > 0 && (
          <section className="mt-12">
            <div className="mb-4 flex items-baseline justify-between gap-4"><h2>Best and worst</h2><span className="text-sm text-secondary">Gain on cost</span></div>
            <div className="grid gap-x-12 min-[821px]:grid-cols-2">
              {[best, worst].map((list, i) => (
                <div key={i}>
                  {list.map((h) => (
                    <Link href={assetHref(h.asset_id)} className="ln hover:bg-soft/50" key={h.asset_id}>
                      <span><b className="font-medium">{hideAmounts(h.name)}</b><span className="block text-sm text-secondary">{holdingTypeOf(h.asset_type).label}</span></span>
                      <b className={`whitespace-nowrap ${tone(h.absolute_return_pct)}`}>{formatAbsolutePct(h.absolute_return_pct)}</b>
                    </Link>
                  ))}
                </div>
              ))}
            </div>
          </section>
        )}
      </div>
    </>
  )
}
