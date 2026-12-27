import { Link } from '@/components/ui/Link'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { GOAL_STATUS } from '@/lib/labels'
import type { Goal, GoalProjection } from '@/api/types'

export const sharePct = (part: number, whole: number) => Math.min(100, Math.max(0, (part / whole) * 100))
const share = (part: number, whole: number) => `${sharePct(part, whole)}%`

export const goalYear = (goal: Goal) => goal.target_date.slice(0, 4)

/** One sentence on where the goal is heading. */
export function useGoalOutlook() {
  const { short, formatINR } = usePrivateMoney()
  return (goal: Goal, p: GoalProjection) => {
    if (p.status === 'REACHED') return `${short(goal.current_value_inr - goal.target_amount_inr)} over the target`
    const gap = p.status === 'BEHIND' && p.extra_monthly_inr ? `. About ${formatINR(p.extra_monthly_inr)} more a month closes the gap` : ''
    return `Heading for ${short(p.projected_inr)}${gap}`
  }
}

/** The dark part is what is there, the light part where it is heading. */
export function GoalBar({ goal, projection }: { goal: Goal; projection: GoalProjection }) {
  return (
    <span className="bar">
      <i className="ahead" style={{ width: share(projection.projected_inr, goal.target_amount_inr) }} />
      <i style={{ width: share(goal.current_value_inr, goal.target_amount_inr) }} />
    </span>
  )
}

export function GoalRow({ goal }: { goal: Goal }) {
  const { short, hideAmounts } = usePrivateMoney()
  const outlook = useGoalOutlook()
  const status = GOAL_STATUS[goal.projection.status]
  return (
    <Link href={`/goals/detail?id=${goal.id}`} className="block border-t border-border py-4 hover:bg-soft/50">
      <span className="mb-2 flex items-baseline justify-between gap-4">
        <b>{hideAmounts(goal.name)} <span className="text-sm font-normal text-secondary">by {goalYear(goal)}</span></b>
        <b className={status.tone}>{status.label}</b>
      </span>
      <GoalBar goal={goal} projection={goal.projection} />
      <span className="mt-2 flex justify-between gap-4 text-sm text-secondary">
        <span className="whitespace-nowrap">{short(goal.current_value_inr)} of {short(goal.target_amount_inr)}</span>
        <span className="text-right">{outlook(goal, goal.projection)}</span>
      </span>
    </Link>
  )
}
