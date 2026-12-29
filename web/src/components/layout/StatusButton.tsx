import { useState } from 'react'
import { Link } from '@tanstack/react-router'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { usePopover } from '@/components/ui/usePopover'
import { api } from '@/api/endpoints'
import { inboxQuery } from '@/api/queries'
import { useMembers } from '@/state/members'
import { useMoney } from '@/state/prefs'
import { statementLabel } from '@/lib/labels'
import { formatDate, formatDateTime, formatDayAgo } from '@/lib/format'
import { ApiError } from '@/api/client'
import { Spinner, UPDATING_PRICES, useWork } from '@/state/work'

/** How fresh the figures are, and how many statements wait for someone. */
export function StatusButton() {
  const { data: status, error } = useQuery(inboxQuery('waiting'))
  const { members } = useMembers()
  const { hideAmounts } = useMoney()
  const { open, setOpen, ref } = usePopover()
  const { running, run } = useWork()
  const client = useQueryClient()
  const [problem, setProblem] = useState<string | null>(null)

  async function updatePrices() {
    setProblem(null)
    try {
      await run(UPDATING_PRICES, api.prices.refresh)
      setOpen(false)
    } catch (e) {
      setProblem((e as Error).message)
    } finally {
      void client.invalidateQueries({ queryKey: ['inbox'] })
    }
  }

  const name = (id: number | null) => members.find((m) => m.id === id)?.name
  const waiting = status?.files ?? []
  const prices = status?.status.prices
  // The server refused with a reason of its own: show its words rather than "no connection".
  const refused = error instanceof ApiError && error.status !== null
  const label = running ? `${running.title}…` : error ? (refused ? 'Inbox off' : 'No connection') : !status ? 'Checking' : prices?.last_ok ? `Updated ${formatDayAgo(prices.last_ok)}` : 'Not updated yet'

  return (
    <div ref={ref} className="relative">
      <button className="ctl" aria-expanded={open} onClick={() => setOpen(!open)}
        aria-label={`${label}${waiting.length ? `, ${waiting.length} waiting` : ''}`}>
        {running && <Spinner />}
        <span className="hidden sm:inline">{label}</span>
        <svg aria-hidden className={running ? 'hidden' : 'sm:hidden'} width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"><circle cx="12" cy="12" r="9" /><path d="M12 7v5l3 2" /></svg>
        {waiting.length > 0 && <span className="grid size-5 place-items-center rounded-full bg-gold text-xs font-bold text-card">{waiting.length}</span>}
      </button>
      {open && (
        <div className="absolute right-0 z-50 mt-2 w-[min(360px,calc(100vw-40px))] space-y-3 rounded-xl border border-border bg-card p-5 shadow-lg">
          {error && <p className={refused ? 'text-secondary' : 'text-loss'}>{error.message}</p>}
          {status && (
            <>
              <p className="font-semibold">
                {waiting.length === 0 ? 'No statement needs you' : `${waiting.length} ${waiting.length === 1 ? 'statement is' : 'statements are'} waiting for you`}
              </p>
              {waiting.slice(0, 3).map((f, i) => (
                <p key={f.id ?? i} className="text-sm">
                  <b className="font-medium">{statementLabel(f.kind)}{name(f.member_id) ? `, ${name(f.member_id)}` : ''}.</b> {hideAmounts(f.reasons[0] ?? '')}
                </p>
              ))}
              {status.missing.length > 0 && <p className="text-sm">{status.missing.length} not received yet.</p>}
              <p className="text-sm text-secondary">
                Prices updated {formatDateTime(status.status.prices.last_ok)}.
                {status.status.enabled && ` Next mailbox check on ${formatDate(status.status.statements.next)}.`}
              </p>
              <button type="button" className="ctl" disabled={running !== null} onClick={() => void updatePrices()}>Update prices now</button>
              {problem && <p role="alert" className="text-sm text-loss">{problem}</p>}
              {status.status.prices.last_error && <p className="text-sm text-warn">The last price update failed. It is tried again every hour.</p>}
            </>
          )}
          <p><Link to="/imports" className="lnk" onClick={() => setOpen(false)}>Open all imports</Link></p>
        </div>
      )}
    </div>
  )
}
