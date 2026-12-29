// Leaving the setup: a plain end when all is in, a warning first when it is not.
import { useState } from 'react'
import { useRouter } from '@tanstack/react-router'
import { Link } from '@/components/ui/Link'
import { useMembers } from '@/state/members'
import { missingWords, useSetup } from '@/state/setup'

export function SkipSetup() {
  const router = useRouter()
  const { members } = useMembers()
  const { setup, change, problem } = useSetup()
  const [asking, setAsking] = useState(false)

  async function skip() {
    if (await change({ skipped: true })) await router.navigate({ to: '/' })
  }
  if (!setup) return null
  if (setup.owned.length > 0 && setup.missing.length === 0) {
    return <p>Everything you ticked has something in. <Link href="/" className="lnk">See the overview</Link></p>
  }
  const missing = missingWords(setup, members)
  if (!asking) return <button type="button" className="ctl" onClick={() => setAsking(true)}>{missing ? 'Finish later' : 'Skip for now'}</button>
  return (
    <div role="group" aria-labelledby="skip-title" className="max-w-2xl rounded-xl border border-border bg-card p-5">
      <h3 id="skip-title">We recommend doing this now</h3>
      <p className="mt-2 text-secondary">
        Gains, losses and tax are worked out from your past statements, so they will be wrong or missing without them. You do this once:
        after that, new statements can come by email.{missing && ` Still to add: ${missing}.`}
      </p>
      <div className="mt-4 flex flex-wrap gap-2">
        <button type="button" className="ctl ctl-main" onClick={() => setAsking(false)}>Go on with the setup</button>
        <button type="button" className="ctl" onClick={() => void skip()}>{missing ? 'Finish later' : 'Skip anyway'}</button>
      </div>
      {problem && <p role="alert" className="mt-3 text-loss">{problem}</p>}
    </div>
  )
}
