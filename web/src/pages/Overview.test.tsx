// The overview against the Rust server's own answers on the made-up demo database.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { screen, waitFor, within } from '@testing-library/react'
import { formatINRShort } from '@/lib/format'
import { json } from '@/test/server'
import userEvent from '@testing-library/user-event'
import { fixtures, openApp, serve, type Served } from '@/test/server'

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

const section = (name: string) => screen.getByRole('heading', { name }).closest('section')!

describe('the overview', () => {
  it('shows net worth and its figures as the server worked them out', async () => {
    const errors = vi.spyOn(console, 'error')
    openApp('/')
    expect(await screen.findByText('₹2.11 Cr')).toBeInTheDocument()
    expect(screen.getByText('₹2,10,84,500')).toBeInTheDocument()
    expect(screen.getByText('₹1.89 Cr')).toBeInTheDocument()                // invested
    expect(screen.getByText('+₹23.4 L')).toBeInTheDocument()                // gain on what is held
    expect(screen.getByText('+12.4%')).toBeInTheDocument()
    expect(screen.getByText('+₹40.3 L')).toBeInTheDocument()                // all-time P&L
    expect(screen.getByText('+4.0%')).toBeInTheDocument()                   // XIRR
    expect(errors).not.toHaveBeenCalled()
  })

  it('lists what needs attention', async () => {
    openApp('/')
    const att = (await screen.findByRole('heading', { name: 'Needs attention' })).closest('section')!
    expect(await within(att).findByText('Equity is 31.1 points below your target')).toBeInTheDocument()
    expect(await within(att).findByText('Bengaluru Apartment (Whitefield) has an old value')).toBeInTheDocument()
    expect(within(att).getByText('11 months')).toBeInTheDocument()
    expect(within(att).getByText('Unrecognised file needs your check')).toBeInTheDocument()
  })

  it('shows each type’s share and result, largest first', async () => {
    openApp('/')
    await screen.findByText('₹2.11 Cr')
    const types = section('What each type returned')
    const names = within(types).getAllByRole('link').map((a) => a.querySelector('b')?.textContent).filter(Boolean)
    expect(names.slice(0, 3)).toEqual(['Real estate', 'US stocks', 'EPF'])
    expect(within(types).getByRole('link', { name: /Real estate/ })).toHaveAttribute('href', '/holdings?type=REAL_ESTATE')
    // A type with nothing held now is left out.
    expect(names).not.toContain('Mutual funds')
  })

  it('shows the best and worst holdings', async () => {
    openApp('/')
    const list = (await screen.findByRole('heading', { name: 'Best and worst' })).closest('section')!
    const best = fixtures.portfolio.gainers.gainers[0]
    expect(within(list).getByRole('link', { name: /SGBJUN29II/ })).toHaveAttribute('href', `/assets/detail?id=${best.asset_id}`)
    expect(within(list).getByText('+98.2%')).toBeInTheDocument()
    expect(within(list).getByText('\u221284.2%')).toBeInTheDocument()
  })

  it('compares the classes with their targets', async () => {
    openApp('/')
    const alloc = (await screen.findByRole('heading', { name: 'Asset allocation' })).closest('section')!
    expect(within(alloc).getByText(/Equity is outside your range/)).toBeInTheDocument()
    expect(within(alloc).getByText('28.9%')).toBeInTheDocument()
  })

  it('saves new targets for the household', async () => {
    const user = userEvent.setup()
    let sent: unknown = null
    served.routes['/api/portfolio/targets'] = (_q, init) => {
      sent = JSON.parse(String(init.body))
      return new Response(JSON.stringify(fixtures.portfolio.allocation), { status: 200 })
    }
    openApp('/')
    await user.click(await screen.findByRole('button', { name: 'Edit targets' }))
    const equity = screen.getByRole('spinbutton', { name: 'Equity target, percent' })
    await user.clear(equity)
    await user.type(equity, '55')
    await user.click(screen.getByRole('button', { name: 'Save targets' }))
    expect(sent).toMatchObject({ targets: { EQUITY: 55, DEBT: 30 }, band: 5 })
    const put = served.calls.findIndex((c) => c.url.startsWith('/api/portfolio/targets') && c.init.method === 'PUT')
    expect(put).toBeGreaterThan(-1)
    // The form closes and the figures load again.
    expect(await screen.findByRole('button', { name: 'Edit targets' })).toBeInTheDocument()
    await waitFor(() => expect(served.calls.slice(put + 1).some((c) => c.url.startsWith('/api/portfolio?'))).toBe(true))
  })

  it('follows whose holdings are chosen', async () => {
    const user = userEvent.setup()
    openApp('/')
    await screen.findByText('₹2.11 Cr')
    await user.click(screen.getByRole('button', { name: 'Whose holdings: Everyone' }))
    await user.click(screen.getByRole('button', { name: 'Only Ravi Tester' }))
    expect(await screen.findByRole('heading', { name: 'Net worth, Ravi Tester' })).toBeInTheDocument()
    // Ravi's own figures, and none of everyone's.
    expect(await screen.findByText(formatINRShort(fixtures.holdings2.total.current_value))).toBeInTheDocument()
    expect(screen.queryByText('₹2.11 Cr')).toBeNull()
    expect(served.calls.some((c) => c.url.startsWith('/api/holdings?member_ids=2'))).toBe(true)
    expect(served.calls.some((c) => c.url.startsWith('/api/portfolio?member_ids=2'))).toBe(true)
  })

  it('hides every amount in private mode', async () => {
    const user = userEvent.setup()
    openApp('/')
    await screen.findByText('₹2.11 Cr')
    await user.click(screen.getByRole('button', { name: 'Hide amounts' }))
    expect(screen.queryByText('₹2.11 Cr')).toBeNull()
    expect(document.body.textContent).not.toMatch(/₹\s?\d/)
  })

  it('names a holding with no value, which net worth leaves out', async () => {
    const user = userEvent.setup()
    const holdings = structuredClone(fixtures.holdings)
    const [bond, closed] = holdings.holdings.filter((h) => h.is_active && h.current_value !== null)
    Object.assign(bond, { name: 'My gold bond', invested: 310000, current_value: null, current_pnl: null })
    Object.assign(closed, { name: 'Sold long ago', is_active: false, invested: null, current_value: null })
    served.routes['/api/holdings'] = () => json(holdings)
    openApp('/')
    const att = (await screen.findByRole('heading', { name: 'Needs attention' })).closest('section')!
    const item = await within(att).findByRole('link', { name: /My gold bond has no value/ })
    expect(item).toHaveTextContent('Net worth leaves it out. ₹3.1 L was invested')
    expect(item).toHaveAttribute('href', `/assets/detail?id=${bond.asset_id}`)
    expect(within(att).queryByText(/Sold long ago/)).toBeNull()
    await user.click(screen.getByRole('button', { name: 'Hide amounts' }))
    expect(within(att).queryByText(/3\.1 L/)).toBeNull()
  })

  it('names a deposit that matures soon, and gains that can still be booked tax-free', async () => {
    const holdings = structuredClone(fixtures.holdings)
    const fd = holdings.holdings.find((h) => h.name === 'SBI FD — Family 2027')!
    fd.matures_on = '2027-01-10'
    served.routes['/api/holdings'] = () => json(holdings)
    served.routes['/api/tax/1/2026-27'] = () => json({
      harvest: { fy: '2026-27', opportunities: [], loss_totals: { loss: 0, tax_saved: 0 },
        profit: { exemption_limit: 125000, exemption_used: 25000, exemption_remaining: 100000, opportunities: [{ asset_id: 9 }] } },
      harvest_message: null,
    })
    // One member's tax page failing leaves the other's item.
    served.routes['/api/tax/2/2026-27'] = () => json({ error: { code: 'UNWORKABLE', message: 'No rules' } }, 422)
    openApp('/')
    const att = (await screen.findByRole('heading', { name: 'Needs attention' })).closest('section')!
    expect(await within(att).findByText('SBI FD — Family 2027 matures on 10 Jan 2027')).toBeInTheDocument()
    expect(within(att).getByText('14 days')).toBeInTheDocument()
    expect(await within(att).findByText('₹1,00,000 of gains can still be booked tax-free')).toBeInTheDocument()
    expect(within(att).getByRole('link', { name: /tax-free/ })).toHaveAttribute('href', '/tax?tab=save&member=1')
  })

  describe('with nothing saved yet', () => {
    const empty = {
      holdings: [],
      groups: { asset_type: [], asset_class: [], member: [] },
      total: { invested: 0, current_value: 0, current_pnl: 0, alltime_pnl: 0, xirr: null, open_count: 0, closed_count: 0, closed: { put_in: 0, cashed_out: 0, alltime_pnl: 0, xirr: null } },
    }

    it('offers the demo or adding your data, each with its command', async () => {
      served.routes['/api/holdings'] = () => json(empty)
      openApp('/')
      const start = (await screen.findByRole('heading', { name: 'Get started' })).closest('section')!
      expect(within(start).getByRole('heading', { name: 'Try the demo' })).toBeInTheDocument()
      expect(within(start).getByText('./dhan demo demo.db')).toBeInTheDocument()
      expect(within(start).getByText('DHANBOARD_DB=demo.db INBOX_SYNC_ENABLED=0 ./dhanboard-server')).toBeInTheDocument()
      expect(within(start).getByRole('heading', { name: 'Add your data' })).toBeInTheDocument()
      expect(within(start).getByText('./dhan quick-start')).toBeInTheDocument()
      expect(screen.queryByRole('heading', { name: 'What each type returned' })).toBeNull()
    })

    it('gives the PowerShell commands when the server runs on Windows', async () => {
      served.routes['/api/holdings'] = () => json(empty)
      served.routes['/api/meta'] = () => json({ ...fixtures.meta, system: 'windows' })
      openApp('/')
      const start = (await screen.findByRole('heading', { name: 'Get started' })).closest('section')!
      expect(await within(start).findByText('.\\dhan.exe demo demo.db')).toBeInTheDocument()
      expect(within(start).getByText('$env:DHANBOARD_DB = "demo.db"; $env:INBOX_SYNC_ENABLED = "0"; .\\dhanboard-server.exe')).toBeInTheDocument()
      expect(within(start).getByText('.\\dhan.exe quick-start')).toBeInTheDocument()
      expect(within(start).getAllByText(/PowerShell/).length).toBeGreaterThan(0)
      expect(within(start).queryByText('./dhan quick-start')).toBeNull()
    })

    it('is not offered when holdings are saved', async () => {
      openApp('/')
      await screen.findByText('₹2.11 Cr')
      expect(screen.queryByRole('heading', { name: 'Get started' })).toBeNull()
    })

    it('is not offered when only the people chosen have nothing', async () => {
      localStorage.setItem('selectedMemberIds', '[2]')
      served.routes['/api/holdings'] = (q) => json(q.get('member_ids') === '2' ? empty : fixtures.holdings)
      openApp('/')
      await screen.findByRole('heading', { name: 'What each type returned' })
      expect(screen.queryByRole('heading', { name: 'Get started' })).toBeNull()
    })
  })
})
