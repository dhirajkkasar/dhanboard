// The Family page's loans: about what is owed today, and when the EMI pays it off.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { fixtures, json, openApp, serve, type Served } from '@/test/server'

let served: Served

const homeLoan = {
  id: 90, member_id: 1, category: 'LOAN', label: 'Home Loan', notes: null, created_at: '2026-12-26T14:26:20.327303',
  fields: { Lender: 'Made-up Bank', 'Balance Owed': '25,00,000', 'Balance As Of': '05/04/2026', 'Interest Rate': '8.5', EMI: '30,000' },
}
const carLoan = { ...homeLoan, id: 91, label: 'Car Loan', fields: { Lender: 'Made-up Finance' } }

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(new Date('2026-12-27T10:00:00'))
  served = serve()
  served.routes['/api/family-info'] = () => json({ ...fixtures.familyInfo, cards: [...fixtures.familyInfo.cards, homeLoan, carLoan] })
  served.routes['/api/loans'] = () => json({ loans: [
    { card_id: 90, member_id: 1, label: 'Home Loan', owed: 2347512.4, paid_off: '2037-06-01', note: null },
    { card_id: 91, member_id: 1, label: 'Car Loan', owed: null, paid_off: null, note: 'Add "Balance Owed" and "Balance As Of" to work out what is owed' },
  ] })
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

describe('loans on the Family page', () => {
  it('says what is owed now and when the EMI pays it off', async () => {
    const user = userEvent.setup()
    openApp('/personal-info')
    const loans = (await screen.findByRole('heading', { name: 'Loans' })).closest('section')!
    await user.click(within(loans).getByRole('button', { name: /Home Loan/ }))
    expect(await within(loans).findByText(/About ₹23,47,512 owed now/)).toBeInTheDocument()
    expect(within(loans).getByText(/paid off in Jun 2037 at this EMI/)).toBeInTheDocument()
    await user.click(within(loans).getByRole('button', { name: /Car Loan/ }))
    expect(within(loans).getByText('Add "Balance Owed" and "Balance As Of" to work out what is owed')).toBeInTheDocument()
  })

  it('hides the amount in private mode', async () => {
    const user = userEvent.setup()
    openApp('/personal-info')
    const loans = (await screen.findByRole('heading', { name: 'Loans' })).closest('section')!
    await user.click(screen.getByRole('button', { name: 'Hide amounts' }))
    await user.click(within(loans).getByRole('button', { name: /Home Loan/ }))
    expect(await within(loans).findByText(/owed now/)).toBeInTheDocument()
    expect(within(loans).queryByText(/₹23,47,512/)).toBeNull()
  })
})
