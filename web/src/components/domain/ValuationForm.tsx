import { FormEvent, useState } from 'react'
import { api } from '@/api/endpoints'
import { ApiError } from '@/api/client'
import { isoDate } from '@/lib/format'
import { Field } from '@/components/ui/Field'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'

/** A new value for a holding that nobody else prices. The first try returns the risk of typing; the second confirms it. */
export function ValuationForm({ assetId, onSaved, onCancel }: { assetId: number; onSaved: () => void; onCancel: () => void }) {
  const today = isoDate(new Date())
  const [value, setValue] = useState('')
  const [date, setDate] = useState(today)
  const [risk, setRisk] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const { hideAmounts } = usePrivateMoney()

  async function save(e: FormEvent) {
    e.preventDefault()
    setBusy(true)
    setError(null)
    try {
      await api.valuations.create(assetId, { date, value_inr: Number(value) }, risk !== null)
      onSaved()
    } catch (err) {
      if (err instanceof ApiError && err.code === 'CONFIRMATION_NEEDED') setRisk(err.message)
      else setError((err as Error).message)
    } finally {
      setBusy(false)
    }
  }

  return (
    <form onSubmit={save} className="mt-6 max-w-xl rounded-xl border border-border bg-card p-5">
      <div className="grid gap-4 sm:grid-cols-2">
        <Field label="Value, ₹">
          <input className="input amount" type="number" min="1" step="any" required value={value} onChange={(e) => { setValue(e.target.value); setRisk(null) }} />
        </Field>
        <Field label="Valued on">
          <input className="input" type="date" required max={today} value={date} onChange={(e) => { setDate(e.target.value); setRisk(null) }} />
        </Field>
      </div>
      {risk && <p role="alert" className="mt-4 text-warn">{hideAmounts(risk)}</p>}
      {error && <p role="alert" className="mt-4 text-loss">{hideAmounts(error)}</p>}
      <div className="mt-5 flex gap-3">
        <button className="ctl ctl-main" disabled={busy}>{risk ? 'Save anyway' : 'Save value'}</button>
        <button type="button" className="ctl" onClick={onCancel}>Cancel</button>
      </div>
    </form>
  )
}
