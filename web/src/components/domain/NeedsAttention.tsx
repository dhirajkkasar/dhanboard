import { Link } from '@/components/ui/Link'
import { useStatus } from '@/hooks/data'
import { useUnusedAllowance } from '@/hooks/data'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { useMembers } from '@/state/members'
import { ASSET_CLASS_LABELS, assetHref, statementLabel } from '@/lib/labels'
import { formatDate, formatDaysAhead, formatPoints } from '@/lib/format'
import { daysLeft, hasNoValue, maturesSoon, monthsUnvalued } from '@/lib/holdings'
import type { AllocationPlan, HoldingRow } from '@/api/types'

interface Item { key: string; href: string; title: string; detail: string; when: string }

/** The few things that want a decision. Nothing is shown when there are none. */
export function NeedsAttention({ holdings, plan }: { holdings: HoldingRow[]; plan: AllocationPlan | null }) {
  const { status } = useStatus()
  const { data: allowances } = useUnusedAllowance()
  const { members, selectedMemberIds } = useMembers()
  const { formatINR, short, hideAmounts } = usePrivateMoney()
  const name = (id: number | null) => members.find((m) => m.id === id)?.name ?? ''

  const deposits: Item[] = holdings.filter(maturesSoon).sort((a, b) => daysLeft(a)! - daysLeft(b)!).map((h) => ({
    key: `fd${h.asset_id}`, href: assetHref(h.asset_id),
    title: `${hideAmounts(h.name)} ${daysLeft(h)! < 0 ? 'matured' : 'matures'} on ${formatDate(h.matures_on!)}`,
    detail: `${h.maturity_amount ? `About ${short(h.maturity_amount)} needs` : 'Needs'} a decision: renew or move it`,
    when: daysLeft(h)! < 0 ? 'Past due' : formatDaysAhead(daysLeft(h)!),
  }))
  const unvalued: Item[] = holdings.filter(hasNoValue).map((h) => ({
    key: `nv${h.asset_id}`, href: assetHref(h.asset_id), title: `${hideAmounts(h.name)} has no value`,
    detail: `Net worth leaves it out.${h.invested ? ` ${short(h.invested)} was invested` : ''}`, when: 'No price',
  }))
  const drift: Item[] = (plan?.targets_apply ? plan.classes : []).filter((c) => c.outside_range).map((c) => ({
    key: c.asset_class, href: '#allocation',
    title: `${ASSET_CLASS_LABELS[c.asset_class]} is ${formatPoints(Math.abs(c.drift_pts!)).replace('%', '')} points ${c.drift_pts! < 0 ? 'below' : 'above'} your target`,
    detail: `Now ${formatPoints(c.pct)}, target ${c.target_pct}%`, when: 'Rebalance',
  }))
  const files: Item[] = (status?.waiting ?? []).filter((f) => f.member_id === null || selectedMemberIds.includes(f.member_id)).map((f, i) => ({
    key: `file${f.id ?? i}`, href: '/imports', title: `${statementLabel(f.kind)} needs your check`,
    detail: [name(f.member_id), hideAmounts(f.reasons[0] ?? '')].filter(Boolean).join(': '), when: 'Waiting',
  }))
  const gains: Item[] = allowances.map((a) => ({
    key: `tax${a.memberId}`, href: `/tax?tab=save&member=${a.memberId}`, title: `${formatINR(a.amount)} of gains can still be booked tax-free`,
    detail: `${name(a.memberId)}: unused allowance for this financial year`, when: 'By 31 Mar',
  }))
  const property: Item[] = holdings.flatMap((h) => {
    const months = monthsUnvalued(h)
    return months ? [{ key: `re${h.asset_id}`, href: assetHref(h.asset_id), title: `${hideAmounts(h.name)} has an old value`, detail: `Last valued on ${formatDate(h.valued_on!)}`, when: `${months} months` }] : []
  })
  const items = [...unvalued, ...deposits, ...drift, ...files, ...gains, ...property]
  if (items.length === 0) return null
  return (
    <section className="att mt-8">
      <h2 className="mb-3">Needs attention</h2>
      {items.map((a) => (
        <Link key={a.key} href={a.href} className="att-row flex items-baseline justify-between gap-4 hover:underline">
          <span><b className="font-semibold">{a.title}</b><span className="block text-sm text-secondary">{a.detail}</span></span>
          <span className="shrink-0 text-sm font-medium text-warn">{a.when}</span>
        </Link>
      ))}
    </section>
  )
}
