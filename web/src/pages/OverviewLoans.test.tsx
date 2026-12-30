// Loans on the overview: what is owed comes off net worth, and each open loan is listed.
// The loans are made up; the holdings are the demo's.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { formatINR, formatINRShort } from '@/lib/format'
import { fixtures, json, openApp, serve, type Served } from '@/test/server'

let served: Served

const loans = [
  { card_id: 91, member_id: 1, label: 'Home Loan', owed: 3000000, paid_off: '2038-08-01', note: null },
  { card_id: 92, member_id: 2, label: 'Car Loan', owed: 300000, paid_off: '2028-06-01', note: null },
  { card_id: 93, member_id: null, label: 'Gold Loan', owed: null, paid_off: null, note: 'Add "Balance Owed" and "Balance As Of" to work out what is owed' },
]

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(new Date('2026-12-27T10:00:00'))
  served = serve()
  served.routes['/api/loans'] = () => json({ loans })
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

describe('loans on the overview', () => {
  it('takes what is owed off net worth and lists every open loan', async () => {
    openApp('/')
    const holdings = fixtures.holdings.total.current_value
    expect(await screen.findByText(formatINRShort(holdings - 3300000))).toBeInTheDocument()
    expect(screen.getByText(`${formatINR(holdings)} in holdings, less ${formatINR(3300000)} owed on loans.`)).toBeInTheDocument()
    expect(screen.getByText('1 loan has no balance yet, so it is not taken off.')).toBeInTheDocument()

    const section = screen.getByRole('heading', { name: 'Loans' }).closest('section')!
    expect(within(section).getByText('Home Loan')).toBeInTheDocument()
    expect(within(section).getByText(`${formatINR(3000000)} owed, paid off in Aug 2038`)).toBeInTheDocument()
    expect(within(section).getByText('Car Loan')).toBeInTheDocument()
    expect(within(section).getByText(/Add "Balance Owed"/)).toBeInTheDocument()
    expect(within(section).getByRole('link', { name: 'Open the loans on the Family page' })).toHaveAttribute('href', '/personal-info#loans')
  })

  it('counts only the loans of the people chosen', async () => {
    const user = userEvent.setup()
    openApp('/')
    await screen.findByText('Loans')
    await user.click(screen.getByRole('button', { name: 'Whose holdings: Everyone' }))
    await user.click(screen.getByRole('button', { name: 'Only Ravi Tester' }))
    const ravi = fixtures.holdings2.total.current_value
    await waitFor(() => expect(screen.getByText(`${formatINR(ravi)} in holdings, less ${formatINR(300000)} owed on loans.`)).toBeInTheDocument())
    const section = screen.getByRole('heading', { name: 'Loans' }).closest('section')!
    expect(within(section).queryByText('Home Loan')).toBeNull()
    expect(within(section).queryByText('Gold Loan')).toBeNull()
  })

  it('says so when the loans cannot be read, rather than leaving them out quietly', async () => {
    served.routes['/api/loans'] = () => json({ error: { code: 'INTERNAL', message: 'Something went wrong' } }, 500)
    openApp('/')
    expect(await screen.findByText('Loans could not be read, so none are taken off.')).toBeInTheDocument()
    expect((await screen.findAllByText('₹2.11 Cr')).length).toBeGreaterThan(0)
  })

  it('leaves net worth as the holdings when there are no loans', async () => {
    served.routes['/api/loans'] = () => json({ loans: [] })
    openApp('/')
    expect((await screen.findAllByText('₹2.11 Cr')).length).toBeGreaterThan(0)
    expect(screen.queryByRole('heading', { name: 'Loans' })).toBeNull()
    expect(screen.queryByText(/owed on loans/)).toBeNull()
  })
})
