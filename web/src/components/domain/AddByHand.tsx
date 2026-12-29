// Adding property or physical gold, the two things no statement brings.
import { useState } from 'react'
import { api } from '@/api/endpoints'
import { ConfirmedForm } from '@/components/ui/ConfirmedForm'
import { Field } from '@/components/ui/Field'
import { Link } from '@/components/ui/Link'
import { useConfirmed } from '@/hooks/useConfirmed'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { isoDate } from '@/lib/format'
import { assetHref } from '@/lib/labels'
import { TYPED_KINDS, goldEntry, propertyEntry } from '@/lib/typed'
import { useMembers } from '@/state/members'
import type { TypedKind } from '@/api/types'

function AddForm({ kind, onSaved, onCancel }: { kind: TypedKind; onSaved: (made: { id: number; name: string }) => void; onCancel: () => void }) {
  const today = isoDate(new Date())
  const { members, selectedMemberIds } = useMembers()
  const { formatINR, hideAmounts } = usePrivateMoney()
  const saving = useConfirmed()
  const [whose, setWhose] = useState(String(selectedMemberIds.length === 1 ? selectedMemberIds[0] : members[0]?.id ?? ''))
  const [name, setName] = useState('')
  const [bought, setBought] = useState('')
  const [paid, setPaid] = useState('')
  const [value, setValue] = useState('')
  const [valued, setValued] = useState(today)
  const [purity, setPurity] = useState('Gold22k')
  const [grams, setGrams] = useState('')
  const property = kind === 'REAL_ESTATE'
  const total = Number(grams) * Number(paid)

  async function save() {
    const what = { name: name.trim(), member_id: Number(whose), asset_type: kind, asset_class: kind }
    let made = { id: 0, name: '' }
    const ok = await saving.run(async (confirm) => {
      made = await api.assets.create(property
        ? { ...what, first_txn: propertyEntry(false, bought, Number(paid)), valuation: { date: valued, value_inr: Number(value) } }
        : { ...what, identifier: purity, first_txn: goldEntry(false, bought, Number(grams), Number(paid)) }, confirm)
    })
    if (ok) onSaved(made)
  }

  return (
    <ConfirmedForm label={property ? 'Add a property' : 'Add physical gold'} saving={saving} save="Save" onSave={() => void save()} onCancel={onCancel}>
      <Field label="Name">
        <input className="input" required pattern=".*\S.*" maxLength={200} autoComplete="off" placeholder={property ? 'Flat in Pune' : 'Gold coins'} value={name} onChange={(e) => setName(e.target.value)} />
      </Field>
      <Field label="Whose">
        <select className="input" value={whose} onChange={(e) => setWhose(e.target.value)}>
          {members.map((m) => <option key={m.id} value={m.id}>{hideAmounts(m.name)}</option>)}
        </select>
      </Field>
      {!property && (
        <>
          <Field label="Purity">
            <select className="input" value={purity} onChange={(e) => setPurity(e.target.value)}>
              <option value="Gold22k">22 carat, most jewellery</option>
              <option value="Gold24k">24 carat, coins and bars</option>
            </select>
          </Field>
          <Field label="Grams">
            <input className="input amount" type="number" min="0.001" step="any" required value={grams} onChange={(e) => setGrams(e.target.value)} />
          </Field>
        </>
      )}
      <Field label={property ? 'Price paid, ₹' : 'Price per gram, ₹'}
        hint={property ? 'With stamp duty and registration.' : total > 0 ? `${formatINR(total)} in all.` : undefined}>
        <input className="input amount" type="number" min="1" step="any" required value={paid} onChange={(e) => setPaid(e.target.value)} />
      </Field>
      <Field label="Bought on">
        <input className="input" type="date" required max={today} value={bought} onChange={(e) => setBought(e.target.value)} />
      </Field>
      {property && (
        <>
          <Field label="Worth now, ₹" hint="Your own estimate. You can update it at any time.">
            <input className="input amount" type="number" min="1" step="any" required value={value} onChange={(e) => setValue(e.target.value)} />
          </Field>
          <Field label="Valued on">
            <input className="input" type="date" required max={today} value={valued} onChange={(e) => setValued(e.target.value)} />
          </Field>
        </>
      )}
    </ConfirmedForm>
  )
}

export function AddByHand({ kinds = ['REAL_ESTATE', 'GOLD'] }: { kinds?: readonly TypedKind[] }) {
  const { members } = useMembers()
  const { hideAmounts } = usePrivateMoney()
  const [adding, setAdding] = useState<TypedKind | null>(null)
  const [made, setMade] = useState<{ id: number; name: string; kind: TypedKind } | null>(null)
  if (members.length === 0) return null
  return (
    <>
      {made && (
        <p role="status" className="mb-4">
          Added <Link href={assetHref(made.id)} className="lnk">{hideAmounts(made.name)}</Link>.
          {made.kind === 'GOLD' && ' Its value shows after the next price update.'}
        </p>
      )}
      {adding && kinds.includes(adding)
        ? <AddForm key={adding} kind={adding} onCancel={() => setAdding(null)} onSaved={(m) => { setMade({ ...m, kind: adding }); setAdding(null) }} />
        : (
          <div className="flex flex-wrap gap-2">
            {kinds.map((k) => <button key={k} type="button" className="ctl" onClick={() => { setMade(null); setAdding(k) }}>Add {k === 'REAL_ESTATE' ? 'a ' : ''}{TYPED_KINDS[k]}</button>)}
          </div>
        )}
    </>
  )
}
