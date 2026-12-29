// Says that past statements are missing: a banner on every screen until they are in or the
// risk is accepted; after that, one quiet line where it matters most, on the tax screens.
import { useState } from 'react'
import { useLocation } from '@tanstack/react-router'
import { Link } from '@/components/ui/Link'
import { useMembers } from '@/state/members'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { missingWords, useSetup } from '@/state/setup'

export function HistoryNotice() {
  const path = useLocation({ select: (l) => l.pathname })
  const { members } = useMembers()
  const { hideAmounts } = usePrivateMoney()
  const { setup, change, problem } = useSetup()
  const [closing, setClosing] = useState(false)
  if (!setup?.incomplete || path === '/setup') return null
  const missing = hideAmounts(missingWords(setup, members))
  if (!setup.banner) {
    if (path !== '/tax' && path !== '/itr') return null
    return (
      <p className="wrap pt-4 text-sm text-secondary">
        History incomplete{missing && `: ${missing} not brought in`}. Gains and tax here may be wrong. <Link href="/setup" className="lnk">Bring it in</Link>
      </p>
    )
  }
  return (
    <div className="wrap pt-4">
      <section aria-label="Past statements" className="rounded-xl border border-border bg-card px-4 py-3">
        {closing ? (
          <>
            <p>Until they are in, gains, returns and tax can be wrong. Close this anyway?</p>
            <div className="mt-3 flex flex-wrap gap-2">
              <button type="button" className="ctl" onClick={() => void change({ accepted: true }).then((ok) => ok && setClosing(false))}>I accept, close it</button>
              <button type="button" className="ctl ctl-main" onClick={() => setClosing(false)}>Keep reminding me</button>
            </div>
          </>
        ) : (
          <div className="flex flex-wrap items-center justify-between gap-3">
            <p>
              <b className="font-semibold">{missing ? 'Still to bring in: ' : 'Your past statements are not in yet. '}</b>{missing && `${missing}. `}
              <span className="text-secondary">Gains, returns and tax need them.</span>
            </p>
            <div className="flex gap-2">
              <Link href="/setup" className="ctl">Continue the setup</Link>
              <button type="button" className="ctl" aria-label="Close the reminder about past statements" onClick={() => setClosing(true)}>Close</button>
            </div>
          </div>
        )}
        {problem && <p role="alert" className="mt-2 text-loss">{problem}</p>}
      </section>
    </div>
  )
}
