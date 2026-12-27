import { useState } from 'react'
import { api } from '@/api/endpoints'
import { ApiError } from '@/api/client'
import { Member, statementLabel } from '@/lib/labels'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { formatDate, formatDateTime, formatDayAgo } from '@/lib/format'
import type { ImportBatch, InboxFile } from '@/api/types'

/** Runs one request at a time and keeps its error next to what was clicked. */
function useAction(onDone: () => void, onConflict: () => void = () => {}) {
  const [busy, setBusy] = useState(false)
  const [problem, setProblem] = useState<string | null>(null)
  async function act(work: () => Promise<unknown>) {
    setBusy(true)
    setProblem(null)
    try {
      await work()
      onDone()
    } catch (e) {
      setProblem((e as Error).message)
      // The file changed since it was shown (new reasons, say): show it as it is now.
      if (e instanceof ApiError && e.status === 409) {
        onConflict()
        onDone()
      }
    } finally {
      setBusy(false)
    }
  }
  return { busy, problem, act }
}

export function WaitingFile({ file, owner, members, onDone }: { file: InboxFile; owner: string; members: Member[]; onDone: () => void }) {
  const [asking, setAsking] = useState<'save' | 'dismiss' | null>(null)
  const { busy, problem, act } = useAction(onDone, () => setAsking(null))
  const { hideAmounts } = usePrivateMoney()
  const [whose, setWhose] = useState('')
  const unknown = file.member_id === null
  const confirm = () => act(() => (asking === 'save' ? api.inbox.approve(file.id!, unknown ? Number(whose) : undefined) : api.inbox.dismiss(file.id!)))
  return (
    <div className="att-row">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0 flex-1 basis-80">
          <p><b>{statementLabel(file.kind)}</b> <span className="ml-1 text-sm text-secondary">{owner}</span></p>
          <ul>{file.reasons.map((r) => <li key={r}>{hideAmounts(r)}</li>)}</ul>
          <p className="break-words text-sm text-secondary">{file.filename}, received {formatDate(file.received_at ?? '')}</p>
        </div>
        <div className="flex flex-wrap gap-2">
          {unknown && (
            <select className="ctl" aria-label={`Whose file is ${file.filename}`} value={whose} onChange={(e) => setWhose(e.target.value)}>
              <option value="">Whose is it?</option>{members.map((m) => <option key={m.id} value={m.id}>{m.name}</option>)}
            </select>
          )}
          {/* A file of no kind the app reads cannot be saved; it can only be dismissed. */}
          {file.kind !== null && <button className="ctl" disabled={busy || (unknown && !whose)} onClick={() => setAsking('save')}>Save anyway</button>}
          <button className="ctl" disabled={busy} onClick={() => setAsking('dismiss')}>Dismiss</button>
        </div>
      </div>
      {asking && (
        <div className="mt-3 flex flex-wrap items-center gap-3">
          <span>{asking === 'save' ? 'Save it although something does not match? You can undo it below.' : 'Never offer this file again?'}</span>
          <button className="ctl ctl-main" disabled={busy} onClick={confirm}>{busy ? 'Working…' : asking === 'save' ? 'Yes, save' : 'Yes, dismiss'}</button>
          <button className="ctl" disabled={busy} onClick={() => setAsking(null)}>Cancel</button>
        </div>
      )}
      {problem && <p role="alert" className="mt-2 text-loss">{hideAmounts(problem)}</p>}
    </div>
  )
}

export function BatchRow({ batch, owner, onDone }: { batch: ImportBatch; owner: string; onDone: () => void }) {
  const { busy, problem, act } = useAction(onDone)
  const { hideAmounts } = usePrivateMoney()
  const [asking, setAsking] = useState(false)
  const rows = `${batch.changes} ${batch.changes === 1 ? 'row' : 'rows'}`
  const period = batch.period_start && batch.period_end ? `${formatDate(batch.period_start)} to ${formatDate(batch.period_end)}` : ''
  return (
    <tr>
      <td>
        <b className="font-medium">{statementLabel(batch.source)}</b><small>{[owner, period].filter(Boolean).join(', ')}</small>
        <small className="only-phone">{formatDayAgo(batch.created_at)}</small>
        {asking && <div className="mt-2 flex flex-wrap items-center gap-3"><span>Put {rows} back as before this import?</span>
          <button className="ctl ctl-main" disabled={busy} onClick={() => act(async () => { await api.imports.undo(batch.id); setAsking(false) })}>{busy ? 'Undoing…' : 'Yes, undo'}</button>
          <button className="ctl" disabled={busy} onClick={() => setAsking(false)}>Cancel</button></div>}
        {problem && <p role="alert" className="mt-2 text-loss">{hideAmounts(problem)}</p>}
      </td>
      <td className="only-wide whitespace-nowrap" title={batch.filename ?? undefined}>{formatDateTime(batch.created_at)}</td>
      <td className="whitespace-nowrap">{batch.inserted} added{batch.changes > batch.inserted && <small>{batch.changes} changed in all</small>}</td>
      <td className="whitespace-nowrap">{batch.undone_at ? <span className="text-secondary">Undone</span> : batch.changes > 0 && !asking && <button className="lnk" aria-label={`Undo ${statementLabel(batch.source)} of ${formatDate(batch.created_at)}`} onClick={() => setAsking(true)}>Undo</button>}</td>
    </tr>
  )
}
