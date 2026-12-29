// Statement files brought in by hand: each is told by its content, previewed, and saved only
// when the person says so. Used once for the past; later statements come by email.
import { useRef, useState, type FormEvent, type ReactNode } from 'react'
import { api } from '@/api/endpoints'
import { ApiError } from '@/api/client'
import type { ChosenPreview, ImportCommitted } from '@/api/types'
import { useMembers } from '@/state/members'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { statementLabel } from '@/lib/labels'
import { formatDate } from '@/lib/format'
import { Field } from '@/components/ui/Field'
import { FileButton } from '@/components/ui/FileButton'

type State =
  | { is: 'waiting' }
  | { is: 'reading' }
  | { is: 'asking'; what: 'password' | 'share'; message: string }
  | { is: 'read'; found: ChosenPreview; problem?: string }
  | { is: 'saving'; found: ChosenPreview }
  | { is: 'saved'; found: ChosenPreview; done: ImportCommitted }
  | { is: 'failed'; message: string }

interface Item { id: number; file: File; memberId: number; state: State }

const SHOWN = 5

export function AddStatements() {
  const { members } = useMembers()
  const { hideAmounts } = usePrivateMoney()
  const [whose, setWhose] = useState<number | null>(null)
  const [items, setItems] = useState<Item[]>([])
  const nextId = useRef(1)
  const memberId = members.some((m) => m.id === whose) ? whose! : members[0]?.id
  const reading = items.some((i) => i.state.is === 'waiting' || i.state.is === 'reading')

  const put = (id: number, state: State) => setItems((all) => all.map((i) => (i.id === id ? { ...i, state } : i)))

  async function read(item: Item, typed: { password?: string; share?: string } = {}) {
    put(item.id, { is: 'reading' })
    try {
      put(item.id, { is: 'read', found: await api.imports.read(item.file, item.memberId, typed) })
    } catch (e) {
      const code = e instanceof ApiError ? e.code : undefined
      const message = (e as Error).message
      if (code === 'PASSWORD_NEEDED') put(item.id, { is: 'asking', what: 'password', message })
      else if (code === 'SHARE_NEEDED') put(item.id, { is: 'asking', what: 'share', message })
      else put(item.id, { is: 'failed', message })
    }
  }

  async function choose(files: File[]) {
    if (memberId === undefined) return
    const added = files.map((file): Item => ({ id: nextId.current++, file, memberId, state: { is: 'waiting' } }))
    setItems((all) => [...all, ...added])
    // One at a time: each is tried on a copy of the data.
    for (const item of added) await read(item)
  }

  async function save(item: Item, found: ChosenPreview) {
    put(item.id, { is: 'saving', found })
    try {
      put(item.id, { is: 'saved', found, done: await api.imports.commit(found.preview_id, found.risks.length > 0) })
    } catch (e) {
      // A preview is kept for a short while only: read the file again when it is gone.
      if (e instanceof ApiError && e.status === 404) return read(item)
      put(item.id, { is: 'read', found, problem: (e as Error).message })
    }
  }

  return (
    <>
      <div className="flex flex-wrap items-end gap-3">
        {members.length > 1 && (
          <Field label="Whose statements?">
            <select className="ctl" value={memberId} onChange={(e) => setWhose(Number(e.target.value))}>
              {members.map((m) => <option key={m.id} value={m.id}>{hideAmounts(m.name)}</option>)}
            </select>
          </Field>
        )}
        <FileButton text={reading ? 'Reading…' : 'Choose files'} accept=".pdf,.csv,.txt" multiple disabled={reading || memberId === undefined} onFiles={(f) => void choose(f)} />
      </div>
      {items.length > 0 && (
        <ul aria-label="Files chosen" className="mt-6">
          {items.map((item) => (
            <li key={item.id} className="att-row">
              <p className="break-words">
                <b>{'found' in item.state ? statementLabel(item.state.found.kind) : hideAmounts(item.file.name)}</b>{' '}
                <span className="ml-1 text-sm text-secondary">
                  {[members.length > 1 && hideAmounts(members.find((m) => m.id === item.memberId)?.name ?? ''), 'found' in item.state && hideAmounts(item.file.name)].filter(Boolean).join(', ')}
                </span>
              </p>
              <Row state={item.state} onTyped={(typed) => void read(item, typed)} onRetry={() => void read(item)}
                onSave={(found) => void save(item, found)} onRemove={() => setItems((all) => all.filter((i) => i.id !== item.id))} />
            </li>
          ))}
        </ul>
      )}
    </>
  )
}

function Row({ state, onTyped, onRetry, onSave, onRemove }: {
  state: State
  onTyped: (typed: { password?: string; share?: string }) => void
  onRetry: () => void
  onSave: (found: ChosenPreview) => void
  onRemove: () => void
}) {
  const { hideAmounts } = usePrivateMoney()
  const remove = <button type="button" className="ctl" onClick={onRemove}>Remove</button>
  switch (state.is) {
    case 'waiting':
      return <p className="text-secondary">Waiting</p>
    case 'reading':
      return <p role="status" className="text-secondary">Reading…</p>
    case 'asking':
      return <Ask key={state.what} what={state.what} message={state.message} onTyped={onTyped} onRemove={onRemove} />
    case 'failed':
      return (
        <>
          <p role="alert" className="text-loss">{hideAmounts(state.message)}</p>
          <div className="mt-3 flex flex-wrap gap-2"><button type="button" className="ctl" onClick={onRetry}>Try again</button>{remove}</div>
        </>
      )
    case 'saved':
      return (
        <>
          <p role="status">Saved: {state.done.inserted.toLocaleString('en-IN')} new, {state.done.skipped.toLocaleString('en-IN')} already here.</p>
          {state.done.errors.length > 0 && <ul className="text-loss">{state.done.errors.map((e) => <li key={e}>{hideAmounts(e)}</li>)}</ul>}
        </>
      )
    default:
      return <Found found={state.found} saving={state.is === 'saving'} problem={state.is === 'read' ? state.problem : undefined} onSave={() => onSave(state.found)} onRetry={onRetry} remove={remove} />
  }
}

function Ask({ what, message, onTyped, onRemove }: {
  what: 'password' | 'share'; message: string; onTyped: (typed: { password?: string; share?: string }) => void; onRemove: () => void
}) {
  const [text, setText] = useState('')
  function send(e: FormEvent) {
    e.preventDefault()
    if (text.trim() !== '') onTyped(what === 'password' ? { password: text } : { share: text.trim() })
  }
  return (
    <form onSubmit={send} autoComplete="off" className="mt-1">
      <p role="status">{message}</p>
      <div className="mt-3 flex flex-wrap items-end gap-2">
        {what === 'password' ? (
          <Field label="PDF password" hint="Used once to open this file. It is not kept.">
            <input type="password" className="input" autoComplete="off" maxLength={128} value={text} onChange={(e) => setText(e.target.value)} />
          </Field>
        ) : (
          <Field label="Share symbol">
            <input className="input uppercase" autoComplete="off" autoCapitalize="characters" spellCheck={false} maxLength={20} value={text} onChange={(e) => setText(e.target.value)} />
          </Field>
        )}
        <button className="ctl ctl-main">Open</button>
        <button type="button" className="ctl" onClick={onRemove}>Remove</button>
      </div>
    </form>
  )
}

function Found({ found, saving, problem, onSave, onRetry, remove }: {
  found: ChosenPreview; saving: boolean; problem?: string; onSave: () => void; onRetry: () => void; remove: ReactNode
}) {
  const { hideAmounts, formatINR } = usePrivateMoney()
  const fresh = found.transactions.filter((t) => !t.is_duplicate)
  const nothing = found.new_count === 0 && found.risks.length === 0
  return (
    <>
      <p>{found.new_count === 0 && found.duplicate_count > 0 ? 'Everything in it is already here.' : `${found.new_count.toLocaleString('en-IN')} new, ${found.duplicate_count.toLocaleString('en-IN')} already here`}</p>
      {fresh.length > 0 && (
        <ul className="mt-2 max-w-2xl text-sm">
          {fresh.slice(0, SHOWN).map((t) => (
            <li key={t.txn_id} className="flex justify-between gap-4 py-1">
              <span className="min-w-0 break-words">{formatDate(t.date)} {t.asset_name}</span>
              <span className="shrink-0">{formatINR(Math.abs(t.amount_inr))}</span>
            </li>
          ))}
          {fresh.length > SHOWN && <li className="py-1 text-secondary">and {(fresh.length - SHOWN).toLocaleString('en-IN')} more</li>}
        </ul>
      )}
      {[...found.warnings, ...found.notes].length > 0 && <ul className="mt-2 text-sm text-secondary">{[...new Set([...found.warnings, ...found.notes])].map((n) => <li key={n}>{hideAmounts(n)}</li>)}</ul>}
      {found.risks.length > 0 && (
        <div className="mt-2">
          <p className="font-medium">Something does not match:</p>
          <ul className="text-loss">{found.risks.map((r) => <li key={r}>{hideAmounts(r)}</li>)}</ul>
        </div>
      )}
      {problem && <p role="alert" className="mt-2 text-loss">{hideAmounts(problem)}</p>}
      <div className="mt-3 flex flex-wrap gap-2">
        {!nothing && <button type="button" className={found.risks.length > 0 ? 'ctl' : 'ctl ctl-main'} disabled={saving} onClick={onSave}>{saving ? 'Saving…' : found.risks.length > 0 ? 'Save anyway' : 'Save'}</button>}
        {/* An older file saved since can settle it. */}
        {!saving && found.risks.length > 0 && <button type="button" className="ctl" onClick={onRetry}>Check again</button>}
        {!saving && remove}
      </div>
    </>
  )
}
