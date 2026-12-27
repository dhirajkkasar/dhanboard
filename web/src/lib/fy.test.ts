import { describe, expect, it } from 'vitest'
import { currentFy, fyEnd, fyLabel, fyOf, fyStart, isFy, lastCompletedFy } from '@/lib/fy'

describe('financial years', () => {
  it('runs from April to March', () => {
    expect(fyOf(new Date(2027, 2, 31))).toBe('2026-27')
    expect(fyOf(new Date(2027, 3, 1))).toBe('2027-28')
    expect(currentFy(new Date(2026, 11, 27))).toBe('2026-27')
    expect(lastCompletedFy(new Date(2026, 11, 27))).toBe('2025-26')
  })
  it('labels a century turn', () => {
    expect(fyLabel(2099)).toBe('2099-00')
    expect(isFy('2099-00')).toBe(true)
  })
  it('gives the first and last days', () => {
    expect(fyStart('2026-27')).toBe('2026-04-01')
    expect(fyEnd('2026-27')).toBe('2027-03-31')
  })
  it('knows a label from something else', () => {
    expect(isFy('2026-27')).toBe(true)
    expect(isFy('2026-28')).toBe(false)
    expect(isFy('2026')).toBe(false)
  })
})
