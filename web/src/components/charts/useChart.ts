// An ECharts chart in a div: made once, given new options when they change, resized with its
// box, and let go when the screen goes.
import { useEffect, useRef } from 'react'
import * as echarts from 'echarts/core'
import { LineChart } from 'echarts/charts'
import { GridComponent, MarkLineComponent, TooltipComponent } from 'echarts/components'
import { SVGRenderer } from 'echarts/renderers'
import type { EChartsCoreOption } from 'echarts/core'

echarts.use([LineChart, GridComponent, MarkLineComponent, TooltipComponent, SVGRenderer])

export function useChart(option: EChartsCoreOption) {
  const box = useRef<HTMLDivElement>(null)
  const chart = useRef<echarts.ECharts | null>(null)

  useEffect(() => {
    const el = box.current
    if (!el) return
    const c = echarts.init(el, undefined, { renderer: 'svg', width: el.clientWidth || 800, height: el.clientHeight || 260 })
    chart.current = c
    const watch = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(() => c.resize({ width: el.clientWidth || undefined }))
    watch?.observe(el)
    return () => {
      watch?.disconnect()
      c.dispose()
      chart.current = null
    }
  }, [])

  useEffect(() => {
    chart.current?.setOption(option, { notMerge: true })
  }, [option])

  return box
}

/** A colour of the app's theme, as the chart needs it written out (a canvas or SVG cannot read CSS variables). */
export function themeColour(name: string): string {
  return getComputedStyle(document.documentElement).getPropertyValue(`--color-${name}`).trim() || '#888'
}
