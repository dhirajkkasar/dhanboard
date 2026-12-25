'use client'
import { FormEvent, useState } from 'react'
import { isoDate } from '@/lib/formatters'
import { Field } from '@/components/ui/Field'
import { Goal } from '@/types'

export interface GoalBasics { name: string; target_amount_inr: number; target_date: string }

/** Name, amount and date of a goal, new or existing. */
export function GoalForm({ goal, onSave, onCancel }: { goal?: Goal; onSave: (values: GoalBasics) => Promise<void>; onCancel: () => void }) {
  const [name, setName] = useState(goal?.name ?? '')
  const [amount, setAmount] = useState(goal ? String(goal.target_amount_inr) : '')
  const [date, setDate] = useState(goal?.target_date ?? '')
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

  async function save(e: FormEvent) {
    e.preventDefault()
    setBusy(true)
    setError(null)
    try {
      await onSave({ name: name.trim(), target_amount_inr: Number(amount), target_date: date })
    } catch (err) {
      setError((err as Error).message)
      setBusy(false)
    }
  }

  return (
    <form onSubmit={save} className="my-6 max-w-[860px] rounded-xl border border-border bg-card p-5">
      <div className="grid gap-4 sm:grid-cols-3">
        <Field label="Name"><input className="input" required pattern=".*\S.*" title="Give the goal a name" value={name} onChange={(e) => setName(e.target.value)} /></Field>
        <Field label="Amount needed, ₹"><input className="input" type="number" min="1" step="any" required value={amount} onChange={(e) => setAmount(e.target.value)} /></Field>
        <Field label="Needed by"><input className="input" type="date" required min={goal ? undefined : isoDate(new Date())} max="2100-12-31" value={date} onChange={(e) => setDate(e.target.value)} /></Field>
      </div>
      {error && <p role="alert" className="mt-4 text-loss">{error}</p>}
      <div className="mt-5 flex gap-3">
        <button className="ctl ctl-main" disabled={busy}>{goal ? 'Save' : 'Add goal'}</button>
        <button type="button" className="ctl" onClick={onCancel}>Cancel</button>
      </div>
    </form>
  )
}
