import { Suspense, useState } from 'react'
import { Link } from '@/components/ui/Link'
import { useRouter, useSearchParams } from '@/lib/nav'
import { api } from '@/api/endpoints'
import { useGoals } from '@/hooks/data'
import { useHouseholdHoldings } from '@/hooks/data'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { useMembers } from '@/state/members'
import { DEFAULT_GOAL_GROWTH_PCT, assetHref, holdingTypeOf } from '@/lib/labels'
import { sumOf } from '@/lib/holdings'
import { AssignHoldings } from '@/components/domain/AssignHoldings'
import { GoalForm } from '@/components/domain/GoalForm'
import { GoalRow } from '@/components/domain/GoalRow'
import { GoalsProgress } from '@/components/domain/GoalsProgress'
import { ErrorBanner } from '@/components/ui/ErrorBanner'
import { RowsSkeleton } from '@/components/ui/Skeleton'
import { SubTabs } from '@/components/ui/SubTabs'

function GoalsContent() {
  const assigning = useSearchParams().get('tab') === 'assign'
  const router = useRouter()
  const { goals, loading, error, reload } = useGoals()
  const { holdings, loading: loadingHoldings, error: holdingsError, reload: reloadHoldings } = useHouseholdHoldings()
  const { members } = useMembers()
  const { short, hideAmounts } = usePrivateMoney()
  const [adding, setAdding] = useState(false)

  const used = new Set(goals.flatMap((g) => g.allocations.map((a) => a.asset_id)))
  const open = holdings.filter((h) => h.is_active)        // closed holdings count towards no goal
  const free = open.filter((h) => !used.has(h.asset_id)).sort((a, b) => (b.current_value ?? 0) - (a.current_value ?? 0))
  const ready = !(loading && goals.length === 0) && !(loadingHoldings && holdings.length === 0)

  return (
    <>
      <div className="flex items-center justify-between gap-4">
        <h1>Goals</h1>
        {!assigning && <button className="ctl" aria-expanded={adding} onClick={() => setAdding(!adding)}>Add a goal</button>}
      </div>
      <p className="mt-1.5 text-secondary">Goals use everyone&apos;s holdings together.</p>
      <SubTabs tabs={[{ label: 'Progress', href: '/goals', active: !assigning }, { label: 'Assign holdings', href: '/goals?tab=assign', active: assigning }, { label: 'Retirement', href: '/goals/retirement', active: false }]} />
      {error && <ErrorBanner message={error} onRetry={reload} />}
      {holdingsError && <ErrorBanner message={holdingsError} onRetry={reloadHoldings} />}
      {error || holdingsError ? null : !ready ? <RowsSkeleton /> : assigning ? (
        goals.length === 0 ? <p>Add a goal first. <Link href="/goals" className="lnk">Go to goals</Link></p>
          : <AssignHoldings goals={goals} holdings={open} onSaved={() => { reload(); router.push('/goals') }} />
      ) : (
        <div className="max-w-[860px]">
          <GoalsProgress goals={goals} className="pb-8" />
          {adding && (
            <GoalForm onCancel={() => setAdding(false)} onSave={async (values) => {
              await api.goals.create({ ...values, monthly_contribution_inr: 0, assumed_return_pct: DEFAULT_GOAL_GROWTH_PCT })
              setAdding(false)
              reload()
            }} />
          )}
          {goals.length === 0 ? <p>No goals yet. Add one to see how far your holdings go towards it.</p> : (
            <>
              {goals.map((g) => <GoalRow key={g.id} goal={g} />)}
              <p className="border-t border-border pt-4 text-sm text-secondary">
                The dark part of each bar is what you have. The light part is where it is heading, with the monthly amount and growth set on each goal.
              </p>
            </>
          )}
          {free.length > 0 && (
            <section className="mt-12">
              <div className="flex items-baseline justify-between gap-4"><h2>Not in any goal</h2>{goals.length > 0 && <Link href="/goals?tab=assign" className="lnk">Assign holdings</Link>}</div>
              <p className="mb-3 mt-1 text-secondary">{short(sumOf(free, 'current_value'))} in {free.length} {free.length === 1 ? 'holding' : 'holdings'}</p>
              {free.map((h) => (
                <Link key={h.asset_id} href={assetHref(h.asset_id)} className="ln hover:bg-soft/50">
                  <span><b className="font-medium">{hideAmounts(h.name)}</b> <span className="text-sm text-secondary">{[holdingTypeOf(h.asset_type).label, members.find((m) => m.id === h.member_id)?.name].filter(Boolean).join(', ')}</span></span>
                  <span className="whitespace-nowrap">{h.current_value == null ? '—' : short(h.current_value)}</span>
                </Link>
              ))}
            </section>
          )}
        </div>
      )}
    </>
  )
}

export default function GoalsPage() {
  return <div className="wrap pt-8"><Suspense fallback={<RowsSkeleton />}><GoalsContent /></Suspense></div>
}
