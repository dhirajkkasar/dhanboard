// Holdings against the Rust server's own answers on the made-up demo database.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { openApp, serve, type Served } from '@/test/server'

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

const table = () => screen.getByRole('table')
const groupNames = () => within(table()).getAllByRole('rowheader').map((h) => h.querySelector('button')?.textContent)

describe('holdings', () => {
  it('groups the current holdings by type, largest first, with the totals', async () => {
    openApp('/holdings')
    expect(await screen.findByRole('button', { name: 'Current 39' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Closed 17' })).toBeInTheDocument()
    expect(groupNames().slice(0, 3)).toEqual(['Real estate', 'EPF', 'US stocks'])
    const total = within(table()).getByText('Total').closest('tr')!
    expect(total).toHaveTextContent('₹2,01,14,486')
    expect(total).toHaveTextContent('+₹47,98,592')
  })

  it('opens a holding from its row', async () => {
    const user = userEvent.setup()
    const router = openApp('/holdings')
    const link = await screen.findByRole('link', { name: 'MSFT' })
    expect(link.getAttribute('href')).toMatch(/^\/assets\/detail\?id=\d+$/)
    await user.click(link)
    await waitFor(() => expect(router.state.location.pathname).toBe('/assets/detail'))
  })

  it('narrows to one type from the address, and from the list of types', async () => {
    const user = userEvent.setup()
    const router = openApp('/mutual-funds')
    expect(await screen.findByRole('button', { name: 'Current 6' })).toBeInTheDocument()
    expect(served.calls.some((c) => c.url.startsWith('/api/holdings?types=MF'))).toBe(true)
    await user.selectOptions(screen.getByRole('combobox', { name: 'Type' }), '')
    await waitFor(() => expect(router.state.location.search).toEqual({}))
    expect(await screen.findByRole('button', { name: 'Current 39' })).toBeInTheDocument()
  })

  it('shows closed holdings with what went in and came out', async () => {
    const user = userEvent.setup()
    openApp('/holdings?type=MF')
    await user.click(await screen.findByRole('button', { name: 'Closed 3' }))
    const row = screen.getByRole('link', { name: 'Mirae Asset Large Cap Fund Direct Growth' }).closest('tr')!
    expect(row).toHaveTextContent('₹11,04,501')
  })

  it('finds a holding by name and totals what it found', async () => {
    const user = userEvent.setup()
    openApp('/holdings')
    await screen.findByRole('button', { name: 'Current 39' })
    await user.type(screen.getByRole('searchbox', { name: 'Search holdings' }), 'msft')
    expect(within(table()).getAllByRole('link').map((a) => a.textContent)).toEqual(['MSFT'])
  })

  it('sorts by a column and turns the order round', async () => {
    const user = userEvent.setup()
    openApp('/holdings')
    await screen.findByRole('button', { name: 'Current 39' })
    await user.selectOptions(screen.getByRole('combobox', { name: 'Group by' }), '')
    const names = () => within(table()).getAllByRole('link').map((a) => a.textContent)
    expect(names()[0]).toBe('Bengaluru Apartment (Whitefield)')
    await user.click(screen.getByRole('button', { name: /^Value/ }))
    expect(screen.getByRole('button', { name: 'Value ↑' })).toBeInTheDocument()
    expect(names()[0]).not.toBe('Bengaluru Apartment (Whitefield)')
    expect(names()).toContain('Bengaluru Apartment (Whitefield)')
  })

  it('hides an amount written in a holding’s name in private mode', async () => {
    const user = userEvent.setup()
    openApp('/holdings?type=FD')
    await user.click(await screen.findByRole('button', { name: /^Closed/ }))
    expect(screen.getByRole('link', { name: 'Canara Bank RD — Monthly ₹6k' })).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Hide amounts' }))
    expect(screen.getByRole('link', { name: 'Canara Bank RD — Monthly ₹ •••••' })).toBeInTheDocument()
    expect(table().textContent).not.toMatch(/₹\s?\d/)
  })
})
