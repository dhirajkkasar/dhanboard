'use client'
import Link from 'next/link'
import { usePopover } from '@/components/ui/usePopover'
import { useStatus } from '@/hooks/useStatus'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { useMembers } from '@/context/MemberContext'
import { statementLabel } from '@/constants'
import { formatDate, formatDateTime, formatDayAgo } from '@/lib/formatters'

/** How fresh the figures are, and how many statements wait for someone. */
export function StatusButton() {
  const { status, error } = useStatus()
  const { members } = useMembers()
  const { hideAmounts } = usePrivateMoney()
  const { open, setOpen, ref } = usePopover()
  const name = (id: number | null) => members.find((m) => m.id === id)?.name
  const waiting = status?.waiting ?? []
  const prices = status?.schedule.prices
  const label = error ? 'No connection' : !status ? 'Checking' : prices?.last_ok ? `Updated ${formatDayAgo(prices.last_ok)}` : 'Not updated yet'

  return (
    <div ref={ref} className="relative">
      <button className="ctl" aria-expanded={open} onClick={() => setOpen(!open)}
        aria-label={`${label}${waiting.length ? `, ${waiting.length} waiting` : ''}`}>
        <span className="hidden sm:inline">{label}</span>
        <svg aria-hidden className="sm:hidden" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"><circle cx="12" cy="12" r="9" /><path d="M12 7v5l3 2" /></svg>
        {waiting.length > 0 && <span className="grid size-5 place-items-center rounded-full bg-gold text-xs font-bold text-card">{waiting.length}</span>}
      </button>
      {open && (
        <div className="absolute right-0 z-50 mt-2 w-[min(360px,calc(100vw-40px))] space-y-3 rounded-xl border border-border bg-card p-5 shadow-lg">
          {error && <p className="text-loss">{error}</p>}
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
                Prices updated {formatDateTime(status.schedule.prices.last_ok)}.
                {status.schedule.enabled && ` Next mailbox check on ${formatDate(status.schedule.statements.next)}.`}
              </p>
              {status.schedule.prices.last_error && <p className="text-sm text-warn">The last price update failed. It is tried again every hour.</p>}
            </>
          )}
          <p><Link href="/imports" className="lnk" onClick={() => setOpen(false)}>Open all imports</Link></p>
        </div>
      )}
    </div>
  )
}
