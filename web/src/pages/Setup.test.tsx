// The first-time setup: the people of the household, added in the browser.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { fixtures, json, openApp, serve, type Served } from '@/test/server'
import type { Member } from '@/api/types'

let served: Served
let people: Member[]

beforeEach(() => {
  served = serve()
  people = []
  served.routes['/api/members'] = (_q, init) => {
    if (init?.method !== 'POST') return json(people)
    const { pan, name } = JSON.parse(String(init.body)) as { pan: string; name: string }
    if (people.some((m) => m.pan === pan)) return json({ error: { code: 'CONFLICT', message: 'A member with this PAN already exists' } }, 409)
    const made = { id: people.length + 1, pan, name, is_default: people.length === 0, created_at: '2026-12-29T10:00:00' } as Member
    people = [...people, made]
    return json(made, 201)
  }
})

afterEach(() => {
  vi.unstubAllGlobals()
  localStorage.clear()
})

const sent = () => served.calls.filter((c) => c.url === '/api/members' && c.init.method === 'POST').map((c) => JSON.parse(String(c.init.body)) as unknown)
const fill = async (user: ReturnType<typeof userEvent.setup>, name: string, pan: string) => {
  await user.type(await screen.findByLabelText('Full name', { exact: false }), name)
  await user.type(screen.getByLabelText('PAN', { exact: false }), pan)
  await user.click(screen.getByRole('button', { name: 'Add person' }))
}

describe('setting up the household', () => {
  it('adds people, one after another', async () => {
    const user = userEvent.setup()
    openApp('/setup')
    expect(await screen.findByRole('heading', { name: 'Set up Dhanboard', level: 1 })).toBeInTheDocument()
    // Nothing to go on to until there is someone.
    expect(screen.queryByRole('heading', { name: 'Next' })).toBeNull()
    await fill(user, '  Asha Tester ', 'abcpe1234f')
    const list = await screen.findByRole('list', { name: 'People added' })
    expect(await within(list).findByText('Asha Tester')).toBeInTheDocument()
    expect(sent()).toEqual([{ name: 'Asha Tester', pan: 'ABCPE1234F' }])
    // The PAN is shown masked, and the form is ready for the next person.
    expect(list).not.toHaveTextContent('ABCPE1234F')
    expect(list).toHaveTextContent('E123')
    expect(screen.getByLabelText('PAN', { exact: false })).toHaveValue('')
    expect(screen.getByLabelText('Full name', { exact: false })).toHaveFocus()
    await fill(user, 'Ravi Tester', 'ABCPF1234G')
    expect(await within(list).findByText('Ravi Tester')).toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'Next' })).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Set up statements by email' })).toHaveAttribute('href', '/imports/mailbox')
  })

  it('does not send a PAN of the wrong shape, and says what one looks like', async () => {
    const user = userEvent.setup()
    openApp('/setup')
    await fill(user, 'Asha Tester', 'ABC123')
    expect(await screen.findByRole('alert')).toHaveTextContent('A PAN has five letters, four digits and a letter, such as ABCDE1234F.')
    expect(sent()).toEqual([])
  })

  it('says when the PAN is already there, and keeps what was typed', async () => {
    const user = userEvent.setup()
    people = [{ id: 1, pan: 'ABCPE1234F', name: 'Asha Tester', is_default: true } as Member]
    openApp('/setup')
    await fill(user, 'Asha Again', 'ABCPE1234F')
    expect(await screen.findByRole('alert')).toHaveTextContent('A member with this PAN already exists')
    expect(screen.getByLabelText('Full name', { exact: false })).toHaveValue('Asha Again')
  })
})

describe('the ways to it', () => {
  it('an empty overview leads to the setup, without a command', async () => {
    served.routes['/api/holdings'] = () => json({
      holdings: [], groups: { asset_type: [], asset_class: [], member: [] },
      total: { invested: 0, current_value: 0, current_pnl: 0, alltime_pnl: 0, xirr: null, open_count: 0, closed_count: 0, closed: { put_in: 0, cashed_out: 0, alltime_pnl: 0, xirr: null } },
    })
    openApp('/')
    expect(await screen.findByRole('link', { name: 'Start the setup' })).toHaveAttribute('href', '/setup')
  })

  it('the Imports page links back to it', async () => {
    openApp('/imports')
    expect(await screen.findByRole('link', { name: 'Set up people and past statements' })).toHaveAttribute('href', '/setup')
  })

  it('the mailbox does not take a failed list of people for an empty one', async () => {
    served.routes['/api/members'] = () => json({ error: { code: 'BROKEN', message: 'Not now' } }, 422)
    openApp('/imports/mailbox')
    expect(await screen.findByText(/Couldn't load members/)).toBeInTheDocument()
    expect(screen.queryByRole('heading', { name: 'Whose statements are these?' })).toBeNull()
  })

  it('the mailbox asks for a person first, then carries on', async () => {
    const user = userEvent.setup()
    const settings = { address: null, app_password_set: false, cams_password_set: false, members_with_birth_date: [], member_addresses: {} }
    served.routes['/api/inbox'] = (q) => json(q.get('status') === 'waiting' ? fixtures.inbox : { ...structuredClone(fixtures.inboxAll), settings, settings_message: null })
    openApp('/imports/mailbox')
    expect(await screen.findByRole('heading', { name: 'Whose statements are these?' })).toBeInTheDocument()
    expect(screen.queryByLabelText('App password', { exact: false })).toBeNull()
    await fill(user, 'Asha Tester', 'ABCPE1234F')
    await waitFor(() => expect(screen.getByLabelText('App password', { exact: false })).toBeInTheDocument())
    expect(screen.getByLabelText('Asha Tester’s birth date', { exact: false })).toBeInTheDocument()
  })
})
