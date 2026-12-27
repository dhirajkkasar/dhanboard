// The shell against a made-up server: what a person sees and can do on every screen.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { createMemoryHistory } from '@tanstack/react-router'
import { App } from '@/App'
import { makeRouter } from '@/router'
import { makeQueryClient } from '@/queryClient'
import type { InboxPage, Member } from '@/api/types'

const people: Member[] = [
  { id: 1, pan: 'ABCPE1234F', name: 'Asha Tester', is_default: true, created_at: '2026-12-20T09:30:00' },
  { id: 2, pan: 'ABCPB0002B', name: 'Ravi Tester', is_default: false, created_at: '2026-12-20T09:30:00' },
]

const inbox: InboxPage = {
  settings: null,
  settings_message: 'The statements inbox needs the macOS Keychain, which this machine lacks.',
  status: { enabled: false, prices: { last_ok: '2026-12-26T18:00:00', last_error: null }, statements: { last_ok: null, last_error: null, next: '2027-01-20T09:00:00' } },
  files: [{ id: 4, filename: 'cas.pdf', sender: 'a@example.com', subject: 'Statement', received_at: null, kind: 'cas', member_id: 2, status: 'waiting', reasons: ['Rs. 1,500 does not match the holdings.'], added: 0, matched: 0, batch_id: null }],
  missing: [],
}

type Routes = Record<string, (init: RequestInit) => Response>
const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } })

let routes: Routes
let calls: { path: string; init: RequestInit }[]

beforeEach(() => {
  routes = {
    '/api/members': () => json(people),
    '/api/inbox': () => json(inbox),
    '/api/events': () => json({ error: { code: 'TOO_MANY_STREAMS', message: 'busy' } }, 503),
  }
  calls = []
  vi.stubGlobal('fetch', async (url: string, init: RequestInit = {}) => {
    const path = url.split('?')[0]
    calls.push({ path: url, init })
    const route = routes[path]
    return route ? route(init) : json({ error: { code: 'NOT_FOUND', message: 'Not Found' } }, 404)
  })
  document.documentElement.classList.remove('dark')
})

afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
  sessionStorage.clear()
})

function open(path = '/') {
  const router = makeRouter(createMemoryHistory({ initialEntries: [path] }))
  render(<App client={makeQueryClient()} router={router} />)
  return router
}

describe('the shell', () => {
  it('shows the tabs, whose holdings and the status, with no errors', async () => {
    const errors = vi.spyOn(console, 'error')
    open('/')
    const nav = (await screen.findAllByRole('navigation', { name: 'Main' }))[0]
    expect(within(nav).getByRole('link', { name: 'Overview' })).toHaveAttribute('aria-current', 'page')
    expect(within(nav).getByRole('link', { name: 'Holdings' })).not.toHaveAttribute('aria-current')
    expect(await screen.findByRole('button', { name: 'Whose holdings: Everyone' })).toBeInTheDocument()
    expect(await screen.findByRole('button', { name: /Updated .*, 1 waiting/ })).toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'Overview' })).toBeInTheDocument()
    expect(errors).not.toHaveBeenCalled()
  })

  it('shows one person when asked, and remembers it', async () => {
    const user = userEvent.setup()
    open('/')
    await user.click(await screen.findByRole('button', { name: 'Whose holdings: Everyone' }))
    await user.click(screen.getByRole('button', { name: 'Only Ravi Tester' }))
    expect(screen.getByRole('button', { name: 'Whose holdings: Ravi Tester' })).toBeInTheDocument()
    expect(localStorage.getItem('selectedMemberIds')).toBe('[2]')
  })

  it('hides amounts, and asks before showing them again', async () => {
    const user = userEvent.setup()
    vi.spyOn(window, 'confirm').mockReturnValue(false)
    open('/')
    const eye = await screen.findByRole('button', { name: 'Hide amounts' })
    await user.click(eye)
    expect(eye).toHaveAttribute('aria-pressed', 'true')
    expect(localStorage.getItem('privateMode')).toBe('true')
    // The status panel hides the amount in the server's sentence too.
    await user.click(await screen.findByRole('button', { name: /1 waiting/ }))
    expect(screen.getByText(/does not match/)).toHaveTextContent('Rs. ••••• does not match')
    await user.click(eye)
    expect(window.confirm).toHaveBeenCalled()
    expect(eye).toHaveAttribute('aria-pressed', 'true')
  })

  it('turns dark colours on and off', async () => {
    const user = userEvent.setup()
    open('/')
    const moon = await screen.findByRole('button', { name: 'Dark colours' })
    await user.click(moon)
    expect(document.documentElement).toHaveClass('dark')
    expect(localStorage.getItem('darkMode')).toBe('true')
    await user.click(moon)
    expect(document.documentElement).not.toHaveClass('dark')
  })

  it('lists the waiting statement with its member', async () => {
    const user = userEvent.setup()
    open('/')
    await user.click(await screen.findByRole('button', { name: /1 waiting/ }))
    expect(screen.getByText('1 statement is waiting for you')).toBeInTheDocument()
    expect(screen.getByText('CAMS statement, Ravi Tester.')).toBeInTheDocument()
    expect(screen.getByText(/Prices updated 26 Dec 2026, 18:00/)).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Open all imports' })).toHaveAttribute('href', '/imports')
  })

  it('says why the inbox is off when the server refuses it', async () => {
    routes['/api/inbox'] = () => json({ error: { code: 'SECRET_STORE_UNAVAILABLE', message: 'No Keychain here.' } }, 503)
    const user = userEvent.setup()
    open('/')
    const button = await screen.findByRole('button', { name: 'Inbox off' }, { timeout: 4000 })
    await user.click(button)
    expect(screen.getByText('No Keychain here.')).toBeInTheDocument()
  })

  it('opens Holdings from the address of one asset type', async () => {
    const router = open('/stocks')
    await waitFor(() => expect(router.state.location.pathname).toBe('/holdings'))
    expect(router.state.location.search).toEqual({ type: 'STOCK_IN' })
    expect(await screen.findByRole('heading', { name: 'Holdings' })).toBeInTheDocument()
  })

  it('leaves out whose holdings on pages with their own choice', async () => {
    open('/tax')
    expect(await screen.findByRole('heading', { name: 'Tax' })).toBeInTheDocument()
    await screen.findByRole('button', { name: /waiting/ })
    expect(screen.queryByRole('button', { name: /Whose holdings/ })).toBeNull()
  })

  it('says when an address is not a page', async () => {
    open('/no-such-page')
    expect(await screen.findByRole('heading', { name: 'Nothing here' })).toBeInTheDocument()
  })

  it('asks for the token when the server wants it, then sends it', async () => {
    let given: string | null = null
    routes['/api/members'] = (init) => {
      given = (init.headers as Record<string, string>).Authorization ?? null
      return given === 'Bearer made-up-token' ? json(people) : json({ error: { code: 'UNAUTHORIZED', message: 'Give the token.' } }, 401)
    }
    const user = userEvent.setup()
    open('/')
    const field = await screen.findByLabelText('Token')
    await user.type(field, 'made-up-token')
    await user.click(screen.getByRole('button', { name: 'Open' }))
    expect(await screen.findByRole('button', { name: 'Whose holdings: Everyone' })).toBeInTheDocument()
    expect(given).toBe('Bearer made-up-token')
    expect(calls.every((c) => !c.path.includes('made-up-token'))).toBe(true)
  })
})
