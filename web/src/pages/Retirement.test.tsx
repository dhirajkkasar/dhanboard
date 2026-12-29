// The retirement planner: every assumption on screen, the plan the server works out, and
// what it says when it cannot work one out. Every figure is made up.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { json, openApp, serve, type Served } from '@/test/server'

let served: Served

/** A box by the start of its label: a hint under the box is part of its name. */
const labelled = (label: string) => new RegExp(`^${label.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}`)

const assumptions = {
  age_now: 0, retire_at: 60, plan_to: 85, monthly_spending: 0, monthly_saving: 0, inflation_pct: 6,
  return_before_pct: 10, return_after_pct: 7, epf_pct: 8.25, ppf_pct: 7.1, nps_annuity_pct: 20, annuity_rate_pct: 6,
}
const pots = [
  { kind: 'PPF', label: 'Made-up PPF', value: 1250000, matures_on: '2035-04-01' },
  { kind: 'EPF', label: 'EPF', value: 4000000, matures_on: null },
  { kind: 'NPS', label: 'NPS', value: 1000000, matures_on: null },
  { kind: 'OTHER', label: 'Everything else', value: 6000000, matures_on: null },
]
const start = { pots, property: 8500000, assumptions, plan: null, problem: null }
const runsOut = {
  ...start,
  assumptions: { ...assumptions, age_now: 50, monthly_spending: 150000 },
  plan: {
    spending_at_retirement: 268627, at_retirement: 30440406, annuity_monthly: 2688, runs_out_at: 69, extra_monthly: 206314,
    by_age: [{ age: 50, total: 12250000 }, { age: 55, total: 19500000 }, { age: 60, total: 30440406 }, { age: 65, total: 20000000 }, { age: 70, total: 0 }],
  },
}
const lasts = { ...runsOut, plan: { ...runsOut.plan, runs_out_at: null, extra_monthly: 0 } }

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(new Date('2026-12-27T10:00:00'))
  localStorage.clear()
  served = serve()
  served.routes['/api/retirement'] = (q) => json(q.has('age_now') ? (q.get('monthly_spending') === '1' ? lasts : runsOut) : start)
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

describe('retirement', () => {
  it('starts from the holdings and shows every assumption, asking for the age and spending first', async () => {
    openApp('/goals/retirement')
    expect(await screen.findByRole('heading', { name: 'Retirement' })).toBeInTheDocument()
    await waitFor(() => expect(screen.getByLabelText('Retire at')).toHaveValue(60))
    for (const label of ['Plan to age', 'Prices rise a year, %', 'Growth a year until retirement, %', 'Growth a year after it, %',
      'EPF interest a year, %', 'PPF interest a year, %', 'Share of NPS that buys an annuity, %', 'Annuity pays a year, %']) {
      expect(screen.getByLabelText(labelled(label))).toBeInTheDocument()
    }
    expect(screen.getByText('Enter your age and your monthly spending to see the plan.')).toBeInTheDocument()
    const money = screen.getByRole('table', { name: 'What it starts from' })
    expect(within(money).getByText('Made-up PPF')).toBeInTheDocument()
    expect(within(money).getByText('From 1 Apr 2035')).toBeInTheDocument()
    expect(within(money).getByText('When you retire')).toBeInTheDocument()
    expect(screen.getByText(/not advice/)).toBeInTheDocument()
  })

  it('says when the money runs out and what more to save', async () => {
    const user = userEvent.setup()
    openApp('/goals/retirement')
    await user.type(await screen.findByLabelText('Your age now'), '50')
    await user.type(screen.getByLabelText('Spending a month, in today’s ₹'), '150000')
    expect(await screen.findByText('The money runs out at 69')).toBeInTheDocument()
    expect(screen.getByText(/Save ₹2,06,314 more a month until 60 for it to last to 85/)).toBeInTheDocument()
    await waitFor(() => {
      const sent = served.calls.map((c) => c.url).filter((u) => u.startsWith('/api/retirement?'))
      expect(sent.at(-1)).toContain('monthly_spending=150000')
    })
    // Kept in this browser for next time.
    expect(localStorage.getItem('retirement')).toContain('150000')
  })

  it('says when it lasts, and why it cannot work out a plan', async () => {
    const user = userEvent.setup()
    served.routes['/api/retirement'] = (q) => json(!q.has('age_now') ? start : q.get('plan_to') === '50'
      ? { ...start, problem: 'Plan to an age after retirement' } : lasts)
    openApp('/goals/retirement')
    await user.type(await screen.findByLabelText('Your age now'), '50')
    await user.type(screen.getByLabelText('Spending a month, in today’s ₹'), '1')
    expect(await screen.findByText('The money lasts to 85')).toBeInTheDocument()
    const planTo = screen.getByLabelText(labelled('Plan to age'))
    await user.clear(planTo)
    await user.type(planTo, '50')
    expect(await screen.findByText('Plan to an age after retirement')).toBeInTheDocument()
  })
})
