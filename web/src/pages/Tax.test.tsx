// The tax page against the Rust server's own answers on the made-up demo database.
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

describe('tax', () => {
  it('shows what is still to pay this year, and what is taxed', async () => {
    const user = userEvent.setup()
    openApp('/tax')
    expect(await screen.findByText('Still to pay, 2026-27')).toBeInTheDocument()
    expect((await screen.findAllByText('₹28,098')).length).toBeGreaterThan(0)
    expect(screen.getByText('15 Mar 2027')).toBeInTheDocument()
    const taxed = screen.getByRole('heading', { name: 'What is taxed' }).closest('section')!
    await user.click(within(taxed).getByRole('button', { name: 'Interest' }))
    expect(within(taxed).getByRole('link', { name: 'SBI FD — Family 2027' })).toHaveAttribute('href', '/assets/detail?id=52')
    // The tax page has its own choice of person.
    expect(screen.queryByRole('button', { name: /Whose holdings/ })).toBeNull()
    expect(screen.getByRole('group', { name: 'Whose tax' })).toBeInTheDocument()
  })

  it('shows an ended year as an estimate, with a way to file', async () => {
    const user = userEvent.setup()
    openApp('/tax')
    await screen.findByRole('heading', { name: 'What is taxed' })
    await user.selectOptions(screen.getByRole('combobox', { name: /Year/ }), '2025-26')
    expect(await screen.findByText('Estimated tax, 2025-26')).toBeInTheDocument()
    expect((await screen.findAllByText('₹39,168')).length).toBeGreaterThan(0)
    // The tab, and the link in the sentence.
    for (const link of screen.getAllByRole('link', { name: 'File a return' })) expect(link.getAttribute('href')).toMatch(/^\/itr\?member=1/)
  })

  it('follows the person chosen, in the address', async () => {
    const user = userEvent.setup()
    const router = openApp('/tax')
    await screen.findByRole('heading', { name: 'What is taxed' })
    await user.click(screen.getByRole('button', { name: 'Ravi Tester' }))
    await waitFor(() => expect(router.state.location.search).toMatchObject({ member: 2 }))
    await waitFor(() => expect(served.calls.some((c) => c.url === '/api/tax/2/2026-27')).toBe(true))
  })

  it('adds a payment and the page loads again', async () => {
    const user = userEvent.setup()
    served.routes['/api/tax/1/2026-27/payments'] = () => json({ id: 5, kind: 'ADVANCE', amount_inr: 10000, paid_on: '2026-12-15', reference: null, description: null }, 201)
    openApp('/tax')
    await screen.findByRole('heading', { name: 'What is taxed' })
    const loads = () => served.calls.filter((c) => c.url === '/api/tax/1/2026-27').length
    const before = loads()
    await user.click(screen.getByRole('button', { name: 'Add a payment' }))
    await user.selectOptions(screen.getByLabelText('Kind'), 'ADVANCE')
    await user.type(screen.getByLabelText('Amount, ₹'), '10000')
    await user.type(screen.getByLabelText('Paid on'), '2026-12-15')
    await user.click(screen.getByRole('button', { name: 'Add payment' }))
    await waitFor(() => expect(sent('/api/tax/1/2026-27/payments', 'POST')).toHaveLength(1))
    expect(JSON.parse(String(sent('/api/tax/1/2026-27/payments', 'POST')[0].init.body))).toEqual({
      kind: 'ADVANCE', amount_inr: 10000, paid_on: '2026-12-15', reference: null, description: null,
    })
    await waitFor(() => expect(loads()).toBeGreaterThan(before))
  })

  it('changes the income typed in for the year', async () => {
    const user = userEvent.setup()
    served.routes['/api/tax/1/2026-27/income'] = () => json({ ok: true })
    openApp('/tax')
    await screen.findByRole('heading', { name: 'What is taxed' })
    await user.click(screen.getByRole('button', { name: /^Change|^Add other income/ }))
    const salary = screen.getByLabelText(/^Salary for the year, ₹/)
    await user.clear(salary)
    await user.type(salary, '1600000')
    await user.click(within(salary.closest('form')!).getByRole('button', { name: 'Save' }))
    await waitFor(() => expect(sent('/api/tax/1/2026-27/income', 'PUT')).toHaveLength(1))
    expect(JSON.parse(String(sent('/api/tax/1/2026-27/income', 'PUT')[0].init.body)).other_income).toMatchObject({ SALARY: 1600000 })
  })

  it('lists the losses that can save tax this year', async () => {
    openApp('/tax?tab=save&member=1')
    const losses = (await screen.findByRole('heading', { name: 'Losses you can use' })).closest('section')!
    for (const o of fixtures.tax1.harvest!.opportunities) expect(within(losses).getByRole('link', { name: o.asset_name })).toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'Gains you can take tax-free' })).toBeInTheDocument()
  })

  it('hides every amount in private mode, on both tabs and in the payments', async () => {
    const user = userEvent.setup()
    openApp('/tax')
    await screen.findByRole('heading', { name: 'What is taxed' })
    await user.click(screen.getByRole('button', { name: 'Hide amounts' }))
    const shown = () => document.querySelector('main')!.textContent!.replace('₹10,000 or more', '')
    expect(shown()).not.toMatch(/₹\s?\d/)
    await user.selectOptions(screen.getByRole('combobox', { name: /Year/ }), '2025-26')
    expect((await screen.findAllByText('•••••')).length).toBeGreaterThan(0)
    await screen.findByRole('heading', { name: 'Already paid' })
    expect(shown()).not.toMatch(/₹\s?\d/)
    for (const b of screen.queryAllByRole('button', { name: /^Remove / })) expect(b.getAttribute('aria-label')).not.toMatch(/\d/)
    await user.click(screen.getByRole('link', { name: 'Save tax' }))
    await screen.findByRole('heading', { name: 'Losses you can use' })
    expect(shown()).not.toMatch(/₹\s?\d/)
  })

  it('says why there is nothing to sell, rather than show nothing', async () => {
    served.routes['/api/tax/1/2026-27'] = () => json({ ...fixtures.tax1, harvest: null, harvest_message: 'A price is missing.' })
    openApp('/tax?tab=save&member=1')
    expect(await screen.findByText('A price is missing.')).toBeInTheDocument()
  })

  it('removes a payment after a second press', async () => {
    const user = userEvent.setup()
    served.routes['/api/tax/payments/7'] = () => new Response(null, { status: 204 })
    const year = structuredClone(fixtures.tax1)
    year.summary.estimate.payments = [{ id: 7, kind: 'TDS', amount_inr: 5000, paid_on: null, reference: null, description: 'Made-up bank' }] as never
    served.routes['/api/tax/1/2026-27'] = () => json(year)
    openApp('/tax')
    await user.click(await screen.findByRole('button', { name: 'Remove Tax deducted (TDS) of ₹5,000' }))
    expect(sent('/api/tax/payments/7', 'DELETE')).toHaveLength(0)
    await user.click(screen.getByRole('button', { name: 'Remove it' }))
    await waitFor(() => expect(sent('/api/tax/payments/7', 'DELETE')).toHaveLength(1))
  })
})
