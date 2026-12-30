// One holding's page against the Rust server's own answers on the made-up demo database.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { fixtures, json, openApp, serve, type Served } from '@/test/server'

let served: Served

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(new Date('2026-12-27T10:00:00'))
  served = serve()
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

describe('a holding', () => {
  it('shows a share holding’s value, units and transactions', async () => {
    openApp('/assets/detail?id=54')
    expect(await screen.findByRole('heading', { name: 'MSFT' })).toBeInTheDocument()
    expect(screen.getByRole('link', { name: '← US stocks' })).toHaveAttribute('href', '/holdings?type=STOCK_US')
    expect(screen.getAllByText('₹26,52,300')).toHaveLength(2)                // value, as Holdings has it, and in the sum below
    expect(screen.getByText('Invested').nextSibling).toHaveTextContent('₹23,76,251')
    expect(screen.getByText('+5.8%')).toBeInTheDocument()                    // XIRR
    expect(screen.getByText('63')).toBeInTheDocument()                      // units
    expect(screen.getByText(/at ₹42,100.00, cost ₹37,718.27/)).toBeInTheDocument()
    const rows = within(await screen.findByRole('table')).getAllByRole('row')
    expect(rows).toHaveLength(1 + 5)
  })

  it('shows the tax lots still held', async () => {
    const user = userEvent.setup()
    openApp('/assets/detail?id=54')
    await user.click(await screen.findByRole('tab', { name: 'Tax lots' }))
    const held = (await screen.findByRole('heading', { name: 'Still held' })).closest('section')!
    const lot = fixtures.asset54Lots.open_lots.items[0]
    expect(within(held).getAllByRole('row')).toHaveLength(1 + fixtures.asset54Lots.open_lots.total)
    expect(within(held).getAllByText('Long-term').length).toBeGreaterThan(0)
    expect(within(held).getByText(`${lot.holding_days} days`)).toBeInTheDocument()
    expect(within(held).getByText('+₹1,02,476')).toBeInTheDocument()
  })

  it('shows a deposit’s term', async () => {
    openApp('/assets/detail?id=52')
    expect(await screen.findByRole('heading', { name: 'Canara Bank FD 2027' })).toBeInTheDocument()
    expect(screen.getByText('Opened 7 Jul 2025')).toBeInTheDocument()
    expect(screen.getByText('Matures 7 Jul 2027')).toBeInTheDocument()
    expect(screen.getByText(/Canara Bank, 6.6% a year\. Pays ₹59,274 at maturity\./)).toBeInTheDocument()
    expect(screen.queryByRole('tab', { name: 'Tax lots' })).toBeNull()
  })

  it('names the goals a holding counts towards, and takes a new value', async () => {
    const user = userEvent.setup()
    let sent: { body: unknown; url: string } | null = null
    served.routes['/api/assets/10/valuations'] = (q, init) => {
      if (q.get('confirm') !== 'true') return json({ error: { code: 'CONFIRMATION_NEEDED', message: 'Nothing checks what you type here.' } }, 409)
      sent = { body: JSON.parse(String(init.body)), url: q.toString() }
      return json({ id: 99, asset_id: 10, date: '2026-12-27', value_inr: 9000000, source: 'manual', notes: null }, 201)
    }
    openApp('/assets/detail?id=10')
    expect(await screen.findByRole('link', { name: 'Wealth Corpus' })).toHaveAttribute('href', '/goals/detail?id=4')
    expect(screen.getByText('Last valued 31 Dec 2025')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Update value' }))
    await user.type(screen.getByLabelText('Value, ₹'), '9000000')
    await user.click(screen.getByRole('button', { name: 'Save value' }))
    expect(await screen.findByText('Nothing checks what you type here.')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Save anyway' }))
    await vi.waitFor(() => expect(sent).toEqual({ body: { date: '2026-12-27', value_inr: 9000000 }, url: 'confirm=true' }))
    expect(screen.queryByRole('button', { name: 'Save anyway' })).toBeNull()
  })

  it('notes the EPF pension share that is not counted, and pages through its entries', async () => {
    const user = userEvent.setup()
    openApp('/assets/detail?id=46')
    expect(await screen.findByText(/Pension \(EPS\):/)).toHaveTextContent('₹51,508 paid in')
    const table = await screen.findByRole('table')
    expect(within(table).getAllByText('Pension Contribution (EPS)').length).toBeGreaterThan(0)
    expect(screen.getByText('1 of 6')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Older' }))
    expect(await screen.findByText('2 of 6')).toBeInTheDocument()
    expect(served.calls.some((c) => c.url === '/api/assets/46/transactions?page=2&page_size=25')).toBe(true)
    expect(within(screen.getByRole('table')).getAllByRole('row')[1]).toHaveTextContent('31 Jul 2025')
  })

  it('hides amounts in the name in private mode, and keeps the maturity amount', async () => {
    const user = userEvent.setup()
    openApp('/assets/detail?id=53')
    expect(await screen.findByRole('heading', { name: 'Canara Bank RD — Monthly ₹6k' })).toBeInTheDocument()
    expect(screen.getByText(/Paid ₹1,54,757 at maturity/)).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Hide amounts' }))
    expect(screen.getByRole('heading', { name: 'Canara Bank RD — Monthly ₹ •••••' })).toBeInTheDocument()
    expect(document.body.textContent).not.toMatch(/₹\s?\d/)
  })

  it('says when the address has no holding in it', async () => {
    openApp('/assets/detail?id=abc')
    expect(await screen.findByText(/This link has no holding in it/)).toBeInTheDocument()
  })

  it('says when the holding is not there', async () => {
    openApp('/assets/detail?id=999')
    expect(await screen.findByRole('alert')).toHaveTextContent('Asset 999 not found')
  })
})
