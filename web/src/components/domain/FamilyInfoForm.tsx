import React, { useState } from 'react'
import type { Member } from '@/api/types'
import { CARD_KINDS } from '@/lib/familyInfoLabels'
import type { FamilyCard, FamilyCardCategory, FamilyCardInput } from '@/api/types'

interface Row { key: number; name: string; value: string }

export interface CardDraft {
  card?: FamilyCard             // when changing one
  category: FamilyCardCategory
  member_id: number | null
  label?: string
  fields?: Record<string, string>
}

interface Props {
  draft: CardDraft
  members: Member[]
  onSave: (input: FamilyCardInput, id?: number) => Promise<void>
  onDelete: (id: number) => Promise<void>
  onClose: () => void
}


let nextKey = 0
const row = (name = '', value = ''): Row => ({ key: nextKey++, name, value })

/** What is written stays; the usual fields of the kind follow, empty. */
function withUsualFields(rows: Row[], category: FamilyCardCategory): Row[] {
  const kept = rows.filter((r) => r.value.trim())
  const usual = CARD_KINDS[category].fields
    .filter((f) => !kept.some((r) => r.name.toLowerCase().includes(f.toLowerCase())))
    .map((f) => row(f))
  return [...kept, ...usual]
}

const rowsOf = (fields?: Record<string, string> | null) => Object.entries(fields ?? {}).map(([n, v]) => row(n, String(v)))

/** Add or change one card. Remount (key) per card. */
export function FamilyInfoForm({ draft, members, onSave, onDelete, onClose }: Props) {
  const { card } = draft
  const [category, setCategory] = useState(draft.category)
  const [memberId, setMemberId] = useState(draft.member_id)
  const [label, setLabel] = useState(card?.label ?? draft.label ?? '')
  const [rows, setRows] = useState<Row[]>(() => withUsualFields(rowsOf(card?.fields ?? draft.fields), draft.category))
  const [notes, setNotes] = useState(card?.notes ?? '')
  const [confirmDelete, setConfirmDelete] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const change = (key: number, part: Partial<Row>) => setRows(rows.map((r) => (r.key === key ? { ...r, ...part } : r)))

  const run = async (action: () => Promise<void>) => {
    setBusy(true)
    setError(null)
    try {
      await action()
      onClose()
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not save')
      setBusy(false)
    }
  }

  const submit = (e: React.FormEvent) => {
    e.preventDefault()
    const filled = rows.map((r) => ({ name: r.name.trim(), value: r.value.trim() })).filter((r) => r.value)
    if (!label.trim()) return setError('Give the card a name')
    if (filled.some((r) => !r.name)) return setError('Every detail needs a name on its left')
    if (new Set(filled.map((r) => r.name.toLowerCase())).size < filled.length) return setError('Two details have the same name')
    run(() => onSave({
      category,
      label: label.trim(),
      member_id: memberId,
      fields: Object.fromEntries(filled.map((r) => [r.name, r.value])),
      notes: notes.trim() || null,
    }, card?.id))
  }

  return (
    <div className="fixed inset-0 z-50 flex items-start justify-center overflow-y-auto bg-black/40 p-4 print:hidden"
         onKeyDown={(e) => { if (e.key === 'Escape' && !busy) onClose() }}>
      <form onSubmit={submit} role="dialog" aria-modal="true" aria-labelledby="family-form-title"
            className="my-8 w-full max-w-xl space-y-4 rounded-xl border border-border bg-card p-5 shadow-lg">
        <h2 id="family-form-title">{card ? `Edit ${card.label}` : 'Add a card'}</h2>
        <div className="grid gap-3 sm:grid-cols-2">
          <label className="space-y-1 text-sm text-secondary">
            <span>Kind</span>
            <select value={category} className="input" onChange={(e) => {
              const next = e.target.value as FamilyCardCategory
              setCategory(next)
              setRows(withUsualFields(rows, next))
            }}>
              {Object.entries(CARD_KINDS).map(([id, kind]) => <option key={id} value={id}>{kind.label}</option>)}
            </select>
          </label>
          <label className="space-y-1 text-sm text-secondary">
            <span>Whose</span>
            <select value={memberId ?? ''} className="input"
                    onChange={(e) => setMemberId(e.target.value ? Number(e.target.value) : null)}>
              <option value="">Shared</option>
              {members.map((m) => <option key={m.id} value={m.id}>{m.name}</option>)}
            </select>
          </label>
        </div>
        <label className="block space-y-1 text-sm text-secondary">
          <span>Name</span>
          <input autoFocus value={label} onChange={(e) => setLabel(e.target.value)} list="family-card-names" maxLength={255} className="input" />
          <datalist id="family-card-names">{CARD_KINDS[category].names.map((n) => <option key={n} value={n} />)}</datalist>
        </label>
        <fieldset className="space-y-2">
          <legend className="mb-1 text-sm text-secondary">Details. Leave out what you don&apos;t need, and never enter passwords or PINs.</legend>
          {rows.map((r) => (
            <div key={r.key} className="flex items-center gap-2">
              <input aria-label="Detail name" value={r.name} onChange={(e) => change(r.key, { name: e.target.value })}
                     className="input max-w-[38%]" />
              <input aria-label={r.name || 'Detail'} value={r.value} onChange={(e) => change(r.key, { value: e.target.value })}
                     autoComplete="off" className="input" />
              <button type="button" aria-label={`Remove ${r.name || 'detail'}`} onClick={() => setRows(rows.filter((x) => x.key !== r.key))}
                      className="px-2 text-xl text-secondary hover:text-loss">×</button>
            </div>
          ))}
          <button type="button" onClick={() => setRows([...rows, row()])} className="lnk">
            Add another detail
          </button>
        </fieldset>
        <label className="block space-y-1 text-sm text-secondary">
          <span>Notes</span>
          <textarea value={notes} onChange={(e) => setNotes(e.target.value)} rows={2} className="input" />
        </label>
        {error && <p role="alert" className="text-loss">{error}</p>}
        <div className="flex items-center gap-3">
          <button type="submit" disabled={busy} className="ctl ctl-main">
            {busy ? 'Saving…' : 'Save'}
          </button>
          <button type="button" onClick={onClose} disabled={busy} className="ctl">Cancel</button>
          {card && (confirmDelete ? (
            <span className="ml-auto flex items-center gap-2 text-sm text-secondary">
              Delete this card for good?
              <button type="button" disabled={busy} onClick={() => run(() => onDelete(card.id))} className="lnk text-loss!">Delete</button>
              <button type="button" onClick={() => setConfirmDelete(false)} className="lnk">Keep</button>
            </span>
          ) : (
            <button type="button" onClick={() => setConfirmDelete(true)} className="lnk ml-auto text-loss!">Delete</button>
          ))}
        </div>
      </form>
    </div>
  )
}
