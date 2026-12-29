// The holdings beside a Nifty 50 index fund, on the overview and on a holding's page.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { screen, within } from '@testing-library/react'
import { json, openApp, serve, type Served } from '@/test/server'

let served: Served

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(new Date('2026-12-27T10:00:00'))
  served = serve()
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

const section = async () => (await screen.findByRole('heading', { name: 'Against a Nifty 50 index fund' })).closest('section')!

describe('the index fund comparison', () => {
  it('puts the household beside the fund, and says which fund and how', async () => {
    openApp('/')
    const box = await section()
    expect(await within(box).findByText('₹1.97 Cr')).toBeInTheDocument()       // the fund
    expect(within(box).getByText('₹2.11 Cr')).toBeInTheDocument()              // the holdings
    expect(within(box).getByText('+8.1%')).toBeInTheDocument()                 // the fund's XIRR
    expect(within(box).getByText(/UTI Nifty 50 Index Fund, Direct Plan, Growth/)).toBeInTheDocument()
    expect(within(box).getByText(/dividends of its shares are in its price/)).toBeInTheDocument()
    expect(within(box).getByText(/since 1 Apr 2019/)).toBeInTheDocument()
    expect(within(box).getByText(/an estimate/)).toBeInTheDocument()
  })

  it('compares one holding on its own page', async () => {
    served.routes['/api/benchmark'] = (q) => json({
      fund: 'UTI Nifty 50 Index Fund, Direct Plan, Growth', scheme_code: '120716', dividends_included: true, message: null,
      compared: q.get('asset_id') === '54'
        ? { from: '2023-03-15', priced_on: '2026-12-24', your_value: 5136728.4, your_xirr: 0.045972, fund_value: 5400000, fund_xirr: 0.062 }
        : null,
    })
    openApp('/assets/detail?id=54')
    const box = await section()
    expect(await within(box).findByText('₹54.0 L')).toBeInTheDocument()
    expect(served.calls.some((c) => c.url.includes('/api/benchmark?asset_id=54'))).toBe(true)
  })

  it('says why when there is nothing to show', async () => {
    served.routes['/api/benchmark'] = () => json({
      fund: 'UTI Nifty 50 Index Fund, Direct Plan, Growth', scheme_code: '120716', dividends_included: true, compared: null,
      message: "The index fund's prices could not be fetched. Try again later.",
    })
    openApp('/')
    const box = await section()
    expect(await within(box).findByText("The index fund's prices could not be fetched. Try again later.")).toBeInTheDocument()
  })

  it('says so when more was taken out than the fund would hold', async () => {
    served.routes['/api/benchmark'] = () => json({
      fund: 'UTI Nifty 50 Index Fund, Direct Plan, Growth', scheme_code: '120716', dividends_included: true, message: null,
      compared: { from: '2024-01-01', priced_on: '2026-12-24', your_value: 500000, your_xirr: 0.3, fund_value: -100000, fund_xirr: null },
    })
    openApp('/')
    const box = await section()
    expect(await within(box).findByText(/more was taken out than the fund would have held/)).toBeInTheDocument()
  })
})
