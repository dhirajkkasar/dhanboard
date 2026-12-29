import { useEffect, useState } from 'react'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { useRetirement, type RetirementAsked } from '@/hooks/data'
import { formatDate } from '@/lib/format'
import type { Retirement } from '@/api/types'
import { ErrorBanner } from '@/components/ui/ErrorBanner'
import { Field } from '@/components/ui/Field'
import { Figure } from '@/components/ui/Figure'
import { RowsSkeleton } from '@/components/ui/Skeleton'
import { SubTabs } from '@/components/ui/SubTabs'

type Key = keyof RetirementAsked

/** Each assumption with its label, in the order the form shows them. */
const FIELDS: { key: Key; label: string; group: string; hint?: string }[] = [
  { key: 'age_now', label: 'Your age now', group: 'You' },
  { key: 'retire_at', label: 'Retire at', group: 'You' },
  { key: 'plan_to', label: 'Plan to age', group: 'You', hint: 'The money should last until then.' },
  { key: 'monthly_spending', label: 'Spending a month, in today’s ₹', group: 'Money' },
  { key: 'monthly_saving', label: 'Already saving a month, ₹', group: 'Money', hint: 'Until retirement.' },
  { key: 'inflation_pct', label: 'Prices rise a year, %', group: 'Growth' },
  { key: 'return_before_pct', label: 'Growth a year until retirement, %', group: 'Growth', hint: 'Everything but EPF and PPF.' },
  { key: 'return_after_pct', label: 'Growth a year after it, %', group: 'Growth' },
  { key: 'epf_pct', label: 'EPF interest a year, %', group: 'Growth', hint: 'Today’s rate.' },
  { key: 'ppf_pct', label: 'PPF interest a year, %', group: 'Growth', hint: 'Today’s rate.' },
  { key: 'nps_annuity_pct', label: 'Share of NPS that buys an annuity, %', group: 'NPS' },
  { key: 'annuity_rate_pct', label: 'Annuity pays a year, %', group: 'NPS', hint: 'Of what bought it. It does not rise.' },
]
const GROUPS = ['You', 'Money', 'Growth', 'NPS']
const KEPT = 'retirement'

type Typed = Partial<Record<Key, string>>

/** What was typed last time, kept in this browser only. */
function kept(): Typed {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(KEPT) ?? '{}')
    return value && typeof value === 'object' ? value as Typed : {}
  } catch {
    return {}
  }
}

/** The typed numbers the server can read; a box left empty takes the default. */
function asked(typed: Typed): RetirementAsked {
  const out: RetirementAsked = {}
  for (const { key } of FIELDS) {
    const text = typed[key]?.trim()
    if (text && Number.isFinite(Number(text))) out[key] = Number(text)
  }
  return out
}

function whenSpent(pot: Retirement['pots'][number], nps: number): string {
  switch (pot.kind) {
    case 'EPF': return 'When you retire'
    case 'NPS': return `From 60, or when you retire if later. ${nps}% buys an annuity`
    case 'PPF': return pot.matures_on ? `From ${formatDate(pot.matures_on)}` : 'Now'
    default: return 'Any time'
  }
}

function Plan({ answer }: { answer: Retirement }) {
  const { formatINR, short } = usePrivateMoney()
  const a = answer.assumptions
  const p = answer.plan
  if (answer.problem) return <p role="alert" className="text-warn">{answer.problem}</p>
  if (!p) return <p>Enter your age and your monthly spending to see the plan.</p>
  return (
    <>
      <p className="font-serif text-[clamp(30px,4.5vw,44px)] leading-tight">
        {p.runs_out_at === null || p.runs_out_at === undefined ? `The money lasts to ${a.plan_to}` : `The money runs out at ${p.runs_out_at}`}
      </p>
      <p className="mt-2 max-w-[70ch]">
        {p.extra_monthly === 0 ? `It lasts with what you save now, at these assumptions.`
          : p.extra_monthly === null || p.extra_monthly === undefined
            ? 'There are no months left to save before retirement. Spending less, or retiring later, would make it last longer.'
            : `Save ${formatINR(p.extra_monthly)} more a month until ${a.retire_at} for it to last to ${a.plan_to}.`}
      </p>
      <div className="mt-5 flex flex-wrap gap-x-10 gap-y-4">
        <Figure label={`All of it at ${a.retire_at}`}>{short(p.at_retirement)}</Figure>
        <Figure label="Spending a month then">{formatINR(p.spending_at_retirement)}</Figure>
        {p.annuity_monthly > 0 && <Figure label="NPS annuity a month">{formatINR(p.annuity_monthly)}</Figure>}
      </div>
      <table className="mt-6 w-full max-w-[420px] text-left" aria-label="All the money by age">
        <thead><tr className="text-sm text-secondary"><th className="py-1.5 font-normal">Age</th><th className="py-1.5 text-right font-normal">All the money</th></tr></thead>
        <tbody>
          {p.by_age.filter((r) => (r.age - a.age_now) % 5 === 0 || r.age === a.retire_at || r.age === a.plan_to).map((r) => (
            <tr key={r.age} className="border-t border-border"><td className="py-1.5">{r.age}{r.age === a.retire_at ? ', retiring' : ''}</td><td className="py-1.5 text-right">{short(r.total)}</td></tr>
          ))}
        </tbody>
      </table>
    </>
  )
}

export default function RetirementPage() {
  const { formatINR } = usePrivateMoney()
  const [typed, setTyped] = useState<Typed>(kept)
  const { data, error, retry } = useRetirement(asked(typed))

  useEffect(() => {
    localStorage.setItem(KEPT, JSON.stringify(typed))
  }, [typed])

  // A box never typed in shows the default the server used.
  const shown = (key: Key): string => {
    if (typed[key] !== undefined) return typed[key]
    if (!data || key === 'age_now' || key === 'monthly_spending') return ''
    return String(data.assumptions[key])
  }

  return (
    <div className="wrap pt-8">
      <h1>Retirement</h1>
      <p className="mt-1.5 text-secondary">Whether everyone&apos;s money lasts, and how much more to save each month.</p>
      <SubTabs tabs={[{ label: 'Progress', href: '/goals', active: false }, { label: 'Assign holdings', href: '/goals?tab=assign', active: false }, { label: 'Retirement', href: '/goals/retirement', active: true }]} />
      <div className="grid max-w-[1100px] gap-10 lg:grid-cols-[minmax(0,5fr)_minmax(0,7fr)]">
        <form aria-label="Assumptions" onSubmit={(e) => e.preventDefault()}>
          {GROUPS.map((group) => (
            <fieldset key={group} className="mb-6">
              <legend className="mb-3 font-semibold">{group}</legend>
              <div className="grid grid-cols-2 gap-4">
                {FIELDS.filter((f) => f.group === group).map((f) => (
                  <Field key={f.key} label={f.label} hint={f.hint}>
                    <input className="input" type="number" inputMode="decimal" step="any" value={shown(f.key)}
                      onChange={(e) => setTyped({ ...typed, [f.key]: e.target.value })} />
                  </Field>
                ))}
              </div>
            </fieldset>
          ))}
          <button type="button" className="ctl" onClick={() => setTyped({ age_now: typed.age_now, monthly_spending: typed.monthly_spending })}>Put back the defaults</button>
          <p className="mt-2 text-sm text-secondary">What you type is kept in this browser only.</p>
        </form>
        <div aria-live="polite">
          {error ? <ErrorBanner message={error} onRetry={retry} /> : !data ? <RowsSkeleton /> : (
            <>
              <Plan answer={data} />
              <h2 className="mt-9">What it starts from</h2>
              {data.pots.length > 0 && <table className="mt-3 w-full text-left" aria-label="What it starts from">
                <thead><tr className="text-sm text-secondary"><th className="py-1.5 font-normal">Money</th><th className="py-1.5 font-normal">Can be spent</th><th className="py-1.5 text-right font-normal">Today</th></tr></thead>
                <tbody>
                  {data.pots.map((pot) => (
                    <tr key={`${pot.kind}-${pot.label}`} className="border-t border-border align-top">
                      <td className="py-1.5 pr-3">{pot.label}</td><td className="py-1.5 pr-3 text-secondary">{whenSpent(pot, data.assumptions.nps_annuity_pct)}</td><td className="py-1.5 text-right">{formatINR(pot.value)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>}
              {data.pots.length === 0 && <p className="mt-2">No open holdings yet, so the plan starts from nothing.</p>}
              {data.property > 0 && <p className="mt-2 text-sm text-secondary">Property, {formatINR(data.property)}, is left out: it is not spent in retirement.</p>}
              <h2 className="mt-9">How it is worked out</h2>
              <ul className="mt-3 max-w-[70ch] list-disc space-y-1.5 pl-5 text-secondary">
                <li>It is an estimate from the assumptions on this page, not advice. Real returns go up and down; here they grow at a steady rate every month.</li>
                <li>Spending starts at retirement and rises with prices every year. Tax is not taken off anything.</li>
                <li>EPF can be spent from retirement, NPS from 60 (or retirement, if later), PPF from the day it matures, and everything else at any time.</li>
                <li>Since December 2025 most people must use at least 20% of NPS at 60 to buy an annuity, and government staff 40%; smaller balances can be taken out whole. The annuity here pays the same amount every month for life.</li>
                <li>EPF and PPF rates start at today&apos;s and stay there.</li>
              </ul>
            </>
          )}
        </div>
      </div>
    </div>
  )
}
