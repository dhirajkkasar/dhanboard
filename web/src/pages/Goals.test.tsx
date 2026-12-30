// Goals and family info against the Rust server's own answers on the made-up demo database.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { screen, waitFor, within } from '@testing-library/react'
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

const sent = (path: string, method: string) => served.calls.filter((c) => c.url.split('?')[0] === path && c.init.method === method)

describe('goals', () => {
  it('lists each goal with where it stands, and the holdings in none', async () => {
    openApp('/goals')
    for (const g of fixtures.goals) expect(await screen.findByRole('link', { name: new RegExp(g.name) })).toHaveAttribute('href', `/goals/detail?id=${g.id}`)
    expect(screen.getAllByText('Behind')).toHaveLength(3)
    expect(screen.getByText('On track')).toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'Not in any goal' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Whose holdings/ })).toBeNull()
  })

  it('adds a goal with the usual growth', async () => {
    const user = userEvent.setup()
    served.routes['/api/goals'] = (_q, init) => (init.method === 'POST' ? json({ ...fixtures.goals[0], id: 9 }, 201) : json(fixtures.goals))
    openApp('/goals')
    await user.click(await screen.findByRole('button', { name: 'Add a goal' }))
    await user.type(screen.getByLabelText('Name'), 'Made-up trip')
    await user.type(screen.getByLabelText('Amount needed, ₹'), '300000')
    await user.type(screen.getByLabelText('Needed by'), '2028-06-30')
    await user.click(screen.getByRole('button', { name: 'Add goal' }))
    await waitFor(() => expect(sent('/api/goals', 'POST')).toHaveLength(1))
    expect(JSON.parse(String(sent('/api/goals', 'POST')[0].init.body))).toEqual({
      name: 'Made-up trip', target_amount_inr: 300000, target_date: '2028-06-30', monthly_contribution_inr: 0, assumed_return_pct: 12,
    })
  })

  it('shares a holding out between goals', async () => {
    const user = userEvent.setup()
    served.routes['/api/goals/allocations'] = () => json(fixtures.goals)
    const router = openApp('/goals?tab=assign')
    const share = await screen.findByRole('combobox', { name: 'MSFT, share for Wealth Corpus' })
    await user.selectOptions(share, '100')
    await user.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() => expect(sent('/api/goals/allocations', 'PUT')).toHaveLength(1))
    const body = JSON.parse(String(sent('/api/goals/allocations', 'PUT')[0].init.body)) as { holdings: { asset_id: number; shares: Record<string, number> }[] }
    expect(body.holdings).toEqual([{ asset_id: 54, shares: { 4: 100 } }])
    await waitFor(() => expect(router.state.location.search).toEqual({}))
  })
})

describe('a goal', () => {
  it('shows where it is heading, and tries other numbers before saving them', async () => {
    const user = userEvent.setup()
    served.routes['/api/goals/1'] = (q, init) => {
      if (init.method === 'PUT') return json(fixtures.goal1)
      return json(q.has('monthly') ? { ...fixtures.goal1, what_if: { projected_inr: 53802463.59, status: 'ON_TRACK', extra_monthly_inr: null } } : fixtures.goal1)
    }
    openApp('/goals/detail?id=1')
    expect(await screen.findByRole('heading', { name: 'Retirement Fund' })).toBeInTheDocument()
    expect(screen.getByText('Still needed').nextSibling).toHaveTextContent('₹4.92 Cr')
    expect(screen.getByText('Projected in 2048').nextSibling).toHaveTextContent('₹69.4 L')
    for (const a of fixtures.goal1.allocations) expect(screen.getByRole('link', { name: a.asset_name })).toHaveAttribute('href', `/assets/detail?id=${a.asset_id}`)
    const monthly = screen.getByLabelText('Added every month, ₹')
    await user.clear(monthly)
    await user.type(monthly, '50000')
    expect(await screen.findByText('₹5.38 Cr')).toBeInTheDocument()
    expect(served.calls.some((c) => c.url === '/api/goals/1?monthly=50000&return_pct=11')).toBe(true)
    expect(sent('/api/goals/1', 'PUT')).toHaveLength(0)
    await user.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() => expect(sent('/api/goals/1', 'PUT')).toHaveLength(1))
    expect(JSON.parse(String(sent('/api/goals/1', 'PUT')[0].init.body))).toEqual({ monthly_contribution_inr: 50000, assumed_return_pct: 11 })
  })

  it('is deleted only after a second press', async () => {
    const user = userEvent.setup()
    served.routes['/api/goals/1'] = (_q, init) => (init.method === 'DELETE' ? new Response(null, { status: 204 }) : json(fixtures.goal1))
    const router = openApp('/goals/detail?id=1')
    await user.click(await screen.findByRole('button', { name: 'Delete' }))
    expect(sent('/api/goals/1', 'DELETE')).toHaveLength(0)
    await user.click(screen.getByRole('button', { name: 'Delete goal' }))
    await waitFor(() => expect(router.state.location.pathname).toBe('/goals'))
    expect(sent('/api/goals/1', 'DELETE')).toHaveLength(1)
    // The list loads again, without the goal.
    const del = served.calls.findIndex((c) => c.init.method === 'DELETE')
    await waitFor(() => expect(served.calls.slice(del + 1).some((c) => c.url === '/api/goals')).toBe(true))
  })
})

describe('family info', () => {
  it('lists the cards by section and the holdings no card mentions', async () => {
    openApp('/personal-info')
    expect(await screen.findByRole('heading', { name: 'Family info' })).toBeInTheDocument()
    expect(await screen.findByRole('button', { name: /^SBI Savings Account/, expanded: false })).toBeInTheDocument()
    const gaps = screen.getByRole('heading', { name: 'No card mentions these yet' }).closest('section')!
    expect(within(gaps).getByText('GOOGL')).toBeInTheDocument()
  })

  it('keeps numbers hidden until asked, and always in private mode', async () => {
    const user = userEvent.setup()
    openApp('/personal-info')
    const toggle = await screen.findByRole('button', { name: /^SBI Savings Account/, expanded: false })
    await user.click(toggle)
    const card = toggle.parentElement!
    // What the screen shows; a copy for paper sits beside each number, hidden on screen.
    const onScreen = () => [...card.querySelectorAll('span.print\\:hidden')].map((e) => e.textContent).join(' | ')
    expect(onScreen()).not.toContain('XXXX XXXX 4521')
    await user.click(within(card).getByRole('button', { name: /^Show account/i }))
    expect(onScreen()).toContain('XXXX XXXX 4521')
    await user.click(screen.getByRole('button', { name: 'Hide amounts' }))
    expect(within(card).queryAllByRole('button', { name: /^Show / })).toHaveLength(0)
    expect(card).not.toHaveTextContent('XXXX XXXX 4521')    // on paper too
  })

  it('hides every number and amount on a card in private mode, closed and open', async () => {
    const user = userEvent.setup()
    openApp('/personal-info')
    const toggle = await screen.findByRole('button', { name: /^LIC Term Plan/, expanded: false })
    expect(toggle).toHaveTextContent('₹1,00,00,000')
    await user.click(screen.getByRole('button', { name: 'Hide amounts' }))
    expect(toggle).not.toHaveTextContent(/\d/)
    await user.click(toggle)
    expect(toggle.parentElement!.textContent).not.toMatch(/\d/)
    expect(within(toggle.parentElement!).queryAllByRole('button', { name: /^Copy / })).toHaveLength(0)
  })

  it('adds a card', async () => {
    const user = userEvent.setup()
    served.routes['/api/family-info'] = (_q, init) => (init.method === 'POST' ? json({ id: 99 }, 201) : json(fixtures.familyInfo))
    openApp('/personal-info')
    await user.click(await screen.findByRole('button', { name: 'Add a card' }))
    const dialog = screen.getByRole('dialog')
    // The name field takes the focus when the form opens.
    const name = document.activeElement as HTMLInputElement
    expect(dialog).toContainElement(name)
    await user.clear(name)
    await user.type(name, 'Made-up bank')
    await user.click(dialog.querySelector<HTMLButtonElement>('button[type=submit]')!)
    await waitFor(() => expect(sent('/api/family-info', 'POST')).toHaveLength(1))
    expect(JSON.parse(String(sent('/api/family-info', 'POST')[0].init.body))).toMatchObject({ category: 'BANK', label: 'Made-up bank' })
  })
})
