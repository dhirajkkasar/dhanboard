import { Said } from '@/components/ui/Said'
import { Suspense, useState } from 'react'
import type { ItrReturnPage } from '@/api/types'
import { api } from '@/api/endpoints'
import { Download } from '@/components/ui/Download'
import { useItrReturns, useItrYears, useStoredReturn } from '@/hooks/useItrReturn'
import { useTaxPerson } from '@/hooks/data'
import { lastCompletedFy } from '@/lib/fy'
import { FileButton } from '@/components/ui/FileButton'
import {  } from '@/components/domain/itr/fields'
import { ReturnSteps } from '@/components/domain/itr/ReturnSteps'
import { NoPerson, TaxHeader } from '@/components/domain/tax/TaxHeader'
import { ErrorBanner } from '@/components/ui/ErrorBanner'
import { RowsSkeleton } from '@/components/ui/Skeleton'

const importFiled = async (memberId: number, file: File) => {
  const result = await api.itr.importFiled(memberId, file)
  return [`Read the filed return for assessment year ${result.ay_label}. Its details and losses carry into the next year.`, ...result.warnings]
}

function OpenReturn({ id, onFiled, onWorkedOut }: { id: number; onFiled: (file: File) => Promise<string[]>; onWorkedOut: () => void }) {
  const { data, loading, error, reload } = useStoredReturn(id)
  // The steps copy the return once and keep their own edits: a later reload of it (after a
  // change elsewhere) does not reach them, and does not close them if it fails.
  const [opened, setOpened] = useState<ItrReturnPage | null>(null)
  if (!opened && data) setOpened(data)
  const shown = opened ?? data
  if (!shown) {
    if (error) return <ErrorBanner message={error} onRetry={reload} />
    return loading ? <RowsSkeleton rows={6} /> : null
  }
  // A stored return the server cannot read: say so, rather than open empty steps over it.
  if (shown.input === null) return <ErrorBanner message={shown.input_message ?? 'This return cannot be read.'} onRetry={() => { setOpened(null); reload() }} />
  return <ReturnSteps key={id} record={{ ...shown, input: shown.input }} onFiled={onFiled} onWorkedOut={onWorkedOut} />
}

function Returns({ memberId, isHuf }: { memberId: number; isHuf: boolean }) {
  const { data: years } = useItrYears()
  const { data: returns, loading, error, reload } = useItrReturns(memberId)
  const [chosen, setChosen] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [notes, setNotes] = useState<string[]>([])
  const [problem, setProblem] = useState<string | null>(null)

  // Only a year that has ended can be filed; the last one is what people come for. Returns begun earlier stay reachable
  const ended = years.filter((y) => y <= lastCompletedFy()).sort().reverse()
  const fallback = ended[0] ?? lastCompletedFy()
  const offered = [...new Set([...ended, ...returns.map((r) => r.fy_label), fallback])].sort().reverse()
  const fy = chosen ?? fallback
  const ofYear = returns.filter((r) => r.fy_label === fy)       // the filed return first, then what revises it
  const record = ofYear.at(-1)
  const first = ofYear.length > 1 ? ofYear[0] : null

  async function act(work: () => Promise<void>) {
    setBusy(true)
    setProblem(null)
    try {
      await work()
      reload()
    } catch (e) {
      setProblem((e as Error).message)
    } finally {
      setBusy(false)
    }
  }

  /** From inside an open return: when it is this very year, the return is filed now and the steps close. */
  async function addFiled(file: File) {
    const read = await importFiled(memberId, file)
    setNotes(read)
    reload()
    return read
  }
  const filedButton = (text: string) => <FileButton text={text} accept="application/json,.json" disabled={busy} onFiles={(files) => act(async () => { await addFiled(files[0]) })} />

  return (
    <>
      <div className="mb-7 flex flex-wrap items-center justify-between gap-4">
        <div>
          <h2>Return for {fy}</h2>
          <p className="mt-1 text-secondary">{!record ? 'Not started' : record.status === 'filed' ? 'Filed' : record.form_type === 'ITR1' ? 'ITR-1' : 'ITR-2'}{first && <>, revising the filed one. <Download className="lnk" path={`/itr/returns/${first.id}/json`} fallback="itr.json">Download the filed one</Download></>}</p>
        </div>
        <label className="ctl"><span className="text-secondary">Year</span>
          <select className="bg-card" value={fy} onChange={(e) => { setChosen(e.target.value); setNotes([]); setProblem(null) }}>{offered.map((y) => <option key={y}>{y}</option>)}</select>
        </label>
      </div>
      {error ? <ErrorBanner message={error} onRetry={reload} /> : loading && returns.length === 0 ? <RowsSkeleton /> : record?.status === 'filed' ? (
        <div className="max-w-[680px] rounded-xl border border-border bg-card p-6">
          <p className="mb-4">This return is filed. Its losses and details carry into the next year. Revising makes a copy and leaves this one as it is.</p>
          <div className="flex flex-wrap gap-3"><Download className="ctl" path={`/itr/returns/${record.id}/json`} fallback="itr.json">Download the filed return</Download><button className="ctl" disabled={busy} onClick={() => act(async () => { await api.itr.revise(record.id) })}>Revise it</button>{filedButton('Add a revision already filed')}</div>
        </div>
      ) : record ? <OpenReturn key={record.id} id={record.id} onFiled={addFiled} onWorkedOut={reload} /> : (
        <div className="max-w-[680px] rounded-xl border border-border bg-card p-6">
          <h3>{isHuf ? 'Nothing started yet' : 'Start with the pre-filled file'}</h3>
          <p className="mb-5 mt-1.5">Gains, interest and dividends come from the tracker. The department&apos;s pre-filled file brings most of the rest.</p>
          <div className="flex flex-wrap gap-3">
            <button className="ctl ctl-main" disabled={busy} onClick={() => act(async () => { await api.itr.prepare(memberId, fy) })}>Start return</button>
            {filedButton('Add a return already filed')}
          </div>
        </div>
      )}
      {problem && <p role="alert" className="mt-4 text-loss"><Said text={problem} /></p>}
      {notes.length > 0 && (!record || record.status === 'filed') && <ul role="status" className="mt-4 space-y-1">{notes.map((n) => <li key={n}><Said text={n} /></li>)}</ul>}
    </>
  )
}

function ItrContent() {
  const { members, person, setPerson } = useTaxPerson()
  return (
    <>
      <TaxHeader tab="return" members={members} person={person} onPerson={setPerson} />
      {person ? <Returns key={person.id} memberId={person.id} isHuf={person.pan?.[3]?.toUpperCase() === 'H'} /> : <NoPerson />}
    </>
  )
}

export default function ItrPage() {
  return <div className="wrap pt-8"><Suspense fallback={<RowsSkeleton />}><ItrContent /></Suspense></div>
}
