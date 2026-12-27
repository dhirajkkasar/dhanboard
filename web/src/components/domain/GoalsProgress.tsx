import { Link } from '@/components/ui/Link'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { sharePct } from '@/components/domain/GoalRow'
import { formatPoints } from '@/lib/format'
import type { Goal } from '@/api/types'

/** All goals as one: what they hold together, against their targets together. With `href` the whole of it is a link. */
export function GoalsProgress({ goals, href, className = '' }: { goals: Goal[]; href?: string; className?: string }) {
  const { short } = usePrivateMoney()
  const target = goals.reduce((sum, g) => sum + g.target_amount_inr, 0)
  const current = goals.reduce((sum, g) => sum + g.current_value_inr, 0)
  if (target <= 0) return null
  const pct = sharePct(current, target)
  const content = (
    <>
      <span className="mb-2 flex items-baseline justify-between gap-4">
        <b>All goals together{href && <span className="text-sm font-normal text-secondary"> everyone&apos;s holdings</span>}</b>
        <b>{formatPoints(pct)}</b>
      </span>
      <span className="bar"><i style={{ width: `${pct}%` }} /></span>
      <span className="mt-2 flex justify-between gap-4 text-sm text-secondary">
        <span>{short(current)} of {short(target)}</span>
        <span className="text-right">{current >= target ? 'Targets reached' : `${short(target - current)} to go`}</span>
      </span>
    </>
  )
  return href ? <Link href={href} className={`block rounded-lg hover:opacity-80 ${className}`}>{content}</Link> : <div className={className}>{content}</div>
}
