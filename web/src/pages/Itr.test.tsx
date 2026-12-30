// The return pages against the Rust server's own answers on the made-up demo database.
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
  vi.restoreAllMocks()
})

const sent = (path: string, method: string) => served.calls.filter((c) => c.url.split('?')[0] === path && c.init.method === method)

describe('a return', () => {
  it('opens a return in five steps, at its papers', async () => {
    openApp('/itr?member=2')
    expect(await screen.findByRole('heading', { name: 'Return for 2025-26' })).toBeInTheDocument()
    const steps = await screen.findByRole('navigation', { name: 'Steps' })
    expect(within(steps).getAllByRole('button').map((b) => b.textContent)).toEqual(
      expect.arrayContaining([expect.stringContaining('Documents'), expect.stringContaining('Download')]))
    expect(await screen.findByRole('heading', { name: 'Documents' })).toBeInTheDocument()
  })

  it('works the return out on the way to Review, and holds the file back until it is complete', async () => {
    const user = userEvent.setup()
    openApp('/itr?member=2')
    const steps = await screen.findByRole('navigation', { name: 'Steps' })
    await user.click(within(steps).getByRole('button', { name: /Review/ }))
    await waitFor(() => expect(sent('/api/itr/returns/3/assemble', 'POST')).toHaveLength(1))
    await user.click(within(steps).getByRole('button', { name: /Download/ }))
    expect(await screen.findByText(/Enter the date of birth/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Make the return file' })).toBeDisabled()
  })

  it('reads a Form 16 into the return', async () => {
    const user = userEvent.setup()
    served.routes['/api/itr/returns/3/documents'] = () => json({ warnings: ['Made-up note'] })
    openApp('/itr?member=2')
    await screen.findByRole('heading', { name: 'Documents' })
    const inputs = document.querySelectorAll<HTMLInputElement>('input[type=file][accept="application/pdf"]')
    await user.upload(inputs[0], new File(['%PDF-1.4'], 'form16.pdf', { type: 'application/pdf' }))
    await waitFor(() => expect(sent('/api/itr/returns/3/documents', 'POST')).toHaveLength(1))
    const call = sent('/api/itr/returns/3/documents', 'POST')[0]
    expect(call.url).toContain('kind=form16')
    expect((call.init.body as FormData).get('file')).toBeInstanceOf(File)
    expect(await screen.findByText('Made-up note')).toBeInTheDocument()
  })

  it('shows each vesting under its company, and the account they are held in', async () => {
    const user = userEvent.setup()
    const lot = (id: string, day: string, initial: number) => ({
      asset: 'EXMP', country: 'UNITED STATES OF AMERICA', entity: 'Example Corp', lot: id, acquire_date: day, initial, peak: 5, closing: 5,
      derived: ['entity', 'acquire_date', 'initial', 'peak', 'closing'],
    })
    const page = fixtures.itrReturn3 as { input: object }
    served.routes['/api/itr/returns/3'] = () => json({ ...page, input: { ...page.input,
      foreign: { fa_asset_overrides: [lot('1', '2025-03-15', 86000), lot('2', '2025-09-15', 116160)] },
      foreign_accounts: [{ institution: 'Sample Brokerage', peak: 10, closing: 9, gross_paid: 0, nature: 'N', derived: ['peak', 'closing', 'gross_paid'] }] } })
    openApp('/itr?member=2')
    await user.click(within(await screen.findByRole('navigation', { name: 'Steps' })).getByRole('button', { name: /Income/ }))
    const part = (await screen.findByText('Foreign shares (Schedule FA)')).closest('details')!
    // One company, with its two vestings.
    expect(within(part).getAllByLabelText('Company')).toHaveLength(1)
    const september = within(part).getByRole('group', { name: /Acquired 15 Sept? 2025/, hidden: true })
    expect(within(september).getByLabelText('Value when acquired (INR)')).toHaveValue(116160)
    await user.type(within(part).getByLabelText('Company address'), 'X')
    const peak = within(part).getByLabelText('Highest value (INR)', { selector: 'input[value="10"]' })
    await user.type(peak, '0')
    served.routes['/api/itr/returns/3/input'] = () => json({ ...page })
    await user.click(screen.getAllByRole('button', { name: /^Save/ })[0])
    await waitFor(() => expect(sent('/api/itr/returns/3/input', 'PATCH').length + sent('/api/itr/returns/3/input', 'PUT').length).toBeGreaterThan(0))
    const body = JSON.parse(String(served.calls.filter((c) => c.url === '/api/itr/returns/3/input').at(-1)!.init.body))
    expect(body.foreign.fa_asset_overrides.map((r: { address: string }) => r.address)).toEqual(['X', 'X'])
    expect(body.foreign_accounts[0]).toMatchObject({ peak: 100, derived: ['closing', 'gross_paid'] })
  })

  it('starts a return for a year with none', async () => {
    const user = userEvent.setup()
    served.routes['/api/itr/returns'] = (q, init) =>
      init.method === 'POST' ? json(fixtures.itrReturns2.returns[0], 201) : json(q.get('member_id') === '2' && sent('/api/itr/returns', 'POST').length ? fixtures.itrReturns2 : { returns: [] })
    openApp('/itr?member=2')
    await user.click(await screen.findByRole('button', { name: 'Start return' }))
    await waitFor(() => expect(sent('/api/itr/returns', 'POST')).toHaveLength(1))
    expect(JSON.parse(String(sent('/api/itr/returns', 'POST')[0].init.body))).toEqual({ member_id: 2, fy: '2025-26' })
    expect(await screen.findByRole('heading', { name: 'Documents' })).toBeInTheDocument()
  })

  it('opens a return as the server has it now, after leaving and coming back', async () => {
    const user = userEvent.setup()
    let city = ''
    served.routes['/api/itr/returns/3'] = (q) => {
      const page = structuredClone(q.get('checks') === 'true' ? fixtures.itrReturn3Checks : fixtures.itrReturn3) as unknown as { input: { address: Record<string, unknown> } }
      page.input.address = { ...page.input.address, city }
      return json(page)
    }
    const router = openApp('/itr?member=2')
    await screen.findByRole('heading', { name: 'Documents' })
    await user.click(screen.getAllByRole('link', { name: 'Goals' })[0])
    await screen.findByRole('heading', { name: 'Goals' })
    city = 'Made-up town'                       // saved meanwhile, here or in another tab
    await router.navigate({ href: '/itr?member=2' })
    expect(await screen.findByDisplayValue('Made-up town')).toBeInTheDocument()
  })

  it('says when a stored return cannot be read', async () => {
    openApp('/itr?member=1')
    expect(await screen.findByRole('alert')).toHaveTextContent('The stored return cannot be read')
  })

  it('downloads a filed return with the token in a header', async () => {
    const user = userEvent.setup()
    const filed = { returns: [fixtures.itrReturns1.returns[0]] }
    served.routes['/api/itr/returns'] = () => json(filed)
    served.routes['/api/itr/returns/1/json'] = () =>
      new Response('{"ITR":{}}', { status: 200, headers: { 'Content-Type': 'application/json', 'Content-Disposition': 'attachment; filename="ITR2_2026-27.json"' } })
    vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: vi.fn(() => 'blob:made-up'), revokeObjectURL: vi.fn() }))
    const names: string[] = []
    const clicked = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (this: HTMLAnchorElement) {
      names.push(this.download)
    })
    sessionStorage.setItem('dhanboard.apiToken', 'made-up-token')
    openApp('/itr?member=1')
    await user.click(await screen.findByRole('button', { name: 'Download the filed return' }))
    await waitFor(() => expect(clicked).toHaveBeenCalledOnce())
    expect(names).toEqual(['ITR2_2026-27.json'])
    expect(screen.queryByRole('alert')).toBeNull()
    const call = served.calls.find((c) => c.url === '/api/itr/returns/1/json')!
    expect((call.init.headers as Record<string, string>).Authorization).toBe('Bearer made-up-token')
    sessionStorage.clear()
  })
})
