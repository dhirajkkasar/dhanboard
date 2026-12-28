// The Imports page against the Rust server's own answers on the made-up demo database.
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
const section = (name: string) => screen.getByRole('heading', { name }).closest('section')!

describe('imports', () => {
  it('lists the file waiting and the imports made', async () => {
    openApp('/imports')
    expect(await screen.findByRole('heading', { name: 'Waiting for you' })).toBeInTheDocument()
    expect(within(section('Waiting for you')).getByText('Not a statement we know')).toBeInTheDocument()
    expect(within(section('Recent imports')).getByText('Zerodha trades', { exact: false })).toBeInTheDocument()
    expect(within(section('Recent imports')).getByText('1 added')).toBeInTheDocument()
  })

  it('saves a waiting file for the member chosen, after asking', async () => {
    const user = userEvent.setup()
    // A statement the app reads, waiting because something does not match.
    const inbox = structuredClone(fixtures.inboxAll)
    inbox.files[1] = { ...inbox.files[1], kind: 'cas' as never }
    served.routes['/api/inbox'] = () => json(inbox)
    served.routes['/api/inbox/files/2'] = () => json({ ...inbox.files[1], status: 'saved' })
    openApp('/imports')
    const waiting = (await screen.findByRole('heading', { name: 'Waiting for you' })).closest('section')!
    await user.selectOptions(within(waiting).getByRole('combobox', { name: 'Whose file is odd.pdf' }), '2')
    await user.click(within(waiting).getByRole('button', { name: 'Save anyway' }))
    expect(sent('/api/inbox/files/2', 'POST')).toHaveLength(0)
    await user.click(within(waiting).getByRole('button', { name: 'Yes, save' }))
    await waitFor(() => expect(sent('/api/inbox/files/2', 'POST')).toHaveLength(1))
    expect(JSON.parse(String(sent('/api/inbox/files/2', 'POST')[0].init.body))).toEqual({ action: 'approve', member_id: 2 })
    // The page and the header's status load again.
    const post = served.calls.findIndex((c) => c.init.method === 'POST')
    await waitFor(() => expect(served.calls.slice(post + 1).some((c) => c.url === '/api/inbox')).toBe(true))
    await waitFor(() => expect(served.calls.slice(post + 1).some((c) => c.url === '/api/inbox?status=waiting')).toBe(true))
  })

  it('offers only to dismiss a file of no kind the app reads', async () => {
    openApp('/imports')
    const waiting = (await screen.findByRole('heading', { name: 'Waiting for you' })).closest('section')!
    expect(within(waiting).queryByRole('button', { name: 'Save anyway' })).toBeNull()
    expect(within(waiting).getByRole('button', { name: 'Dismiss' })).toBeInTheDocument()
  })

  it('shows a file as it is now when it changed since it was shown', async () => {
    const user = userEvent.setup()
    const inbox = structuredClone(fixtures.inboxAll)
    inbox.files[1] = { ...inbox.files[1], kind: 'cas' as never, member_id: 1 as never }
    served.routes['/api/inbox'] = () => json(inbox)
    served.routes['/api/inbox/files/2'] = () => json({ error: { code: 'CONFLICT', message: 'What this file would do has changed since the last check: Rs. 1,500 more.' } }, 409)
    openApp('/imports')
    const waiting = (await screen.findByRole('heading', { name: 'Waiting for you' })).closest('section')!
    await user.click(screen.getByRole('button', { name: 'Hide amounts' }))
    await user.click(within(waiting).getByRole('button', { name: 'Save anyway' }))
    await user.click(within(waiting).getByRole('button', { name: 'Yes, save' }))
    expect(await within(waiting).findByRole('alert')).toHaveTextContent('Rs. ••••• more')
    // The question closes and the page loads again.
    expect(within(waiting).queryByRole('button', { name: 'Yes, save' })).toBeNull()
    const post = served.calls.findIndex((c) => c.init.method === 'POST')
    await waitFor(() => expect(served.calls.slice(post + 1).some((c) => c.url === '/api/inbox')).toBe(true))
  })

  it('dismisses a waiting file', async () => {
    const user = userEvent.setup()
    served.routes['/api/inbox/files/2'] = () => json({ ...fixtures.inboxAll.files[1], status: 'dismissed' })
    openApp('/imports')
    const waiting = (await screen.findByRole('heading', { name: 'Waiting for you' })).closest('section')!
    await user.click(within(waiting).getByRole('button', { name: 'Dismiss' }))
    await user.click(within(waiting).getByRole('button', { name: 'Yes, dismiss' }))
    await waitFor(() => expect(sent('/api/inbox/files/2', 'POST')).toHaveLength(1))
    expect(JSON.parse(String(sent('/api/inbox/files/2', 'POST')[0].init.body))).toEqual({ action: 'dismiss' })
  })

  it('undoes an import after asking', async () => {
    const user = userEvent.setup()
    served.routes['/api/imports/batches/1/undo'] = () => json({ ...fixtures.importBatches[0], undone_at: '2026-12-27T10:00:00Z' })
    openApp('/imports')
    const recent = (await screen.findByRole('heading', { name: 'Recent imports' })).closest('section')!
    await user.click(within(recent).getByRole('button', { name: /^Undo / }))
    await user.click(within(recent).getByRole('button', { name: 'Yes, undo' }))
    await waitFor(() => expect(sent('/api/imports/batches/1/undo', 'POST')).toHaveLength(1))
  })

  it('checks the mailbox and says what came of it', async () => {
    const user = userEvent.setup()
    served.routes['/api/inbox/check'] = () => json({ error: { code: 'MAILBOX_UNAVAILABLE', message: 'Set the mailbox address and app password first.' } }, 503)
    openApp('/imports')
    await user.click(await screen.findByRole('button', { name: 'Check now' }))
    expect(await screen.findByText('Set the mailbox address and app password first.')).toBeInTheDocument()
    // The failure is recorded: the header's status loads again.
    const post = served.calls.findIndex((c) => c.init.method === 'POST')
    await waitFor(() => expect(served.calls.slice(post + 1).some((c) => c.url === '/api/inbox?status=waiting')).toBe(true))
  })

  it('updates the prices on demand and says what could not be', async () => {
    const user = userEvent.setup()
    served.routes['/api/prices/refresh'] = () => json({ refreshed: 38, skipped: 12, failed: 2 })
    openApp('/imports')
    await user.click(await screen.findByRole('button', { name: 'Update now' }))
    expect(await screen.findByText('38 prices updated. 2 could not be fetched and keep their last price.')).toBeInTheDocument()
    expect(sent('/api/prices/refresh', 'POST')).toHaveLength(1)
    // The time of the last update loads again.
    const post = served.calls.findIndex((c) => c.init.method === 'POST')
    await waitFor(() => expect(served.calls.slice(post + 1).some((c) => c.url === '/api/inbox')).toBe(true))
  })

  it('says why the prices could not be updated', async () => {
    const user = userEvent.setup()
    served.routes['/api/prices/refresh'] = () => json({ error: { code: 'CONFLICT', message: 'A price refresh is already running.' } }, 409)
    openApp('/imports')
    await user.click(await screen.findByRole('button', { name: 'Update now' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('A price refresh is already running.')
    expect(screen.getByRole('button', { name: 'Update now' })).toBeEnabled()
  })
})
