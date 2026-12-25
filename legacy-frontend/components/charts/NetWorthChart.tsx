'use client'
import { Area, ComposedChart, Line, ReferenceLine, ResponsiveContainer, Tooltip, XAxis, YAxis } from 'recharts'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { formatDate, parseDay } from '@/lib/formatters'
import { PortfolioSnapshot } from '@/types'

interface Point { time: number; date: string; before: number | null; value: number | null; putIn: number | null }

const shortDate = (time: number, days: number) =>
  new Date(time).toLocaleDateString('en-IN', days > 120 ? { month: 'short', year: '2-digit' } : { day: 'numeric', month: 'short' })

function Details({ active, payload }: { active?: boolean; payload?: readonly { payload: Point }[] }) {
  const { formatINR } = usePrivateMoney()
  const p = active ? payload?.[0]?.payload : null
  if (!p) return null
  return (
    <div className="rounded-lg border border-border bg-card px-3 py-2 text-sm shadow-lg">
      <p className="text-secondary">{formatDate(p.date)}</p>
      <p><b>{formatINR(p.value ?? p.before ?? 0)}</b> net worth</p>
      {p.putIn !== null && <p><b>{formatINR(p.putIn)}</b> put in</p>}
    </div>
  )
}

/** Net worth on a real time axis, with the money put in. Snapshots from before all holdings were entered are drawn grey. */
export function NetWorthChart({ data }: { data: PortfolioSnapshot[] }) {
  const { short } = usePrivateMoney()
  const firstFull = data.findIndex((s) => s.net_put_in_inr !== null)
  const points: Point[] = data.map((s, i) => {
    const full = s.net_put_in_inr !== null
    return {
      time: parseDay(s.date).getTime(), date: s.date, putIn: s.net_put_in_inr,
      value: full ? s.total_value_inr : null,
      before: !full || i === firstFull ? s.total_value_inr : null,      // meets the full line without a gap
    }
  })
  const first = points[0].time, last = points[points.length - 1].time
  const days = (last - first) / 86_400_000
  const ticks = days < 1 ? [first] : [0, 1, 2, 3].map((i) => first + ((last - first) * i) / 3)
  const axis = { tick: { fill: 'var(--color-secondary)', fontSize: 13 }, tickLine: false, axisLine: false } as const

  return (
    <div className="h-[260px]" role="img" aria-label={`Net worth from ${formatDate(data[0].date)} to ${formatDate(data[data.length - 1].date)}`}>
      <ResponsiveContainer width="100%" height="100%" initialDimension={{ width: 800, height: 260 }}>
        <ComposedChart data={points} margin={{ top: 8, right: 24, left: 0, bottom: 0 }}>
          <XAxis {...axis} dataKey="time" type="number" scale="time" domain={['dataMin', 'dataMax']} ticks={ticks} tickFormatter={(t) => shortDate(t, days)} />
          <YAxis {...axis} width={78} tickCount={4} domain={['auto', 'auto']} tickFormatter={short} />
          <Tooltip content={<Details />} cursor={{ stroke: 'var(--color-secondary)' }} />
          {firstFull > 0 && <ReferenceLine x={points[firstFull].time} stroke="var(--color-border)" />}
          <Area dataKey="before" stroke="var(--color-secondary)" strokeOpacity={0.6} strokeWidth={2} fill="var(--color-soft)" dot={false} isAnimationActive={false} />
          <Area dataKey="value" stroke="var(--color-gold)" strokeWidth={3} fill="var(--color-gold-subtle)" dot={points.length < 3} isAnimationActive={false} />
          <Line dataKey="putIn" stroke="var(--color-secondary)" strokeWidth={1.5} strokeDasharray="5 4" dot={false} isAnimationActive={false} />
        </ComposedChart>
      </ResponsiveContainer>
    </div>
  )
}
