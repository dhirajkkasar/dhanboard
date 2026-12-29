// The demo: entered from the empty overview, said on every screen, and left again.
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { demo } from '@/api/demo'
import { openAfresh } from '@/lib/page'
import { json, openApp, serve, type Served } from '@/test/server'

vi.mock('@/lib/page', () => ({ openAfresh: vi.fn() }))

let served: Served
beforeEach(() => { served = serve() })
afterEach(() => {
  vi.unstubAllGlobals()
  vi.mocked(openAfresh).mockClear()
  sessionStorage.clear()
})

const EMPTY = {
  holdings: [], groups: { asset_type: [], asset_class: [], member: [] },
  total: { invested: 0, current_value: 0, current_pnl: 0, alltime_pnl: 0, xirr: null, open_count: 0, closed_count: 0, closed: { put_in: 0, cashed_out: 0, alltime_pnl: 0, xirr: null } },
}

it('starts a new demo, then opens the app afresh on it', async () => {
  const user = userEvent.setup()
  served.routes['/api/holdings'] = () => json(EMPTY)
  served.routes['/api/demo'] = () => new Response(null, { status: 204 })
  openApp('/')
  await user.click(await screen.findByRole('button', { name: 'Try the demo' }))
  await waitFor(() => expect(openAfresh).toHaveBeenCalledOnce())
  expect(demo.on()).toBe(true)
})

it('stays on your own data when the demo cannot start', async () => {
  const user = userEvent.setup()
  served.routes['/api/holdings'] = () => json(EMPTY)
  served.routes['/api/demo'] = () => json({ error: { code: 'DEMO_FAILED', message: 'The demo could not be started.' } }, 500)
  openApp('/')
  await user.click(await screen.findByRole('button', { name: 'Try the demo' }))
  expect(await screen.findByText('The demo could not be started.')).toBeInTheDocument()
  expect(demo.on()).toBe(false)
  expect(openAfresh).not.toHaveBeenCalled()
})

it('asks only the demo for data, says so, and can be left', async () => {
  const user = userEvent.setup()
  for (const [path, answer] of Object.entries({ ...served.routes })) served.routes[path.replace('/api/', '/api/demo/')] = answer
  demo.enter()
  openApp('/')
  expect(await screen.findByRole('region', { name: 'Demo' })).toHaveTextContent('This is the demo.')
  await waitFor(() => expect(served.calls.some((c) => c.url.startsWith('/api/demo/holdings'))).toBe(true))
  expect(served.calls.filter((c) => !c.url.startsWith('/api/demo/')).map((c) => c.url)).toEqual([])
  await user.click(screen.getByRole('button', { name: 'Leave the demo' }))
  expect(demo.on()).toBe(false)
  expect(openAfresh).toHaveBeenCalledOnce()
})
