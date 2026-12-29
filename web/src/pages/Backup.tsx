// Copies of the database: where they go, chosen from the folders found on this computer, and a
// copy now. A path is never typed or sent: the server offers the places, and refuses others.
import { useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { api } from '@/api/endpoints'
import type { BackupStatus } from '@/api/types'
import { ErrorBanner } from '@/components/ui/ErrorBanner'
import { Link } from '@/components/ui/Link'
import { RowsSkeleton } from '@/components/ui/Skeleton'
import { useImports } from '@/hooks/data'
import { useApi } from '@/hooks/useApi'
import { formatDateTime } from '@/lib/format'
import { useWork } from '@/state/work'

const BACKING_UP = { title: 'Backing up', hint: 'A copy of everything in Dhanboard is being written.' }

/** Kept on this computer only: lost with it. */
const ONLY_HERE = 'documents'

export default function BackupPage() {
  const { data, loading, error, reload } = useApi<BackupStatus | null>(['backup'], (signal) => api.backup.status(signal), null)
  const { status: jobs } = useImports()
  const client = useQueryClient()
  const { running, run } = useWork()
  const [message, setMessage] = useState<string | null>(null)
  const [problem, setProblem] = useState<string | null>(null)
  const [signInAt, setSignInAt] = useState<string | null>(null)

  async function attempt(work: () => Promise<void>) {
    setMessage(null)
    setProblem(null)
    try {
      await work()
    } catch (e) {
      setProblem((e as Error).message)
    } finally {
      reload()
      void client.invalidateQueries({ queryKey: ['inbox'] })
    }
  }
  const choose = (key: string) => attempt(async () => {
    setSignInAt(null)
    await api.backup.choose(key)
  })
  const backUp = () => attempt(async () => {
    const { folder, name } = await run(BACKING_UP, api.backup.now)
    setMessage(`Backed up to ${folder}, as ${name}.`)
  })
  const signIn = () => attempt(async () => setSignInAt((await api.backup.signIn()).url))

  const places = data?.places ?? []
  const gone = data?.chosen !== undefined && !places.some((p) => p.key === data.chosen)
  const ready = data !== null && data.configured && data.signed_in && !gone
  const needsSignIn = data !== null && data.place === 'google_drive' && data.configured && !data.signed_in
  return (
    <div className="wrap pt-8">
      <p className="text-sm"><Link href="/imports" className="lnk">Imports</Link></p>
      <h1>Backup</h1>
      <p className="mt-2 max-w-2xl text-secondary">
        Everything in Dhanboard is in one file on this computer. Keep copies somewhere else too, so that a lost or broken computer does not take it along.
      </p>
      {data?.database && <p className="mt-2 max-w-2xl text-secondary">Your data is in <span className="font-medium break-words text-primary">{data.database}</span></p>}
      {error && <div className="mt-6"><ErrorBanner message={error} onRetry={reload} /></div>}
      {loading ? <div className="mt-6"><RowsSkeleton rows={3} /></div> : data && (
        <div className="max-w-2xl">
          {places.length > 0 ? (
            <fieldset className="mt-8">
              <legend className="mb-2 text-lg font-medium">Where to keep the copies</legend>
              {places.map((p) => (
                <label key={p.key} className="flex cursor-pointer items-start gap-3 border-t border-border py-3">
                  <input type="radio" name="backup-place" className="mt-1.5 accent-primary" checked={data.chosen === p.key} onChange={() => void choose(p.key)} />
                  <span className="min-w-0">
                    <span className="font-medium">{p.name}</span>
                    <span className="block text-sm break-words text-secondary">{p.folder}</span>
                  </span>
                </label>
              ))}
              <p className="border-t border-border pt-3 text-sm text-secondary">
                Dropbox, OneDrive and Google Drive are listed once their own app is installed on this computer. Restart Dhanboard after installing one.
              </p>
            </fieldset>
          ) : data.configured && <p className="mt-8">Copies go to <span className="font-medium break-words">{data.folder}</span>, as set in the server’s settings.</p>}
          {data.chosen === ONLY_HERE && <p role="note" className="mt-4 rounded-xl border border-warn/40 bg-gold-subtle px-4 py-3">This folder is on the same computer. Unless something else copies it, choose a place that is kept online.</p>}
          {gone && <p role="alert" className="mt-4 text-loss">The place chosen before is no longer on this computer. Choose another.</p>}
          {ready && data.message && <p role="alert" className="mt-4 text-loss">{data.message}</p>}
          {needsSignIn && (
            <p className="mt-4">
              {signInAt
                ? <>Continue at Google, then come back and press Back up now. <a className="lnk" href={signInAt} target="_blank" rel="noreferrer">Open Google’s sign-in</a></>
                : <button className="ctl" onClick={() => void signIn()}>Sign in to Google Drive</button>}
            </p>
          )}
          <p className="mt-6">
            <button className="ctl ctl-main" disabled={running !== null || !(ready || signInAt)} onClick={() => void backUp()}>Back up now</button>
          </p>
          {message && <p role="status" className="mt-4 rounded-xl border border-border bg-card px-4 py-3 break-words">{message}</p>}
          {problem && <p role="alert" className="mt-4 rounded-xl border border-loss/30 bg-loss-subtle px-4 py-3 text-loss">{problem}</p>}
          <div className="mt-6 space-y-1 text-sm text-secondary">
            {jobs && <p>{jobs.backup.last_ok ? `Last backed up ${formatDateTime(jobs.backup.last_ok)}.` : 'Never backed up.'}{jobs.enabled ? ' After that, a copy is made by itself when statements are imported.' : ' This server makes no copies by itself.'}</p>}
            <p>In a folder, the newest six copies are kept. A copy is not encrypted: anyone who can open the folder can read it.</p>
          </div>
        </div>
      )}
    </div>
  )
}
