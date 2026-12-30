import { useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { api } from '@/api/endpoints'
import { useImports } from '@/hooks/data'
import { useApi } from '@/hooks/useApi'
import { UPDATING_PRICES, useWork } from '@/state/work'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { useMembers } from '@/state/members'
import { statementLabel } from '@/lib/labels'
import { formatDate, formatDateTime } from '@/lib/format'
import { BatchRow, DismissedFiles, WaitingFile } from '@/components/domain/ImportRows'
import { DematGaps, dematNotes } from '@/components/domain/DematGaps'
import { IgnoredEmails } from '@/components/domain/IgnoredEmails'
import { MailboxNote, mailboxSet } from '@/components/domain/MailboxNote'
import { Link } from '@/components/ui/Link'
import { ErrorBanner } from '@/components/ui/ErrorBanner'
import { StartAtLogin } from '@/components/domain/StartAtLogin'
import { AskingPermission } from '@/components/domain/AskingPermission'
import { RowsSkeleton } from '@/components/ui/Skeleton'
import type { CheckResult, CorpActionsFetched, MissingStatement, PricesRefreshed, SummaryEmail } from '@/api/types'

function summary(r: CheckResult): string {
  const count = (s: string) => r.files.filter((f) => f.status === s).length
  const parts = [`${count('saved')} saved`, `${count('matched')} already in the tracker`, `${count('waiting')} waiting`]
  if (r.ignored) parts.push(`${r.ignored} other ${r.ignored === 1 ? 'email' : 'emails'} ignored`)
  return `Check finished: ${parts.join(', ')}.`
}

/** What came of the last summary email. */
function EmailNote({ email: { at, outcome } }: { email: SummaryEmail }) {
  if (outcome === 'no_address') {
    return <p>No summary email was sent, because no one has an address for it. <Link href="/imports/mailbox" className="lnk ml-1">Add one</Link></p>
  }
  if ('sent_to' in outcome) return <p>Summary email sent to {outcome.sent_to} {formatDateTime(at)}.</p>
  return <p className="text-warn">The summary email could not be sent {formatDateTime(at)}: {outcome.not_sent}</p>
}

function pricesSummary(r: PricesRefreshed): string {
  const updated = `${r.refreshed} ${r.refreshed === 1 ? 'price' : 'prices'} updated.`
  if (!r.failed) return updated
  return `${updated} ${r.failed} could not be fetched and ${r.failed === 1 ? 'keeps its' : 'keep their'} last price.`
}

function corpSummary(r: CorpActionsFetched): string {
  const parts = ([[r.bonus_created, 'bonus', 'bonuses'], [r.split_applied, 'split', 'splits'], [r.dividend_created + r.dividend_updated, 'dividend', 'dividends']] as const)
    .filter(([n]) => n > 0).map(([n, one, many]) => `${n} ${n === 1 ? one : many}`)
  return parts.length ? `Added or updated: ${parts.join(', ')}.` : 'No new bonuses, splits or dividends were found.'
}

const FETCHING_CORP_ACTIONS = {
  title: 'Fetching bonuses, splits and dividends',
  hint: 'The exchange is asked about each Indian share you hold or held. It can take a few minutes.',
}

const CHECKING = {
  title: 'Checking the mailbox',
  hint: 'Each new statement is opened and tried on a copy before it is saved. With many emails it can take a few minutes.',
}

export default function ImportsPage() {
  const { status, settings, settingsMessage, waiting, dismissed, recentFiles, missing, batches, batchesFailed, loading, error, reload } = useImports()
  const email = useApi(['inbox', 'summary-email'], (signal) => api.inbox.summaryEmail(signal), null)
  const client = useQueryClient()
  const { members } = useMembers()
  const { hideAmounts } = usePrivateMoney()
  const { running, run } = useWork()
  const [message, setMessage] = useState<string | null>(null)
  const [checked, setChecked] = useState<CheckResult | null>(null)
  const [problem, setProblem] = useState<string | null>(null)
  const name = (id: number | null) => members.find((m) => m.id === id)?.name ?? 'Owner not known'
  // The header's status follows by itself: every change here reloads the inbox's data.
  const changed = () => reload()

  async function checkNow() {
    setMessage(null)
    setChecked(null)
    setProblem(null)
    try {
      const result = await run(CHECKING, api.inbox.check)
      setMessage(summary(result))
      setChecked(result)
    } catch (e) {
      setProblem((e as Error).message)
    } finally {
      // A failed check is recorded too: the header's status shows it.
      void client.invalidateQueries({ queryKey: ['inbox'] })
      changed()
    }
  }

  async function updatePrices() {
    setMessage(null)
    setProblem(null)
    try {
      setMessage(pricesSummary(await run(UPDATING_PRICES, api.prices.refresh)))
    } catch (e) {
      setProblem((e as Error).message)
    } finally {
      // A failed update is recorded too: the page and the header's status show it.
      void client.invalidateQueries({ queryKey: ['inbox'] })
    }
  }

  async function fetchCorpActions() {
    setMessage(null)
    setProblem(null)
    try {
      setMessage(corpSummary(await run(FETCHING_CORP_ACTIONS, api.corpActions.fetch)))
      await client.invalidateQueries()
    } catch (e) {
      setProblem((e as Error).message)
    }
  }

  async function later(m: MissingStatement) {
    try {
      const { hidden_until } = await api.inbox.remindLater(m.member_id, m.kind)
      setProblem(null)
      setMessage(`The reminder for ${statementLabel(m.kind)} (${name(m.member_id)}) is back on ${formatDate(hidden_until)}.`)
      changed()
    } catch (e) {
      setProblem((e as Error).message)
    }
  }

  // What the demat statement differs on has its own place above.
  const notes = recentFiles.map((f) => ({ ...f, reasons: f.reasons.filter((r) => !dematNotes(f).includes(r)) })).filter((f) => f.reasons.length > 0).slice(0, 10)
  return (
    <div className="wrap pt-8">
      <h1>Imports</h1>
      {error && <div className="mt-6"><ErrorBanner message={error} onRetry={reload} /></div>}
      {loading ? <div className="mt-6"><AskingPermission /><RowsSkeleton /></div> : status && (
        <>
          <div className="mt-2 text-secondary">
            <p>
              Last mailbox check {formatDateTime(status.statements.last_ok)}. {status.enabled ? `Next check ${formatDate(status.statements.next)}.` : 'Automatic checks are off for this server.'}{' '}
              <button className="lnk ml-1" onClick={checkNow} disabled={running !== null}>Check now</button>
            </p>
            {email.data && <EmailNote email={email.data} />}
            <p>
              Prices updated {formatDateTime(status.prices.last_ok)}.{' '}
              <button className="lnk ml-1" onClick={updatePrices} disabled={running !== null}>Update now</button>
            </p>
            <p>
              {status.backup.last_ok ? <>Backed up {formatDateTime(status.backup.last_ok)}.</> : 'Never backed up.'}{' '}
              <Link href="/imports/backup" className="lnk ml-1">Backup</Link>
            </p>
            <p>
              Bonuses, splits and dividends of your Indian shares are added when you import their trades{status.enabled && ', and after each automatic mailbox check'}.{' '}
              <button className="lnk ml-1" onClick={fetchCorpActions} disabled={running !== null}>Fetch them now</button>
            </p>
            <p><Link href="/setup" className="lnk">Set up people and past statements</Link></p>
            {mailboxSet(settings) && <p><Link href="/imports/mailbox" className="lnk">Statements by email settings</Link></p>}
            {status.statements.last_error && <p className="text-warn">The last check failed: {status.statements.last_error}</p>}
            {status.backup.last_error && <p className="text-warn">The last backup failed: {status.backup.last_error}</p>}
            {status.prices.last_error && <p className="text-warn">The last price update failed: {status.prices.last_error}</p>}
            <StartAtLogin />
          </div>
          <MailboxNote settings={settings} settingsMessage={settingsMessage} />
          {message && <p role="status" className="mt-4 rounded-xl border border-border bg-card px-4 py-3">{message}</p>}
          {checked && <IgnoredEmails result={checked} />}
          {problem && <p role="alert" className="mt-4 rounded-xl border border-loss/30 bg-loss-subtle px-4 py-3 text-loss">{problem}</p>}

          {waiting.length > 0 ? (
            <section className="att mt-8">
              <h2 className="mb-3">Waiting for you</h2>
              {waiting.map((f) => <WaitingFile key={f.id} file={f} owner={name(f.member_id)} members={members} onDone={changed} />)}
            </section>
          ) : <p className="mt-8">No statement is waiting for you.</p>}
          <DematGaps files={recentFiles} />
          <DismissedFiles files={dismissed} ownerOf={name} onDone={changed} />

          {missing.length > 0 && (
            <section className="mt-12">
              <h2 className="mb-3">Not received</h2>
              {missing.map((m) => (
                <div className="ln" key={`${m.member_id}-${m.kind}`}>
                  <span><b className="font-medium">{statementLabel(m.kind)}</b> <span className="ml-1 text-sm text-secondary">{name(m.member_id)}</span><span className="block text-sm text-secondary">Usually monthly. The last one came on {formatDate(m.last_received)}.</span></span>
                  <button className="lnk" onClick={() => later(m)}>Remind me next month</button>
                </div>
              ))}
            </section>
          )}

          <section className="mt-12">
            <h2 className="mb-4">Recent imports</h2>
            {batchesFailed ? null : batches.length === 0 ? <p className="text-secondary">No imports yet.</p> : (
              <table className="tbl">
                <thead><tr><th>Statement</th><th className="only-wide">When</th><th>Rows</th><th><span className="sr-only">Undo</span></th></tr></thead>
                <tbody>{batches.slice(0, 20).map((b) => <BatchRow key={b.id} batch={b} owner={name(b.member_id)} onDone={changed} />)}</tbody>
              </table>
            )}
          </section>

          {notes.length > 0 && (
            <section className="mt-12">
              <h2 className="mb-3">Saved, with a note</h2>
              {notes.map((f) => (
                <div className="border-t border-border py-3.5" key={f.id}>
                  <p><b className="font-medium">{statementLabel(f.kind)}</b> <span className="ml-1 text-sm text-secondary">{name(f.member_id)}, {f.filename}</span></p>
                  <ul className="mt-1 text-sm text-secondary">{f.reasons.map((r) => <li key={r}>{hideAmounts(r)}</li>)}</ul>
                </div>
              ))}
            </section>
          )}
        </>
      )}
    </div>
  )
}
