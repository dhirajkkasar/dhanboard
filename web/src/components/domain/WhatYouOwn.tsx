// What each person owns, ticked once: it decides which statements to download.
import { useMembers } from '@/state/members'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { OWNED_KINDS, useSetup } from '@/state/setup'

export function WhatYouOwn() {
  const { members } = useMembers()
  const { hideAmounts } = usePrivateMoney()
  const { setup, change, problem } = useSetup()
  return (
    <>
      <div className="max-w-3xl space-y-5">
        {members.map((m) => (
          <fieldset key={m.id}>
            <legend className="mb-2 font-medium">{hideAmounts(m.name)}</legend>
            <div className="flex flex-wrap gap-2">
              {OWNED_KINDS.map(([kind, label]) => {
                const same = (o: { member_id: number; kind: string }) => o.member_id === m.id && o.kind === kind
                const on = setup?.owned.some(same) ?? false
                const missing = setup?.missing.some(same) ?? false
                return (
                  <label key={kind} className={`ctl cursor-pointer focus-within:outline-2 focus-within:outline-offset-2 focus-within:outline-accent ${on ? 'border-primary!' : ''}`}>
                    <input type="checkbox" className="accent-primary" disabled={!setup} checked={on}
                      onChange={(e) => void change({ tick: { member_id: m.id, kind, on: e.target.checked } })} />
                    {label}{on && !missing && <span className="text-sm text-gain">added</span>}
                  </label>
                )
              })}
            </div>
          </fieldset>
        ))}
      </div>
      {problem && <p role="alert" className="mt-3 text-loss">{problem}</p>}
    </>
  )
}
