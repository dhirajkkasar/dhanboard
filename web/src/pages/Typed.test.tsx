// Property and physical gold, which are typed in: adding, buying more, selling, correcting and deleting.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { fixtures, json, openApp, serve, type Served } from '@/test/server'

let served: Served

/** Answers as the server does for what nothing checks: the risk first, then `body`. */
const confirmed = (body: unknown, status = 201) => (q: URLSearchParams) => (q.get('confirm') === 'true' ? json(body, status)
  : json({ error: { code: 'CONFIRMATION_NEEDED', message: 'Nothing checks what you type here.' } }, 409))
const sent = (method: string) => served.calls.filter((c) => c.init.method === method)
  .map((c) => ({ url: c.url, body: c.init.body ? JSON.parse(String(c.init.body)) as unknown : null }))

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(new Date('2026-12-27T10:00:00'))
  served = serve()
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

describe('adding what no statement has', () => {
  it('saves a property with its price and value together, once the risk is accepted', async () => {
    const user = userEvent.setup()
    served.routes['/api/assets'] = confirmed({ ...fixtures.asset10, id: 77, name: 'Flat in Pune' })
    openApp('/holdings')
    await user.click(await screen.findByRole('button', { name: 'Add a property' }))
    const form = screen.getByRole('form', { name: 'Add a property' })
    await user.type(within(form).getByLabelText('Name'), 'Flat in Pune')
    await user.selectOptions(within(form).getByLabelText('Whose'), String(fixtures.members[1].id))
    await user.type(within(form).getByLabelText(/^Price paid/), '7500000')
    await user.type(within(form).getByLabelText('Bought on'), '2020-01-15')
    await user.type(within(form).getByLabelText(/^Worth now/), '12000000')
    await user.click(within(form).getByRole('button', { name: 'Save' }))
    expect(await within(form).findByText('Nothing checks what you type here.')).toBeInTheDocument()
    // What is changed after the risk was shown is to be accepted again.
    await user.type(within(form).getByLabelText('Name'), ' 2')
    expect(within(form).queryByText('Nothing checks what you type here.')).toBeNull()
    await user.click(within(form).getByRole('button', { name: 'Save' }))
    await user.click(await within(form).findByRole('button', { name: 'Save anyway' }))
    expect(await screen.findByRole('link', { name: 'Flat in Pune' })).toHaveAttribute('href', '/assets/detail?id=77')
    expect(sent('POST').at(-1)).toEqual({ url: '/api/assets?confirm=true', body: {
      name: 'Flat in Pune 2', member_id: fixtures.members[1].id, asset_type: 'REAL_ESTATE', asset_class: 'REAL_ESTATE',
      first_txn: { type: 'CONTRIBUTION', date: '2020-01-15', amount_inr: 7500000 }, valuation: { date: '2026-12-27', value_inr: 12000000 },
    } })
  })

  it('saves gold by its grams, purity and price', async () => {
    const user = userEvent.setup()
    served.routes['/api/assets'] = confirmed({ ...fixtures.asset10, id: 78, name: 'Coins' })
    openApp('/holdings?type=GOLD')
    await user.click(await screen.findByRole('button', { name: 'Add physical gold' }))
    expect(screen.queryByRole('button', { name: 'Add a property' })).toBeNull()
    const form = screen.getByRole('form', { name: 'Add physical gold' })
    await user.type(within(form).getByLabelText('Name'), 'Coins')
    await user.selectOptions(within(form).getByLabelText('Purity'), 'Gold24k')
    await user.type(within(form).getByLabelText('Grams'), '10.5')
    await user.type(within(form).getByLabelText(/^Price per gram/), '6000')
    expect(within(form).getByText('₹63,000 in all.')).toBeInTheDocument()
    await user.type(within(form).getByLabelText('Bought on'), '2024-01-15')
    await user.click(within(form).getByRole('button', { name: 'Save' }))
    await user.click(await within(form).findByRole('button', { name: 'Save anyway' }))
    expect(await screen.findByText(/Its value shows after the next price update/)).toBeInTheDocument()
    expect(sent('POST').at(-1)?.body).toMatchObject({ identifier: 'Gold24k', first_txn: { type: 'BUY', date: '2024-01-15', units: 10.5, price_per_unit: 6000, amount_inr: 63000 } })
  })

  it('is offered below the list, not while searching', async () => {
    const user = userEvent.setup()
    openApp('/holdings')
    expect(await screen.findByRole('button', { name: 'Add a property' })).toBeInTheDocument()
    await user.type(screen.getByRole('searchbox'), 'x')
    expect(screen.queryByRole('button', { name: 'Add a property' })).toBeNull()
  })
})

describe('changing what was typed in', () => {
  const coins = { ...fixtures.asset10, id: 80, name: 'Coins', asset_type: 'GOLD', asset_class: 'GOLD', identifier: 'Gold22k', valuations: [], goals: [], returns: { ...fixtures.asset10.returns, total_units: 10 } }
  const bought = { id: 5, txn_id: 'x', asset_id: 80, type: 'BUY', date: '2024-01-15', units: 10, price_per_unit: 6000, forex_rate: null, amount_inr: -60000, charges_inr: 0, lot_id: null, notes: null, created_at: '2026-12-27T10:00:00' }

  beforeEach(() => {
    served.routes['/api/assets/80'] = () => json(coins)
    served.routes['/api/assets/80/transactions'] = (q, init) => (init.method === 'POST' ? confirmed(bought)(q) : json({ items: [bought], total: 1, page: 1, page_size: 25, total_pages: 1 }))
    served.routes['/api/assets/80/transactions/5'] = (q, init) => (init.method === 'DELETE' ? new Response(null, { status: 204 }) : confirmed(bought, 200)(q))
  })

  it('records a sale of no more than there is', async () => {
    const user = userEvent.setup()
    openApp('/assets/detail?id=80')
    await user.click(await screen.findByRole('button', { name: 'Sold it' }))
    const form = screen.getByRole('form', { name: 'Record a sale' })
    const grams = within(form).getByLabelText(/^Grams/)
    await user.type(grams, '11')
    expect(grams).toBeInvalid()
    await user.clear(grams)
    await user.type(grams, '10')
    expect(grams).toBeValid()
    await user.type(within(form).getByLabelText(/^Price per gram/), '9000')
    await user.click(within(form).getByRole('button', { name: 'Save' }))
    await user.click(await within(form).findByRole('button', { name: 'Save anyway' }))
    await waitFor(() => expect(screen.queryByRole('form')).toBeNull())
    expect(sent('POST').at(-1)).toEqual({ url: '/api/assets/80/transactions?settle=true&confirm=true', body: { type: 'SELL', date: '2026-12-27', units: 10, price_per_unit: 9000, amount_inr: 90000 } })
  })

  it('corrects an entry, and deletes one after asking', async () => {
    const user = userEvent.setup()
    openApp('/assets/detail?id=80')
    await user.click(await screen.findByRole('button', { name: 'Edit the entry of 15 Jan 2024' }))
    const form = screen.getByRole('form', { name: 'Correct this entry' })
    expect(within(form).getByLabelText(/^Grams/)).toHaveValue(10)
    await user.clear(within(form).getByLabelText(/^Grams/))
    await user.type(within(form).getByLabelText(/^Grams/), '8')
    await user.click(within(form).getByRole('button', { name: 'Save' }))
    await user.click(await within(form).findByRole('button', { name: 'Save anyway' }))
    await waitFor(() => expect(sent('PUT').at(-1)).toEqual({ url: '/api/assets/80/transactions/5?settle=true&confirm=true', body: { type: 'BUY', date: '2024-01-15', units: 8, price_per_unit: 6000, amount_inr: 48000 } }))

    await user.click(await screen.findByRole('button', { name: 'Delete the entry of 15 Jan 2024' }))
    expect(sent('DELETE')).toEqual([])
    await user.click(screen.getByRole('button', { name: 'Yes, delete' }))
    await waitFor(() => expect(sent('DELETE').map((c) => c.url)).toEqual(['/api/assets/80/transactions/5?settle=true&confirm=true']))
  })

  it('deletes a holding added by mistake, and goes back to the list', async () => {
    const user = userEvent.setup()
    openApp('/assets/detail?id=80')
    await user.click(await screen.findByRole('button', { name: 'Delete this holding' }))
    expect(screen.getByText(/cannot be undone/)).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Yes, delete' }))
    expect(await screen.findByRole('heading', { name: 'Holdings' })).toBeInTheDocument()
    expect(sent('DELETE').map((c) => c.url)).toEqual(['/api/assets/80?delete=true&confirm=true'])
  })

  it('has none of this for what a statement brings', async () => {
    openApp('/assets/detail?id=54')
    await screen.findByRole('table')
    expect(screen.queryByRole('button', { name: 'Sold it' })).toBeNull()
    expect(screen.queryByRole('button', { name: /^(Edit|Delete)/ })).toBeNull()
  })
})
