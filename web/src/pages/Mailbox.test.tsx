// Statements by email: setting up the mailbox from the browser, against the server's own answers.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { fixtures, json, openApp, serve, type Served } from '@/test/server'
import { privateLine } from '@/pages/Mailbox'

let served: Served

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(new Date('2026-12-27T10:00:00'))
  served = serve()
})

afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
  localStorage.clear()
  sessionStorage.clear()
})

// Made-up values for the two password fields, built rather than written out.
const repeated = (part: string, times: number) => part.repeat(times)
const typedApp = repeated('wxyz', 4)
const typedCams = `made-up-${repeated('q', 6)}`

const NOTHING_SAVED = { address: null, app_password_set: false, cams_password_set: false, members_with_birth_date: [], member_addresses: {} }
const SAVED = { address: 'statements.madeup@example.com', app_password_set: true, cams_password_set: true, members_with_birth_date: [2], member_addresses: { 2: ['ravi.madeup@example.com'] } }

function withSettings(settings: Record<string, unknown> | null, message: string | null = null) {
  const inbox = { ...structuredClone(fixtures.inboxAll), settings, settings_message: message }
  served.routes['/api/inbox'] = (q) => json(q.get('status') === 'waiting' ? fixtures.inbox : inbox)
}

const sent = (path: string, method: string) => served.calls.filter((c) => c.url.split('?')[0] === path && c.init.method === method)
// A field by its label; a hint under it is part of the label's text.
const field = (label: string) => screen.getByLabelText(label, { exact: false })
const page = () => screen.findByRole('heading', { name: 'Statements by email', level: 1 })

describe('statements by email', () => {
  it('explains the Google app password and warns against the normal password', async () => {
    withSettings(NOTHING_SAVED)
    openApp('/imports/mailbox')
    await page()
    expect(screen.getByText(/turn on 2-Step Verification/)).toBeInTheDocument()
    expect(screen.getByText(/App passwords/)).toBeInTheDocument()
    expect(screen.getByRole('note')).toHaveTextContent('Never enter the normal password of a Google account here')
  })

  it('says which emails to turn on for what was ticked, with the filters to paste', async () => {
    withSettings(NOTHING_SAVED)
    served.routes['/api/setup'] = () => json({ owned: [{ member_id: 1, kind: 'NPS' }, { member_id: 1, kind: 'FD' }], missing: [], accepted: false, incomplete: false, banner: false })
    openApp('/imports/mailbox')
    await page()
    const list = screen.getByRole('list', { name: 'Emails to turn on' })
    await waitFor(() => expect(within(list).getAllByRole('listitem')).toHaveLength(1))
    expect(list).toHaveTextContent('Protean')
    expect(screen.getByText(/^from:\(cdslstatement\.com OR/)).toHaveTextContent('has:attachment')
    expect(screen.queryByText('from:(paasa.co)')).toBeNull()
    expect(screen.getByText(/A filter does not work for these/)).toHaveTextContent('Forward fixed deposit advices yourself')
  })

  it('lists every email when nothing was ticked', async () => {
    withSettings(NOTHING_SAVED)
    openApp('/imports/mailbox')
    await page()
    expect(within(screen.getByRole('list', { name: 'Emails to turn on' })).getAllByRole('listitem')).toHaveLength(5)
    // An order email has no attachment, so its filter must not ask for one.
    expect(screen.getByText('from:(paasa.co)')).toBeInTheDocument()
  })

  it('says who gets the summary email, also when no one is the default', async () => {
    withSettings({ ...SAVED, member_addresses: { 1: ['asha.madeup@example.com', 'asha.two@example.com'], 2: ['ravi.madeup@example.com'] } })
    openApp('/imports/mailbox')
    await page()
    expect(await screen.findByText(/summary email goes to/)).toHaveTextContent('Asha Tester, at asha.madeup@example.com')
  })

  it('without a default member, the first person with an address gets the summary email', async () => {
    withSettings(SAVED)
    served.routes['/api/members'] = () => json(fixtures.members.map((m) => ({ ...m, is_default: false })))
    openApp('/imports/mailbox')
    await page()
    expect(await screen.findByText(/summary email goes to/)).toHaveTextContent('Ravi Tester, at ravi.madeup@example.com')
  })

  it('says when nobody gets the summary email', async () => {
    withSettings(NOTHING_SAVED)
    openApp('/imports/mailbox')
    await page()
    expect(await screen.findByText(/Nobody gets the summary email yet/)).toBeInTheDocument()
  })

  it('shows saved passwords only as saved, never their value', async () => {
    withSettings(SAVED)
    openApp('/imports/mailbox')
    await page()
    expect(field('Gmail address that receives the statements')).toHaveValue('statements.madeup@example.com')
    const app = field('App password')
    expect(app).toHaveValue('')
    expect(app).toHaveAttribute('type', 'password')
    // Not offered to the browser's or a password manager's store: the server keeps it.
    expect(app).toHaveAttribute('autocomplete', 'off')
    expect(app).toHaveAttribute('data-1p-ignore', 'true')
    expect(app).toHaveAttribute('data-lpignore', 'true')
    expect(within(app.closest('label')!).getByText('Saved. Leave empty to keep it.')).toBeInTheDocument()
    expect(within(field('CAMS password').closest('label')!).getByText('Saved. Leave empty to keep it.')).toBeInTheDocument()
    expect(field('Ravi Tester’s birth date')).toHaveValue('')
    expect(field('Addresses Ravi Tester forwards statements from')).toHaveValue('ravi.madeup@example.com')
  })

  it('sends only what was typed, clears the passwords, keeps nothing in the browser, and tests the mailbox', async () => {
    const user = userEvent.setup()
    withSettings(NOTHING_SAVED)
    served.routes['/api/inbox/settings'] = () => json(SAVED)
    served.routes['/api/inbox/test'] = () => json({ ok: true, reason: null, unprocessed: 3 })
    openApp('/imports/mailbox')
    await page()
    await user.type(field('Gmail address that receives the statements'), 'statements.madeup@example.com')
    await user.type(field('App password'), typedApp)
    await user.type(field('CAMS password'), typedCams)
    await user.type(field('Ravi Tester’s birth date'), '1981-03-05')
    await user.click(screen.getByRole('button', { name: 'Save' }))

    await waitFor(() => expect(sent('/api/inbox/settings', 'PUT')).toHaveLength(1))
    expect(JSON.parse(sent('/api/inbox/settings', 'PUT')[0].init.body as string)).toEqual({
      address: 'statements.madeup@example.com',
      app_password: typedApp,
      cams_password: typedCams,
      birth_dates: { 2: '1981-03-05' },
    })
    expect(await screen.findByRole('status')).toHaveTextContent('Saved. Connected: 3 emails not read yet.')
    expect(sent('/api/inbox/test', 'POST')).toHaveLength(1)
    expect(field('App password')).toHaveValue('')
    expect(field('CAMS password')).toHaveValue('')
    expect(field('Ravi Tester’s birth date')).toHaveValue('')
    const kept = JSON.stringify({ ...localStorage }) + JSON.stringify({ ...sessionStorage })
    expect(kept).not.toContain(typedApp)
    expect(kept).not.toContain(typedCams)
  })

  it('keeps the answer on screen when the saved settings come back changed', async () => {
    const user = userEvent.setup()
    let saved = false
    served.routes['/api/inbox'] = (q) =>
      json(q.get('status') === 'waiting' ? fixtures.inbox : { ...structuredClone(fixtures.inboxAll), settings: saved ? SAVED : NOTHING_SAVED, settings_message: null })
    served.routes['/api/inbox/settings'] = () => {
      saved = true
      return json(SAVED)
    }
    served.routes['/api/inbox/test'] = () => json({ ok: false, reason: 'The app password was refused.', unprocessed: null })
    openApp('/imports/mailbox')
    await page()
    await user.type(field('Gmail address that receives the statements'), 'statements.madeup@example.com')
    await user.type(field('App password'), typedApp)
    await user.click(screen.getByRole('button', { name: 'Save' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Not connected: The app password was refused.')
    expect(screen.getByRole('status')).toHaveTextContent('Saved.')
    // The reloaded settings show as saved, and the answer is still there.
    await waitFor(() => expect(within(field('App password').closest('label')!).getByText('Saved. Leave empty to keep it.')).toBeInTheDocument())
    expect(screen.getByRole('alert')).toHaveTextContent('Not connected')
  })

  it('clears the passwords and shows why when the server refuses them', async () => {
    const user = userEvent.setup()
    withSettings(NOTHING_SAVED)
    served.routes['/api/inbox/settings'] = () =>
      json({ error: { code: 'INVALID', message: 'a Google app password is 16 letters; do not enter your normal password' } }, 422)
    openApp('/imports/mailbox')
    await page()
    await user.type(field('App password'), 'not-sixteen')
    await user.click(screen.getByRole('button', { name: 'Save' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('do not enter your normal password')
    expect(field('App password')).toHaveValue('')
    expect(sent('/api/inbox/test', 'POST')).toHaveLength(0)
  })

  it('tests a saved mailbox and says why it cannot be read', async () => {
    const user = userEvent.setup()
    withSettings(SAVED)
    served.routes['/api/inbox/test'] = () => json({ ok: false, reason: 'The app password was refused.', unprocessed: null })
    openApp('/imports/mailbox')
    await page()
    await user.click(screen.getByRole('button', { name: 'Test the mailbox' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('Not connected: The app password was refused.')
    expect(sent('/api/inbox/settings', 'PUT')).toHaveLength(0)
  })

  it('sends nothing when nothing was changed', async () => {
    const user = userEvent.setup()
    withSettings(SAVED)
    openApp('/imports/mailbox')
    await page()
    await user.click(screen.getByRole('button', { name: 'Save' }))
    expect(await screen.findByRole('status')).toHaveTextContent('Nothing to save.')
    expect(sent('/api/inbox/settings', 'PUT')).toHaveLength(0)
  })

  it('says why where this computer cannot keep the passwords, and shows no form', async () => {
    withSettings(null, 'Passwords are kept in the desktop keyring, which this computer lacks.')
    openApp('/imports/mailbox')
    await page()
    expect(screen.getByText('Passwords are kept in the desktop keyring, which this computer lacks.')).toBeInTheDocument()
    expect(screen.queryByLabelText('App password', { exact: false })).toBeNull()
  })

  it('is reached from the Imports page', async () => {
    const user = userEvent.setup()
    withSettings(NOTHING_SAVED)
    openApp('/imports')
    const note = await screen.findByRole('region', { name: 'Set up statements by email' })
    await user.click(within(note).getByRole('link', { name: 'Set it up' }))
    expect(await page()).toBeInTheDocument()
  })
})

describe('where passwords may go', () => {
  it('is this computer or https only', () => {
    expect(privateLine({ protocol: 'http:', hostname: 'localhost' })).toBe(true)
    expect(privateLine({ protocol: 'http:', hostname: '127.0.0.1' })).toBe(true)
    expect(privateLine({ protocol: 'http:', hostname: '[::1]' })).toBe(true)
    expect(privateLine({ protocol: 'https:', hostname: 'dhanboard.example.com' })).toBe(true)
    expect(privateLine({ protocol: 'http:', hostname: '192.168.1.20' })).toBe(false)
    expect(privateLine({ protocol: 'http:', hostname: 'laptop.local' })).toBe(false)
  })
})
