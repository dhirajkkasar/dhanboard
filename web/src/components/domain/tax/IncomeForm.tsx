import { FormEvent, useState } from 'react'
import { api } from '@/api/endpoints'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { Field } from '@/components/ui/Field'
import type { IncomeKind, OtherIncome } from '@/api/types'

interface Props { fy: string; memberId: number; isHuf: boolean; income: OtherIncome; onSaved: () => void; onCancel: () => void }

const FIELDS: { kind: IncomeKind; label: string; hint: string }[] = [
  { kind: 'SALARY', label: 'Salary for the year, ₹', hint: 'Before deductions, with RSUs that vest by 31 March.' },
  { kind: 'RENT', label: 'Rent received in the year, ₹', hint: '30% of it is taken off for repairs, as the tax rules allow.' },
  { kind: 'OTHER', label: 'Other income, ₹', hint: 'Savings account interest, for example.' },
]
const toNumber = (text: string) => Number(text.replace(/[,\s]/g, ''))

/** Rough yearly figures for the income the tracker cannot see. */
export function IncomeForm({ fy, memberId, isHuf, income, onSaved, onCancel }: Props) {
  const { formatINR } = usePrivateMoney()
  const [draft, setDraft] = useState(() => Object.fromEntries(FIELDS.map(({ kind }) => {
    const amount = income.entered?.[kind]
    return [kind, amount ? amount.toLocaleString('en-IN') : '']
  })))
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const fields = FIELDS.filter((f) => f.kind !== 'SALARY' || !isHuf)
  const form16 = income.lines.some((l) => l.source === 'FORM16' && l.fy === fy)
  const total = income.lines.find((l) => l.kind === 'UNSPLIT' && l.fy === fy)

  async function save(amounts: Partial<Record<IncomeKind, number>>) {
    setBusy(true)
    setError(null)
    try {
      await api.tax.setOtherIncome(fy, memberId, amounts)
      onSaved()
    } catch (err) {
      setError((err as Error).message)
      setBusy(false)
    }
  }

  function submit(e: FormEvent) {
    e.preventDefault()
    if (fields.every(({ kind }) => !draft[kind].trim())) return setError('Enter at least one figure; 0 means there is none.')
    const amounts = Object.fromEntries(fields.map(({ kind }) => [kind, toNumber(draft[kind])]))
    if (Object.values(amounts).some((v) => !Number.isFinite(v) || v < 0)) return setError('Enter amounts in rupees, for example 32,00,000.')
    save(amounts)
  }

  return (
    <form onSubmit={submit} className="mt-5 max-w-2xl rounded-xl border border-border bg-card p-5">
      <p className="mb-4 text-sm text-secondary">
        Rough figures for {fy} are enough. Leave out interest, dividends and sales of what the tracker holds. An empty box means there is none.
        {total && <> You gave one total before, which left {formatINR(total.amount_inr)} besides your holdings. These boxes replace it.</>}
      </p>
      <div className="grid gap-4 sm:grid-cols-2">
        {fields.map(({ kind, label, hint }) => (
          <Field key={kind} label={label} hint={kind === 'SALARY' && form16 ? 'Your Form 16 is used instead of this figure.' : hint}>
            <input className="input amount" inputMode="numeric" value={draft[kind]} onChange={(e) => setDraft({ ...draft, [kind]: e.target.value })} />
          </Field>
        ))}
      </div>
      {error && <p role="alert" className="mt-3 text-loss">{error}</p>}
      <div className="mt-5 flex flex-wrap gap-3">
        <button className="ctl ctl-main" disabled={busy}>Save</button>
        <button type="button" className="ctl" onClick={onCancel}>Cancel</button>
        {(income.entered || total) && <button type="button" className="lnk ml-auto" disabled={busy} onClick={() => save({})}>Remove what I entered</button>}
      </div>
    </form>
  )
}
