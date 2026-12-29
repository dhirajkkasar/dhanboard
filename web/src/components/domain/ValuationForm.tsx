import { useState } from 'react'
import { api } from '@/api/endpoints'
import { isoDate } from '@/lib/format'
import { ConfirmedForm } from '@/components/ui/ConfirmedForm'
import { Field } from '@/components/ui/Field'
import { useConfirmed } from '@/hooks/useConfirmed'

/** A new value for a holding that nobody else prices. */
export function ValuationForm({ assetId, onSaved, onCancel }: { assetId: number; onSaved: () => void; onCancel: () => void }) {
  const today = isoDate(new Date())
  const [value, setValue] = useState('')
  const [date, setDate] = useState(today)
  const saving = useConfirmed()

  async function save() {
    if (await saving.run((confirm) => api.valuations.create(assetId, { date, value_inr: Number(value) }, confirm))) onSaved()
  }

  return (
    <ConfirmedForm saving={saving} save="Save value" onSave={() => void save()} onCancel={onCancel}>
      <Field label="Value, ₹">
        <input className="input amount" type="number" min="1" step="any" required value={value} onChange={(e) => setValue(e.target.value)} />
      </Field>
      <Field label="Valued on">
        <input className="input" type="date" required max={today} value={date} onChange={(e) => setDate(e.target.value)} />
      </Field>
    </ConfirmedForm>
  )
}
