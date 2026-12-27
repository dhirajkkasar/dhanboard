import { Suspense, useState } from 'react'
import { Link } from '@/components/ui/Link'
import { useRouter, useSearchParams } from '@/lib/nav'
import { api } from '@/api/endpoints'
import { useGoal, useTriedProjection } from '@/hooks/data'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { GOAL_STATUS, assetHref, holdingTypeOf } from '@/lib/labels'
import { formatDate } from '@/lib/format'
import { positiveInt } from '@/lib/params'
import { GoalBar, goalYear, useGoalOutlook } from '@/components/domain/GoalRow'
import { GoalForm } from '@/components/domain/GoalForm'
import { ErrorBanner } from '@/components/ui/ErrorBanner'
import { Field } from '@/components/ui/Field'
import { Figure } from '@/components/ui/Figure'
import { RowsSkeleton } from '@/components/ui/Skeleton'
import type { Goal } from '@/api/types'

/** The figures, with the two assumptions that can be tried out before they are saved. */
function Outlook({ goal, onSaved }: { goal: Goal; onSaved: () => void }) {
  const { short } = usePrivateMoney()
  const outlook = useGoalOutlook()
  const [monthly, setMonthly] = useState(String(goal.monthly_contribution_inr))
  const [growth, setGrowth] = useState(String(goal.assumed_return_pct))
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const saved = Number(monthly) === goal.monthly_contribution_inr && Number(growth) === goal.assumed_return_pct && monthly !== '' && growth !== ''
  const tried = useTriedProjection(goal.id, monthly, growth, saved)
  const p = saved ? goal.projection : tried.projection
  const status = p && GOAL_STATUS[p.status]

  async function save() {
    setBusy(true)
    setError(null)
    try {
      await api.goals.update(goal.id, { monthly_contribution_inr: Number(monthly), assumed_return_pct: Number(growth) })
      onSaved()
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setBusy(false)
    }
  }

  return (
    <>
      <p className="mt-6 font-serif text-[clamp(38px,6vw,56px)] leading-none">{short(goal.current_value_inr)}</p>
      <div className={`mt-5 flex flex-wrap gap-x-10 gap-y-4 ${p ? '' : 'opacity-50'}`}>
        <Figure label="Status" tone={status?.tone}>{status?.label ?? '…'}</Figure>
        <Figure label="Still needed">{short(goal.remaining_inr)}</Figure>
        <Figure label={`Projected in ${goalYear(goal)}`}>{p ? short(p.projected_inr) : '…'}</Figure>
      </div>
      <div className="mt-5 max-w-[860px]"><GoalBar goal={goal} projection={p ?? goal.projection} /></div>
      <p className="mt-2.5 min-h-6">{p && `${outlook(goal, p)}.`}</p>
      <div className="mt-6 flex max-w-[860px] flex-wrap items-end gap-4">
        <Field label="Added every month, ₹" className="w-48"><input className="input amount" type="number" min="0" step="any" value={monthly} onChange={(e) => setMonthly(e.target.value)} /></Field>
        <Field label="Growth a year, %" className="w-40"><input className="input" type="number" min="0" max="30" step="any" value={growth} onChange={(e) => setGrowth(e.target.value)} /></Field>
        {!saved && <button className="ctl ctl-main h-11!" disabled={busy || !tried.valid} onClick={save}>Save</button>}
        {!saved && <button className="ctl h-11!" onClick={() => { setMonthly(String(goal.monthly_contribution_inr)); setGrowth(String(goal.assumed_return_pct)) }}>Put back</button>}
      </div>
      {!tried.valid && <p className="mt-2 text-warn">Enter an amount of 0 or more, and a growth from 0 to 30%.</p>}
      {error && <p role="alert" className="mt-2 text-loss">{error}</p>}
      <p className="mt-3 max-w-[70ch] text-sm text-secondary">
        Try other numbers to see where the goal ends up. Nothing is kept until you save. Growth is your assumption, not a forecast.
      </p>
    </>
  )
}

function GoalContent() {
  const id = positiveInt(useSearchParams().get('id'))
  const router = useRouter()
  const { data: goal, loading, error, reload } = useGoal(id)
  const { formatINR, short, hideAmounts } = usePrivateMoney()
  const [editing, setEditing] = useState(false)
  const [deleting, setDeleting] = useState(false)
  const [problem, setProblem] = useState<string | null>(null)
  const [removing, setRemoving] = useState(false)

  if (id === null) return <p>This link has no goal in it. <Link href="/goals" className="lnk">Open Goals</Link></p>
  if (error) return <ErrorBanner message={error} onRetry={reload} />
  if (!goal) return loading ? <RowsSkeleton rows={6} /> : null
  const rows = [...goal.allocations].sort((a, b) => (b.value_toward_goal ?? 0) - (a.value_toward_goal ?? 0))

  async function remove() {
    setRemoving(true)
    try {
      await api.goals.delete(id!)
      router.push('/goals')
    } catch (e) {
      setProblem((e as Error).message)
      setDeleting(false)
    } finally {
      setRemoving(false)
    }
  }

  return (
    <>
      <Link href="/goals" className="lnk">← Goals</Link>
      <div className="mt-4 flex flex-wrap items-center justify-between gap-4">
        <h1>{hideAmounts(goal.name)}</h1>
        <div className="flex gap-3">
          <button className="ctl" aria-expanded={editing} onClick={() => setEditing(!editing)}>Edit</button>
          <button className="ctl" aria-expanded={deleting} onClick={() => setDeleting(!deleting)}>Delete</button>
        </div>
      </div>
      <p className="mt-1.5 text-secondary">{short(goal.target_amount_inr)} by {formatDate(goal.target_date)}</p>
      {goal.notes && <p className="mt-1 max-w-[70ch] text-secondary">{hideAmounts(goal.notes)}</p>}
      {editing && <GoalForm goal={goal} onCancel={() => setEditing(false)} onSave={async (values) => { await api.goals.update(goal.id, values); setEditing(false); reload() }} />}
      {deleting && (
        <div className="my-6 max-w-[860px] rounded-xl border border-border bg-card p-5">
          <p>Delete this goal? Your holdings stay as they are; only the goal and its shares go. This cannot be undone.</p>
          <div className="mt-4 flex gap-3"><button className="ctl ctl-main" disabled={removing} onClick={remove}>Delete goal</button><button className="ctl" onClick={() => setDeleting(false)}>Keep it</button></div>
        </div>
      )}
      {problem && <p role="alert" className="mt-4 text-loss">{problem}</p>}

      <Outlook key={`${goal.id}|${goal.monthly_contribution_inr}|${goal.assumed_return_pct}`} goal={goal} onSaved={reload} />

      <section className="mt-12">
        <div className="mb-4 flex items-baseline justify-between gap-4"><h2>Holdings in this goal</h2><Link href="/goals?tab=assign" className="lnk">Change shares</Link></div>
        {rows.length === 0 ? <p className="text-secondary">No holdings yet. Choose Change shares to add some.</p> : (
          <table className="tbl">
            <thead><tr><th>Name</th><th className="only-wide">Value</th><th>Share used</th><th>Towards goal</th></tr></thead>
            <tbody>
              {rows.map((a) => (
                <tr key={a.id}>
                  <td><Link href={assetHref(a.asset_id)} className="font-medium hover:text-accent">{hideAmounts(a.asset_name)}</Link><small>{holdingTypeOf(a.asset_type).label}</small></td>
                  <td className="only-wide">{a.current_value_inr == null ? '—' : formatINR(a.current_value_inr)}</td>
                  <td>{a.allocation_pct}%</td>
                  <td>{a.value_toward_goal == null ? '—' : formatINR(a.value_toward_goal)}</td>
                </tr>
              ))}
            </tbody>
            <tfoot><tr><td>Total</td><td className="only-wide" /><td /><td>{formatINR(goal.current_value_inr)}</td></tr></tfoot>
          </table>
        )}
      </section>
    </>
  )
}

export default function GoalDetailPage() {
  return <div className="wrap pt-8"><Suspense fallback={<RowsSkeleton rows={6} />}><GoalContent /></Suspense></div>
}
