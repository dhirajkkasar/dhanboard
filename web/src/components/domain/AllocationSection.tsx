import { FormEvent, useState } from 'react'
import { api } from '@/api/endpoints'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { ASSET_CLASS_LABELS } from '@/lib/labels'
import { formatList, formatPoints } from '@/lib/format'
import type { AllocationPlan, AllocationTargets, AssetClass, ClassAgainstTarget } from '@/api/types'

const TARGET_CLASSES: AssetClass[] = ['EQUITY', 'DEBT', 'GOLD']
const lower = (c: AssetClass) => ASSET_CLASS_LABELS[c].toLowerCase()

/** What it takes to bring the class that is furthest out back to its target. */
function Advice({ plan }: { plan: AllocationPlan }) {
  const { short } = usePrivateMoney()
  if (!plan.targets_apply) return <p className="mt-4 text-secondary">Targets are set for the whole household. Choose Everyone to compare.</p>
  const set = plan.classes.filter((c) => c.target_pct !== null)
  const free = plan.classes.filter((c) => c.target_pct === null)
  if (set.length === 0) return <p className="mt-4 text-secondary">Set a target to see how far you are from it.</p>
  const off = plan.classes.filter((c) => c.outside_range).sort((a, b) => Math.abs(b.drift_pts!) - Math.abs(a.drift_pts!))[0]
  const left = 100 - set.reduce((sum, c) => sum + c.target_pct!, 0)
  return (
    <div className="mt-4 max-w-[80ch]">
      <p>{off ? <OffTarget c={off} /> : 'Everything with a target is inside your range.'}</p>
      {free.length > 0 && left > 0 && (
        <p className="mt-1 text-sm text-secondary">
          {formatList(free.map((c) => ASSET_CLASS_LABELS[c.asset_class]))} {free.length > 1 ? 'share' : 'takes'} the remaining {left}%, with no
          target of {free.length > 1 ? 'their' : 'its'} own.
        </p>
      )}
    </div>
  )

  function OffTarget({ c }: { c: ClassAgainstTarget }) {
    const below = c.drift_pts! < 0
    const move = c.move_inr === null ? null : short(Math.abs(c.move_inr))
    return (
      <>
        <b>{ASSET_CLASS_LABELS[c.asset_class]} is outside your range.</b> To get back to {c.target_pct}%, move {move}{' '}
        {below ? `into ${lower(c.asset_class)} from the other classes` : `out of ${lower(c.asset_class)}`}
        {c.new_money_inr !== null && `, or add ${short(c.new_money_inr)} of new money to ${below ? 'it' : 'the others'}`}.
        {' '}Selling can mean tax; adding new money does not.
      </>
    )
  }
}

export function AllocationSection({ plan, owner, onSaved }: { plan: AllocationPlan; owner: string; onSaved: () => void }) {
  const { short, hideAmounts } = usePrivateMoney()
  const [asked, setEditing] = useState(false)
  const editing = asked && plan.targets_apply       // targets are the household's: choosing one person ends the editing
  const [targets, setTargets] = useState<Partial<Record<AssetClass, string>>>({})
  const [band, setBand] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

  // A class nobody holds yet can have a target too
  const rows: ClassAgainstTarget[] = !editing ? plan.classes : [...plan.classes, ...TARGET_CLASSES.filter((k) => !plan.classes.some((c) => c.asset_class === k))
    .map((k) => ({ asset_class: k, value_inr: 0, pct: 0, target_pct: null, drift_pts: null, outside_range: false, move_inr: null, new_money_inr: null }))]

  function edit() {
    setTargets(Object.fromEntries(plan.classes.map((c) => [c.asset_class, c.target_pct === null ? '' : String(c.target_pct)])))
    setBand(String(plan.band))
    setError(null)
    setEditing(true)
  }

  async function save(e: FormEvent) {
    e.preventDefault()
    setBusy(true)
    try {
      const given = Object.entries(targets).filter(([, v]) => v !== '').map(([k, v]) => [k, Number(v)])
      await api.portfolio.saveTargets(Object.fromEntries(given) as AllocationTargets, Number(band))
      setEditing(false)
      onSaved()
    } catch (err) {
      setError((err as Error).message)
    } finally {
      setBusy(false)
    }
  }

  return (
    <section id="allocation" className="mt-12 scroll-mt-24">
      <form onSubmit={save}>
        <div className="mb-4 flex items-center justify-between gap-4">
          <h2>Asset allocation{owner && `, ${owner}`}</h2>
          {plan.targets_apply && plan.classes.length > 0 && <button type="button" className="ctl" onClick={() => (editing ? setEditing(false) : edit())}>{editing ? 'Cancel' : 'Edit targets'}</button>}
        </div>
        <div className="cls cls-head only-wide"><span>Class</span><span>{plan.targets_apply && 'Line marks the target'}</span><span>Now</span><span>{plan.targets_apply && 'Target'}</span><span>Value</span></div>
        {rows.map((c) => (
          <div className="cls" key={c.asset_class}>
            <b>{ASSET_CLASS_LABELS[c.asset_class]}</b>
            <span className="track">
              <i style={{ width: `${c.pct}%` }} />
              {plan.targets_apply && c.target_pct !== null && <b style={{ left: `${c.target_pct}%` }} />}
            </span>
            <b>{formatPoints(c.pct)}</b>
            {editing && TARGET_CLASSES.includes(c.asset_class) ? (
              <span className="flex items-center justify-end gap-1">
                <input className="input h-10! w-20! text-right" type="number" min="0" max="100" step="1" placeholder="None" aria-label={`${ASSET_CLASS_LABELS[c.asset_class]} target, percent`}
                  value={targets[c.asset_class] ?? ''} onChange={(e) => setTargets({ ...targets, [c.asset_class]: e.target.value })} />%
              </span>
            ) : (
              <span className={c.outside_range ? 'font-semibold text-warn' : 'text-secondary'}>
                {!plan.targets_apply ? '' : c.target_pct === null ? 'No target' : <>{c.target_pct}% <span className="text-sm">({formatPoints(c.drift_pts ?? 0, true)})</span></>}
              </span>
            )}
            <span className="only-wide">{short(c.value_inr)}</span>
          </div>
        ))}
        {editing ? (
          <div className="ln flex-wrap items-center">
            <label className="flex flex-wrap items-center gap-2">
              Tell me when a class is off by more than
              <input className="input h-10! w-20!" type="number" min="1" max="20" step="1" required value={band} onChange={(e) => setBand(e.target.value)} /> points
            </label>
            <button className="ctl ctl-main" disabled={busy}>Save targets</button>
          </div>
        ) : <Advice plan={plan} />}
        {editing && error && <p role="alert" className="text-loss">{hideAmounts(error)}</p>}
      </form>
    </section>
  )
}
