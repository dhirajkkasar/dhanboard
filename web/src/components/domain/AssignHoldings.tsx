import { useState } from 'react'
import { api } from '@/api/endpoints'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import type { Goal, HoldingRow } from '@/api/types'

const STEPS = [0, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100]
type Shares = Record<number, number>            // goal ID -> percent of one holding

/** Which part of each holding counts towards each goal. Only the holdings that changed are saved, all of them or none. */
export function AssignHoldings({ goals, holdings, onSaved }: { goals: Goal[]; holdings: HoldingRow[]; onSaved: () => void }) {
  const { short, hideAmounts } = usePrivateMoney()
  const [changed, setChanged] = useState<Record<number, Shares>>({})
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

  const stored = (assetId: number): Shares => Object.fromEntries(goals.flatMap((g) => {
    const share = g.allocations.find((a) => a.asset_id === assetId)
    return share ? [[g.id, share.allocation_pct]] : []
  }))
  const shares = (assetId: number) => changed[assetId] ?? stored(assetId)
  const total = (assetId: number) => Object.values(shares(assetId)).reduce((a, b) => a + b, 0)
  const rows = [...holdings].sort((a, b) => (b.current_value ?? 0) - (a.current_value ?? 0))
  const wrong = rows.filter((h) => ![0, 100].includes(total(h.asset_id)))

  function choose(assetId: number, goalId: number, pct: number) {
    setChanged({ ...changed, [assetId]: { ...shares(assetId), [goalId]: pct } })
  }

  async function save() {
    setBusy(true)
    setError(null)
    try {
      await api.goals.shareOut(Object.entries(changed).map(([id, all]) => ({
        asset_id: Number(id), shares: Object.fromEntries(Object.entries(all).filter(([, pct]) => pct > 0)),
      })))
      onSaved()
    } catch (e) {
      setError((e as Error).message)
      setBusy(false)
    }
  }

  const style = { '--goals': goals.length, '--goals-phone': Math.min(3, goals.length) } as React.CSSProperties
  return (
    <div style={style}>
      <p className="mb-4 max-w-[70ch] text-secondary">
        Choose how much of each holding counts towards each goal. A holding is either split up to 100% or left out completely.
      </p>
      <div className="assign only-wide border-0! text-sm text-secondary"><span>Holding</span>{goals.map((g) => <span key={g.id}>{hideAmounts(g.name)}</span>)}<span>Assigned</span></div>
      {rows.map((h) => {
        const sum = total(h.asset_id), mine = shares(h.asset_id)
        return (
          <div className="assign" key={h.asset_id}>
            <span><b className="font-medium">{hideAmounts(h.name)}</b> <span className="text-sm text-secondary">{h.current_value == null ? '' : short(h.current_value)}</span></span>
            {goals.map((g) => (
              <label key={g.id}>
                <span className="only-phone mb-1 block truncate text-xs text-secondary">{hideAmounts(g.name)}</span>
                <select className="ctl w-full px-2!" aria-label={`${hideAmounts(h.name)}, share for ${hideAmounts(g.name)}`} value={mine[g.id] ?? 0}
                  onChange={(e) => choose(h.asset_id, g.id, Number(e.target.value))}>
                  {STEPS.map((p) => <option key={p} value={p}>{p ? `${p}%` : '–'}</option>)}
                </select>
              </label>
            ))}
            <span className={sum === 100 ? 'text-gain' : sum ? 'font-medium text-warn' : 'text-secondary'}>
              {sum === 100 ? '100%' : sum === 0 ? 'Not used' : sum < 100 ? `${100 - sum}% left` : `${sum - 100}% too much`}
            </span>
          </div>
        )
      })}
      <div className="savebar">
        <span role="status" className={error ? 'text-loss' : wrong.length ? 'text-warn' : 'text-secondary'}>
          {error ?? (wrong.length ? `${hideAmounts(wrong[0].name)}${wrong.length > 1 ? ` and ${wrong.length - 1} more` : ''} must add up to 100% or 0%`
            : Object.keys(changed).length ? 'Every holding adds up' : 'Nothing changed yet')}
        </span>
        <button className="ctl ctl-main" disabled={busy || wrong.length > 0 || Object.keys(changed).length === 0} onClick={save}>Save</button>
      </div>
    </div>
  )
}
