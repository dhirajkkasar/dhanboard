// Buying more of, or selling, property or physical gold; and correcting such an entry.
import { useState } from 'react'
import { api } from '@/api/endpoints'
import { ConfirmedForm } from '@/components/ui/ConfirmedForm'
import { Field } from '@/components/ui/Field'
import { useConfirmed } from '@/hooks/useConfirmed'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { formatUnits, isoDate } from '@/lib/format'
import { goldEntry, propertyEntry } from '@/lib/typed'
import type { Asset, Transaction } from '@/api/types'

const SALES = new Set<Transaction['type']>(['SELL', 'WITHDRAWAL', 'REDEMPTION'])
const text = (n: number | null | undefined) => (n == null ? '' : String(n))

export function TypedEntryForm({ asset, sale: selling = false, entry, held, onSaved, onCancel }: {
  asset: Asset; sale?: boolean; entry?: Transaction; held?: number | null; onSaved: () => void; onCancel: () => void
}) {
  const today = isoDate(new Date())
  const { formatINR } = usePrivateMoney()
  const saving = useConfirmed()
  const gold = asset.asset_type === 'GOLD'
  const sale = entry ? SALES.has(entry.type) : selling
  const [date, setDate] = useState(entry?.date ?? today)
  const [grams, setGrams] = useState(text(entry?.units))
  const [amount, setAmount] = useState(text(gold ? entry?.price_per_unit : entry && Math.abs(entry.amount_inr)))
  const total = Number(grams) * Number(amount)
  // A sale being corrected gives its own grams back first.
  const most = sale && held != null ? held + (entry?.units ?? 0) : undefined

  async function save() {
    const made = gold ? goldEntry(sale, date, Number(grams), Number(amount)) : propertyEntry(sale, date, Number(amount))
    const ok = await saving.run((confirm) => (entry
      ? api.assets.changeEntry(asset.id, entry.id, { ...made, type: entry.type }, confirm)
      : api.assets.addEntry(asset.id, made, confirm)))
    if (ok) onSaved()
  }

  const label = entry ? 'Correct this entry' : sale ? 'Record a sale' : gold ? 'Record a purchase' : 'Record money spent on it'
  return (
    <ConfirmedForm label={label} saving={saving} save="Save" onSave={() => void save()} onCancel={onCancel}>
      {gold && (
        <Field label="Grams" hint={most === undefined ? undefined : `You have ${formatUnits(most)}.`}>
          <input className="input amount" type="number" min="0.001" max={most} step="any" required value={grams} onChange={(e) => setGrams(e.target.value)} />
        </Field>
      )}
      <Field label={gold ? 'Price per gram, ₹' : sale ? 'Sold for, ₹' : 'Amount, ₹'}
        hint={gold ? (total > 0 ? `${formatINR(total)} in all.` : undefined) : sale ? 'All of it: a part sale is not supported.' : 'An instalment, or work that adds to its cost.'}>
        <input className="input amount" type="number" min="1" step="any" required value={amount} onChange={(e) => setAmount(e.target.value)} />
      </Field>
      <Field label={sale ? 'Sold on' : 'Paid on'}>
        <input className="input" type="date" required max={today} value={date} onChange={(e) => setDate(e.target.value)} />
      </Field>
    </ConfirmedForm>
  )
}
