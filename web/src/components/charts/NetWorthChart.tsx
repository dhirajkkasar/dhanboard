import { useMemo } from 'react'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { usePrefs } from '@/state/prefs'
import { formatDate, parseDay } from '@/lib/format'
import type { PortfolioSnapshot } from '@/api/types'
import { themeColour, useChart } from '@/components/charts/useChart'

const shortDate = (time: number, days: number) =>
  new Date(time).toLocaleDateString('en-IN', days > 120 ? { month: 'short', year: '2-digit' } : { day: 'numeric', month: 'short' })

/** Only digits, signs and letters the app wrote itself go into the tooltip's HTML. */
const plain = (s: string) => s.replace(/[<>&"']/g, '')

/** Net worth on a real time axis, with the money put in. Snapshots from before all holdings were entered are drawn grey. */
export function NetWorthChart({ data }: { data: PortfolioSnapshot[] }) {
  const { short, formatINR } = usePrivateMoney()
  const { isDark } = usePrefs()

  const option = useMemo(() => {
    const firstFull = data.findIndex((s) => s.net_put_in_inr !== null)
    const times = data.map((s) => parseDay(s.date).getTime())
    const first = times[0], last = times[times.length - 1]
    const days = (last - first) / 86_400_000
    const value = data.map((s, i) => [times[i], s.net_put_in_inr !== null ? s.total_value_inr : null])
    // The grey line meets the gold one without a gap.
    const before = data.map((s, i) => [times[i], s.net_put_in_inr === null || i === firstFull ? s.total_value_inr : null])
    const putIn = data.map((s, i) => [times[i], s.net_put_in_inr])
    // Read again when the theme changes.
    void isDark
    const c = { secondary: themeColour('secondary'), gold: themeColour('gold'), goldSubtle: themeColour('gold-subtle'), soft: themeColour('soft'), border: themeColour('border'), card: themeColour('card'), primary: themeColour('primary') }
    const axisLabel = { color: c.secondary, fontSize: 13 }
    return {
      animation: false,
      grid: { top: 8, right: 24, left: 8, bottom: 24, containLabel: true },
      xAxis: {
        type: 'time', min: first, max: last, axisLine: { show: false }, axisTick: { show: false }, splitLine: { show: false },
        splitNumber: 3, axisLabel: { ...axisLabel, formatter: (t: number) => shortDate(t, days), hideOverlap: true },
      },
      yAxis: { type: 'value', scale: true, splitNumber: 3, axisLabel: { ...axisLabel, formatter: (v: number) => short(v) }, splitLine: { lineStyle: { color: c.border } } },
      tooltip: {
        trigger: 'axis', backgroundColor: c.card, borderColor: c.border, textStyle: { color: c.primary, fontSize: 13 },
        axisPointer: { type: 'line', lineStyle: { color: c.secondary } },
        formatter: (items: { dataIndex: number }[]) => {
          const s = data[items[0]?.dataIndex ?? 0]
          if (!s) return ''
          const putLine = s.net_put_in_inr === null ? '' : `<br/><b>${plain(formatINR(s.net_put_in_inr))}</b> put in`
          return `${plain(formatDate(s.date))}<br/><b>${plain(formatINR(s.total_value_inr))}</b> net worth${putLine}`
        },
      },
      series: [
        {
          name: 'before', type: 'line', data: before, showSymbol: false, connectNulls: false,
          lineStyle: { color: c.secondary, opacity: 0.6, width: 2 }, itemStyle: { color: c.secondary }, areaStyle: { color: c.soft, opacity: 1 },
          markLine: firstFull > 0 ? { silent: true, symbol: 'none', label: { show: false }, lineStyle: { color: c.border, type: 'solid' }, data: [{ xAxis: times[firstFull] }] } : undefined,
        },
        {
          name: 'value', type: 'line', data: value, showSymbol: data.length < 3, connectNulls: false,
          lineStyle: { color: c.gold, width: 3 }, itemStyle: { color: c.gold }, areaStyle: { color: c.goldSubtle, opacity: 1 },
        },
        { name: 'putIn', type: 'line', data: putIn, showSymbol: false, lineStyle: { color: c.secondary, width: 1.5, type: [5, 4] }, itemStyle: { color: c.secondary } },
      ],
    }
  }, [data, short, formatINR, isDark])

  const box = useChart(option)
  return (
    <div ref={box} className="h-[260px] w-full" role="img"
      aria-label={`Net worth from ${formatDate(data[0].date)} to ${formatDate(data[data.length - 1].date)}`} />
  )
}
