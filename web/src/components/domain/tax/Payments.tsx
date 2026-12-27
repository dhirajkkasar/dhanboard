import { FormEvent, useState } from 'react'
import { api } from '@/api/endpoints'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { PAYMENT_KIND_LABELS } from '@/lib/labels'
import { formatDate, isoDate } from '@/lib/format'
import { Field } from '@/components/ui/Field'
import type { PaymentKind, TaxPayment } from '@/api/types'

const EMPTY = { kind: 'ADVANCE' as PaymentKind, amount: '', paid_on: '', description: '', reference: '' }

function PaymentForm({ onSave, onCancel }: { onSave: (p: typeof EMPTY) => Promise<void>; onCancel: () => void }) {
  const [form, setForm] = useState(EMPTY)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const own = ownPayment(form.kind)
  const set = (part: Partial<typeof EMPTY>) => setForm({ ...form, ...part })

  async function save(e: FormEvent) {
    e.preventDefault()
    setBusy(true)
    setError(null)
    try {
      await onSave(form)
    } catch (err) {
      setError((err as Error).message)
      setBusy(false)
    }
  }

  return (
    <form onSubmit={save} className="mb-5 rounded-xl border border-border bg-card p-5">
      <div className="grid gap-4 sm:grid-cols-2">
        <Field label="Kind">
          <select className="input" value={form.kind} onChange={(e) => set({ kind: e.target.value as PaymentKind })}>
            {Object.entries(PAYMENT_KIND_LABELS).map(([k, label]) => <option key={k} value={k}>{label}</option>)}
          </select>
        </Field>
        <Field label="Amount, ₹"><input className="input amount" type="number" min="0.01" step="0.01" required value={form.amount} onChange={(e) => set({ amount: e.target.value })} /></Field>
        <Field label={own ? 'Paid on' : 'Paid on (optional)'}><input className="input" type="date" required={own} max={isoDate(new Date())} value={form.paid_on} onChange={(e) => set({ paid_on: e.target.value })} /></Field>
        {own ? <Field label="Challan number (optional)"><input className="input" maxLength={100} value={form.reference} onChange={(e) => set({ reference: e.target.value })} /></Field>
          : <Field label="Who took it (optional)"><input className="input" maxLength={255} value={form.description} onChange={(e) => set({ description: e.target.value })} /></Field>}
      </div>
      {error && <p role="alert" className="mt-3 text-loss">{error}</p>}
      <div className="mt-5 flex gap-3"><button className="ctl ctl-main" disabled={busy}>Add payment</button><button type="button" className="ctl" onClick={onCancel}>Cancel</button></div>
    </form>
  )
}

/** Tax already paid towards the year. The employer's TDS on salary does not belong here: salary is not in the estimate. */

/** Tax the person paid themselves, with a challan; the rest others took (TDS, TCS). */
const ownPayment = (kind: string) => kind === 'ADVANCE' || kind === 'SELF_ASSESSMENT'

export function Payments({ fy, memberId, payments, total, onChange }: {
  fy: string; memberId: number; payments: TaxPayment[]; total: number; onChange: () => void
}) {
  const { formatINR, hideAmounts } = usePrivateMoney()
  const [adding, setAdding] = useState(false)
  const [removing, setRemoving] = useState<number | null>(null)
  const [error, setError] = useState<string | null>(null)

  async function add(p: typeof EMPTY) {
    await api.tax.addPayment(fy, memberId, {
      kind: p.kind, amount_inr: Number(p.amount), paid_on: p.paid_on || null,
      // Only the field the form shows for this kind: a challan for tax paid, who took it for TDS and TCS.
      reference: ownPayment(p.kind) ? p.reference.trim() || null : null, description: ownPayment(p.kind) ? null : p.description.trim() || null,
    })
    setAdding(false)
    onChange()
  }

  async function remove(id: number) {
    try {
      await api.tax.deletePayment(id)
      setError(null)
      onChange()
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setRemoving(null)
    }
  }

  return (
    <section className="mt-12 max-w-[680px]">
      <div className="mb-1 flex items-baseline justify-between gap-4">
        <h2>Already paid</h2>
        <button className="lnk" aria-expanded={adding} onClick={() => setAdding(!adding)}>Add a payment</button>
      </div>
      <p className="mb-4 text-sm text-secondary">Leave out what your employer deducts from salary, because salary is not in the estimate.</p>
      {adding && <PaymentForm onSave={add} onCancel={() => setAdding(false)} />}
      {error && <p role="alert" className="mb-3 text-loss">{error}</p>}
      {payments.length === 0 ? <p className="text-secondary">Nothing recorded yet.</p> : (
        <>
          {payments.map((p) => (
            <div className="ln" key={p.id}>
              <span>
                {PAYMENT_KIND_LABELS[p.kind]}{p.description && `, ${hideAmounts(p.description)}`}
                <span className="block text-sm text-secondary">{[p.paid_on && formatDate(p.paid_on), p.reference && `Challan ${p.reference}`].filter(Boolean).join(', ')}</span>
              </span>
              <span className="whitespace-nowrap">
                {formatINR(p.amount_inr)}
                {removing === p.id
                  ? <><button className="lnk ml-4 text-loss!" onClick={() => remove(p.id)}>Remove it</button><button className="lnk ml-3" onClick={() => setRemoving(null)}>Keep</button></>
                  : <button className="lnk ml-4" aria-label={`Remove ${PAYMENT_KIND_LABELS[p.kind]} of ${formatINR(p.amount_inr)}`} onClick={() => setRemoving(p.id)}>Remove</button>}
              </span>
            </div>
          ))}
          <div className="ln ln-total"><span>Total</span><span>{formatINR(total)}</span></div>
        </>
      )}
    </section>
  )
}
