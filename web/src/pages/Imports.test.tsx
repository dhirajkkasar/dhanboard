// The Imports page against the Rust server's own answers on the made-up demo database.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, screen, waitFor, within } from '@testing-library/react'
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

  it('puts forward what the latest demat statement differs on, once', async () => {
    const inbox = structuredClone(fixtures.inboxAll)
    const file = (id: number, received_at: string, reasons: string[]) =>
      ({ ...inbox.files[1], id, kind: 'cdsl', member_id: 1, status: 'matched', filename: `cas-${id}.pdf`, received_at, reasons })
    const gap = 'TEST PAINTS LIMITED (INE000A00000): 12 in the demat account, none in the tracker under this ISIN, on 31 Oct 2026. Import the tradebook if trades are missing.'
    served.routes['/api/inbox'] = () => json({ ...inbox, files: [
      file(1, '2026-10-10T10:00:00Z', ['OLD LIMITED: 5 in the demat account, 4 in the tracker, on 30 Sep 2026.']), file(2, '2026-11-10T10:00:00Z', [gap, 'Another note']),
    ] })
    openApp('/imports')
    const box = await screen.findByRole('region', { name: 'Your demat account does not match' })
    expect(box).toHaveTextContent('1 difference for')
    expect(box).toHaveTextContent('TEST PAINTS LIMITED')
    expect(box).not.toHaveTextContent('OLD LIMITED')
    expect(box).not.toHaveTextContent('Another note')
    expect(screen.getAllByText(gap)).toHaveLength(1)
    expect(screen.getByText('Another note')).toBeInTheDocument()
  })

  it('brings dismissed files back, one or all', async () => {
    const user = userEvent.setup()
    const inbox = structuredClone(fixtures.inboxAll)
    const file = (id: number) => ({ ...inbox.files[1], id, filename: `nps-${id}.pdf`, status: 'dismissed' as never })
    served.routes['/api/inbox'] = () => json({ ...inbox, files: [file(7), file(8)] })
    served.routes['/api/inbox/files/7'] = () => json({ ...file(7), status: 'waiting' })
    served.routes['/api/inbox/files/8'] = () => json({ error: { code: 'CONFLICT', message: 'A check is already running.' } }, 409)
    openApp('/imports')
    await user.click(await screen.findByText('Dismissed files (2)'))
    await user.click(screen.getByRole('button', { name: 'Bring back nps-7.pdf' }))
    await waitFor(() => expect(sent('/api/inbox/files/7', 'POST')).toHaveLength(1))
    expect(JSON.parse(String(sent('/api/inbox/files/7', 'POST')[0].init.body))).toEqual({ action: 'restore' })
    await user.click(await screen.findByRole('button', { name: 'Bring all back' }))
    expect(await screen.findByText('A check is already running.')).toBeInTheDocument()
    expect(sent('/api/inbox/files/7', 'POST')).toHaveLength(2)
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

  it('says why emails were ignored, and which may hold a statement', async () => {
    const user = userEvent.setup()
    served.routes['/api/inbox/check'] = () => json({
      dry_run: false, files: [], ignored: 3,
      ignored_by: [{ reason: 'sender is not on the list', count: 2 }, { reason: 'no PDF or CSV attached', count: 1 }],
      ignored_emails: [
        { reason: 'sender is not on the list', domain: 'example.com', subject: 'Your statement', received_at: '2026-12-19T04:30:00Z', may_have_file: true, likely_statement: true, sender: 'asha@example.com' },
        { reason: 'sender is not on the list', domain: 'shop.example', subject: 'Offers', received_at: null, may_have_file: false, likely_statement: false },
        { reason: 'no PDF or CSV attached', domain: 'camsonline.com', subject: '', received_at: null, may_have_file: false, likely_statement: false },
      ],
    })
    openApp('/imports')
    await user.click(await screen.findByRole('button', { name: 'Check now' }))
    const likely = await screen.findByRole('region', { name: 'Emails that look like statements' })
    expect(likely).toHaveTextContent('1 ignored email looks like a statement')
    expect(likely).toHaveTextContent('asha@example.com')
    expect(within(likely).getByRole('link', { name: 'email settings' })).toHaveAttribute('href', '/imports/mailbox')
    expect(screen.getByText('Why 3 emails were ignored')).toBeInTheDocument()
    expect(screen.getByText('2 from senders Dhanboard does not read')).toBeInTheDocument()
    const rows = within(screen.getByRole('list', { name: 'Other ignored emails', hidden: true })).getAllByRole('listitem', { hidden: true })
    expect(rows).toHaveLength(2)
    expect(rows[1]).toHaveTextContent('No subject')
  })

  it.each([
    [{ sent_to: 'asha@example.com' }, 'Summary email sent to asha@example.com 27 Dec 2026, 09:30.'],
    [{ not_sent: 'no network' }, 'The summary email could not be sent 27 Dec 2026, 09:30: no network'],
    ['no_address', 'No summary email was sent, because no one has an address for it.'],
  ])('says what came of the summary email: %j', async (outcome, said) => {
    const user = userEvent.setup()
    served.routes['/api/inbox/check'] = () => json({ dry_run: false, files: [], ignored: 0 })
    openApp('/imports')
    await screen.findByRole('button', { name: 'Check now' })
    served.routes['/api/inbox/summary-email'] = () => json({ at: '2026-12-27T09:30:00', outcome })
    await user.click(await screen.findByRole('button', { name: 'Check now' }))
    expect(await screen.findByText(said, { exact: false })).toBeInTheDocument()
  })

  it('says that the computer may be asking for permission when the page takes long', async () => {
    const answer = served.routes['/api/inbox']
    let finish: () => void = () => undefined
    served.routes['/api/inbox'] = (q) => new Promise<Response>((done) => { finish = () => void Promise.resolve(answer(q, {})).then(done) })
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'], shouldAdvanceTime: true })
    openApp('/imports')
    await screen.findByRole('heading', { name: 'Imports' })
    expect(screen.queryByText(/asking whether Dhanboard may use/)).toBeNull()
    await act(async () => { await vi.advanceTimersByTimeAsync(5000) })
    expect(screen.getByText(/asking whether Dhanboard may use/)).toBeInTheDocument()
    finish()
  })

  it('turns starting at login on, and says when it cannot', async () => {
    const user = userEvent.setup()
    let on = false
    served.routes['/api/start-at-login'] = (_, init) => {
      if (init.method === 'PUT') on = JSON.parse(String(init.body)).on
      return json({ available: true, on, note: null })
    }
    openApp('/imports')
    const box = await screen.findByRole('checkbox', { name: /Start Dhanboard when I log in/ })
    expect(box).not.toBeChecked()
    await user.click(box)
    expect(await screen.findByText('Dhanboard starts by itself from your next login.')).toBeInTheDocument()
    await waitFor(() => expect(box).toBeChecked())
    expect(JSON.parse(String(sent('/api/start-at-login', 'PUT')[0].init.body))).toEqual({ on: true })
    served.routes['/api/start-at-login'] = (_, init) => init.method === 'PUT'
      ? json({ error: { code: 'NOT_CHANGED', message: 'Your computer did not allow the change.' } }, 409)
      : json({ available: true, on: true, note: null })
    await user.click(box)
    expect(await screen.findByText('Your computer did not allow the change.')).toBeInTheDocument()
    await waitFor(() => expect(box).toBeChecked())
  })

  it('says why there is no such switch outside a download', async () => {
    served.routes['/api/start-at-login'] = () => json({ available: false, on: false, note: 'Only a download can.' })
    openApp('/imports')
    expect(await screen.findByText('Only a download can.')).toBeInTheDocument()
    expect(screen.queryByRole('checkbox', { name: /log in/ })).toBeNull()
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

  it('covers the page while it works, and lets the person carry on in the background', async () => {
    const user = userEvent.setup()
    let finish: (r: Response) => void = () => {}
    served.routes['/api/prices/refresh'] = () => new Promise<Response>((done) => { finish = done })
    openApp('/imports')
    const start = await screen.findByRole('button', { name: 'Update now' })
    await user.click(start)
    const cover = await screen.findByRole('dialog', { name: /Updating the prices/ })
    expect(cover).toHaveTextContent('0:00 so far')
    expect(start.closest('[inert]')).not.toBeNull()
    await user.click(within(cover).getByRole('button', { name: 'Continue in background' }))
    // The page is back, nothing can be started twice, and the header says it goes on.
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(start.closest('[inert]')).toBeNull()
    expect(start).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Check now' })).toBeDisabled()
    expect(screen.getByRole('button', { name: /^Updating the prices/ })).toBeInTheDocument()
    finish(json({ refreshed: 3, skipped: 0, failed: 0 }))
    expect(await screen.findByText('3 prices updated.')).toBeInTheDocument()
    expect(start).toBeEnabled()
  })

  it('updates the prices from the header too, and says there when it cannot', async () => {
    const user = userEvent.setup()
    served.routes['/api/prices/refresh'] = () => json({ error: { code: 'CONFLICT', message: 'A price refresh is already running.' } }, 409)
    openApp('/goals')
    await user.click(await screen.findByRole('button', { name: /^(Updated|Not updated)/ }))
    await user.click(await screen.findByRole('button', { name: 'Update prices now' }))
    expect(await screen.findByText('A price refresh is already running.')).toBeInTheDocument()
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it('says why the prices could not be updated', async () => {
    const user = userEvent.setup()
    served.routes['/api/prices/refresh'] = () => json({ error: { code: 'CONFLICT', message: 'A price refresh is already running.' } }, 409)
    openApp('/imports')
    await user.click(await screen.findByRole('button', { name: 'Update now' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('A price refresh is already running.')
    expect(screen.getByRole('button', { name: 'Update now' })).toBeEnabled()
  })

  describe('statements by email', () => {
    const withSettings = (settings: Record<string, unknown>) => {
      const inbox = { ...structuredClone(fixtures.inboxAll), settings, settings_message: null }
      served.routes['/api/inbox'] = (q) => json(q.get('status') === 'waiting' ? fixtures.inbox : inbox)
    }
    const note = () => screen.findByRole('region', { name: 'Set up statements by email' })

    it('suggests setting up the mailbox while none is set, in the browser', async () => {
      withSettings({ address: null, app_password_set: false, cams_password_set: false, members_with_birth_date: [], member_addresses: {} })
      openApp('/imports')
      const box = await note()
      expect(within(box).getByRole('link', { name: 'Set it up' })).toHaveAttribute('href', '/imports/mailbox')
      expect(within(box).queryByText(/terminal|dhan inbox/)).toBeNull()
      expect(within(box).getByText(/Importing files by hand works with or without it/)).toBeInTheDocument()
    })

    it('says nothing once the mailbox is set', async () => {
      withSettings({ address: 'statements@example.com', app_password_set: true, cams_password_set: false, members_with_birth_date: [], member_addresses: {} })
      openApp('/imports')
      await screen.findByRole('heading', { name: 'Recent imports' })
      expect(screen.queryByRole('region', { name: 'Set up statements by email' })).toBeNull()
      expect(screen.queryByRole('region', { name: 'Statements by email' })).toBeNull()
      expect(screen.getByRole('link', { name: 'Statements by email settings' })).toHaveAttribute('href', '/imports/mailbox')
    })

    it('stays hidden once dismissed', async () => {
      const user = userEvent.setup()
      withSettings({ address: null, app_password_set: false, cams_password_set: false, members_with_birth_date: [], member_addresses: {} })
      const router = openApp('/imports')
      await user.click(within(await note()).getByRole('button', { name: 'Dismiss statements by email' }))
      expect(screen.queryByRole('region', { name: 'Set up statements by email' })).toBeNull()
      await router.navigate({ to: '/' })
      await router.navigate({ to: '/imports' })
      await screen.findByRole('heading', { name: 'Recent imports' })
      expect(screen.queryByRole('region', { name: 'Set up statements by email' })).toBeNull()
    })

    it('says why where this machine cannot keep the passwords', async () => {
      openApp('/imports')
      const box = await screen.findByRole('region', { name: 'Statements by email' })
      expect(within(box).getByText(fixtures.inboxAll.settings_message!)).toBeInTheDocument()
      expect(within(box).queryByText('dhan inbox setup')).toBeNull()
    })

    it('hides the reason only until the page is left, and never the suggestion', async () => {
      const user = userEvent.setup()
      const router = openApp('/imports')
      const box = await screen.findByRole('region', { name: 'Statements by email' })
      await user.click(within(box).getByRole('button', { name: 'Dismiss statements by email' }))
      expect(screen.queryByRole('region', { name: 'Statements by email' })).toBeNull()
      await router.navigate({ to: '/' })
      await router.navigate({ to: '/imports' })
      expect(await screen.findByRole('region', { name: 'Statements by email' })).toBeInTheDocument()
      // Nothing is kept that would hide the suggestion once the passwords can be kept.
      expect(localStorage.getItem('mailboxNoteDismissed')).toBeNull()
    })
  })

  it('fetches bonuses, splits and dividends, and says what was added', async () => {
    const user = userEvent.setup()
    served.routes['/api/corp-actions/fetch'] = () => json({ bonus_created: 1, split_applied: 0, dividend_created: 2, dividend_updated: 1 })
    openApp('/imports')
    await user.click(await screen.findByRole('button', { name: 'Fetch them now' }))
    expect(await screen.findByText('Added or updated: 1 bonus, 3 dividends.')).toBeInTheDocument()
  })

  it('says when the last backup was made, or why it failed, wherever it goes', async () => {
    const inbox = structuredClone(fixtures.inboxAll)
    inbox.status.backup = { last_ok: '2026-12-21T02:00:00', last_error: 'The backup folder in BACKUP_DIR is not there: /made-up/backups.' } as never
    served.routes['/api/inbox'] = (q) => json(q.get('status') === 'waiting' ? fixtures.inbox : inbox)
    openApp('/imports')
    expect(await screen.findByText(/^Backed up 21 Dec 2026/)).toBeInTheDocument()
    expect(screen.getByText('The last backup failed: The backup folder in BACKUP_DIR is not there: /made-up/backups.')).toBeInTheDocument()
    expect(screen.queryByText(/Google Drive/)).toBeNull()
  })
})
