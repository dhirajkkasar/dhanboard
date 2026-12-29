// The first-time setup: the people of the household, added in the browser.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { fixtures, json, openApp, serve, type Served } from '@/test/server'
import type { Member, SetupChange, SetupState } from '@/api/types'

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

const setupState = (more: Partial<SetupState> = {}): SetupState => ({ owned: [], missing: [], accepted: false, incomplete: false, banner: false, ...more })

describe('setting up the household', () => {
  it('adds people, one after another', async () => {
    const user = userEvent.setup()
    openApp('/setup')
    expect(await screen.findByRole('heading', { name: 'Set up Dhanboard', level: 1 })).toBeInTheDocument()
    // Nothing to go on to until there is someone.
    expect(screen.queryByRole('heading', { name: 'Bring in past statements' })).toBeNull()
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
    expect(screen.getByRole('heading', { name: 'Bring in past statements' })).toBeInTheDocument()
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

describe('bringing in past statements', () => {
  const found = (more: object = {}) => ({
    kind: 'zerodha', preview_id: 'p1', new_count: 1, duplicate_count: 2, warnings: [], risks: [], notes: [],
    transactions: [{ txn_id: 't1', asset_name: 'MADEUP LTD', date: '2025-01-02', amount_inr: -1500, is_duplicate: false }], ...more,
  })
  const refusal = (code: string, message: string, status = 409) => json({ error: { code, message } }, status)
  const forms = () => served.calls.filter((c) => c.url.startsWith('/api/imports/files')).map((c) => ({ url: c.url, form: c.init.body as FormData }))
  const commits = () => served.calls.filter((c) => c.url.includes('/commit')).map((c) => c.url)
  const pick = async (user: ReturnType<typeof userEvent.setup>, ...names: string[]) =>
    user.upload(await screen.findByLabelText('Choose files'), names.map((n) => new File(['x'], n)))

  beforeEach(() => {
    people = [{ id: 1, pan: 'ABCPE1234F', name: 'Asha Tester', is_default: true }, { id: 2, pan: 'ABCPF1234G', name: 'Ravi Tester', is_default: false }] as Member[]
    served.routes['/api/imports/p1/commit'] = () => json({ inserted: 1, skipped: 2, errors: [] })
  })

  it('says which statement to download for each kind of investment ticked, and where', async () => {
    const all = (['MF', 'STOCK_IN', 'NPS', 'EPF', 'PPF', 'FD', 'STOCK_US'] as const).map((kind) => ({ member_id: 1, kind }))
    served.routes['/api/setup'] = () => json(setupState({ owned: all, missing: all.slice(1), incomplete: true, banner: true }))
    openApp('/setup')
    const list = await screen.findByRole('list', { name: 'Statements to download' })
    for (const words of ['Mutual funds', 'Tradebook (CSV), one for each financial year', 'NPS', 'EPF', 'PPF', 'Fixed deposits', 'Interactive Brokers', 'Fidelity']) {
      expect(list).toHaveTextContent(words)
    }
    expect(within(list).getAllByText('Added')).toHaveLength(1)
    expect(within(list).getAllByText('To add for Asha Tester')).toHaveLength(7)
    for (const link of within(list).getAllByRole('link')) {
      expect(link).toHaveAttribute('href', expect.stringMatching(/^https:/))
      expect(link).toHaveAttribute('rel', 'noreferrer')
    }
  })

  it('shows what a file is and adds, and saves it only when told to', async () => {
    const user = userEvent.setup()
    served.routes['/api/imports/files'] = () => json(found())
    openApp('/setup')
    await user.selectOptions(await screen.findByLabelText('Whose statements?'), 'Ravi Tester')
    await pick(user, 'book.csv')
    const list = await screen.findByRole('list', { name: 'Files chosen' })
    expect(await within(list).findByText('1 new, 2 already here')).toBeInTheDocument()
    expect(list).toHaveTextContent('MADEUP LTD')
    expect(forms()[0].url).toContain('member_id=2')
    expect(commits()).toEqual([])
    await user.click(within(list).getByRole('button', { name: 'Save' }))
    expect(await within(list).findByText('Saved: 1 new, 2 already here.')).toBeInTheDocument()
    expect(commits()).toEqual(['/api/imports/p1/commit'])
  })

  it('asks for the password of a locked PDF, and sends it with that file only', async () => {
    const user = userEvent.setup()
    served.routes['/api/imports/files'] = (_q, init) => ((init?.body as FormData).get('password') === 'made-up' ? json(found({ kind: 'cas' })) : refusal('PASSWORD_NEEDED', 'This PDF is locked.'))
    openApp('/setup')
    await pick(user, 'cas.pdf')
    await user.type(await screen.findByLabelText('PDF password', { exact: false }), 'made-up')
    await user.click(screen.getByRole('button', { name: 'Open' }))
    expect(await screen.findByText('1 new, 2 already here')).toBeInTheDocument()
    await pick(user, 'other.pdf')
    expect(await screen.findByText('This PDF is locked.')).toBeInTheDocument()
    expect(forms().map((f) => f.form.get('password'))).toEqual([null, 'made-up', null])
  })

  it('says whose holdings a file is added to, even with one person', async () => {
    const user = userEvent.setup()
    people = people.slice(0, 1)
    served.routes['/api/imports/files'] = () => json(found())
    openApp('/setup')
    await pick(user, 'fd.pdf')
    expect(await screen.findByRole('list', { name: 'Files chosen' })).toHaveTextContent('For Asha Tester')
  })

  it('asks which share a Fidelity file is about', async () => {
    const user = userEvent.setup()
    served.routes['/api/imports/files'] = (_q, init) => ((init?.body as FormData).get('share') ? json(found({ kind: 'fidelity_open' })) : refusal('SHARE_NEEDED', 'Which share?'))
    openApp('/setup')
    await pick(user, 'lots.csv')
    await user.type(await screen.findByLabelText('Share symbol'), 'AMZN')
    await user.click(screen.getByRole('button', { name: 'Open' }))
    expect(await screen.findByText('1 new, 2 already here')).toBeInTheDocument()
  })

  it('saves a file with a risk only as "Save anyway", and says so to the server', async () => {
    const user = userEvent.setup()
    served.routes['/api/imports/files'] = () => json(found({ risks: ['More units were sold than bought.'] }))
    openApp('/setup')
    await pick(user, 'book.csv')
    expect(await screen.findByText('More units were sold than bought.')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Save' })).toBeNull()
    await user.click(screen.getByRole('button', { name: 'Save anyway' }))
    await waitFor(() => expect(commits()).toEqual(['/api/imports/p1/commit?accept_risks=true']))
  })

  it('checks a file again once an older one was saved', async () => {
    const user = userEvent.setup()
    let risks = ['An earlier purchase is missing.']
    served.routes['/api/imports/files'] = () => json(found({ risks }))
    openApp('/setup')
    await pick(user, 'book.csv')
    const again = await screen.findByRole('button', { name: 'Check again' })
    risks = []
    await user.click(again)
    expect(await screen.findByRole('button', { name: 'Save' })).toBeInTheDocument()
    expect(screen.queryByText('An earlier purchase is missing.')).toBeNull()
  })

  it('goes on to the next file when one cannot be read', async () => {
    const user = userEvent.setup()
    served.routes['/api/imports/files'] = (_q, init) => (((init?.body as FormData).get('file') as File).name === 'photo.pdf' ? refusal('VALIDATION_ERROR', 'Not a statement.', 422) : json(found({ new_count: 0, transactions: [] })))
    openApp('/setup')
    await pick(user, 'photo.pdf', 'book.csv')
    expect(await screen.findByRole('alert')).toHaveTextContent('Not a statement.')
    expect(await screen.findByText('Everything in it is already here.')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Save' })).toBeNull()
  })
})

describe('what each person owns', () => {
  let state: SetupState
  const puts = () => served.calls.filter((c) => c.url === '/api/setup' && c.init.method === 'PUT').map((c) => JSON.parse(String(c.init.body)) as SetupChange)
  const gap = { owned: [{ member_id: 1, kind: 'NPS' as const }], missing: [{ member_id: 1, kind: 'NPS' as const }], incomplete: true, banner: true }

  beforeEach(() => {
    people = [{ id: 1, pan: 'ABCPE1234F', name: 'Asha Tester', is_default: true }] as Member[]
    state = setupState()
    // As the server answers: ticks are kept, and accepting closes the banner only.
    served.routes['/api/setup'] = (_q, init) => {
      if (init.method === 'PUT') {
        const { tick, skipped, accepted } = JSON.parse(String(init.body)) as SetupChange
        if (tick) {
          const one = { member_id: tick.member_id, kind: tick.kind }
          state = setupState(tick.on ? { owned: [one], missing: [one], incomplete: true, banner: true } : {})
        }
        if (skipped) state = { ...state, incomplete: true, banner: true }
        if (accepted) state = { ...state, accepted, banner: false }
      }
      return json(state)
    }
  })

  it('is ticked, and only its statements are listed', async () => {
    const user = userEvent.setup()
    openApp('/setup')
    expect(await screen.findByText(/^Tick what you have above/)).toBeInTheDocument()
    await waitFor(() => expect(screen.getByRole('checkbox', { name: 'NPS' })).toBeEnabled())
    await user.click(screen.getByRole('checkbox', { name: 'NPS' }))
    const list = await screen.findByRole('list', { name: 'Statements to download' })
    expect(within(list).getAllByRole('listitem')).toHaveLength(1)
    expect(list).toHaveTextContent('Protean')
    expect(puts()).toEqual([{ tick: { member_id: 1, kind: 'NPS', on: true } }])
  })

  it('warns before the setup is skipped, then reminds on the overview', async () => {
    const user = userEvent.setup()
    openApp('/setup')
    await user.click(await screen.findByRole('button', { name: 'Skip for now' }))
    expect(screen.getByRole('heading', { name: 'We recommend doing this now' })).toBeInTheDocument()
    expect(puts()).toEqual([])
    await user.click(screen.getByRole('button', { name: 'Skip anyway' }))
    expect(await screen.findByRole('region', { name: 'Past statements' })).toHaveTextContent('Your past statements are not in yet.')
    expect(puts()).toEqual([{ skipped: true }])
  })

  it('names what is missing, and the banner closes only by accepting the risk', async () => {
    const user = userEvent.setup()
    state = setupState(gap)
    openApp('/goals')
    const banner = await screen.findByRole('region', { name: 'Past statements' })
    expect(banner).toHaveTextContent('Still to bring in: NPS.')
    await user.click(within(banner).getByRole('button', { name: /^Close/ }))
    expect(puts()).toEqual([])
    await user.click(within(banner).getByRole('button', { name: 'I accept, close it' }))
    await waitFor(() => expect(screen.queryByRole('region', { name: 'Past statements' })).toBeNull())
    expect(puts()).toEqual([{ accepted: true }])
    expect(screen.queryByText(/^History incomplete/)).toBeNull()
  })

  it.each(['/tax', '/itr'])('keeps one line on %s after that', async (path) => {
    state = setupState({ ...gap, accepted: true, banner: false })
    openApp(path)
    expect(await screen.findByText(/^History incomplete: NPS not brought in/)).toBeInTheDocument()
  })

  it('says nothing in a household that never used the setup', async () => {
    openApp('/tax')
    await waitFor(() => expect(served.calls.some((c) => c.url === '/api/setup')).toBe(true))
    expect(screen.queryByText(/History incomplete/)).toBeNull()
    expect(screen.queryByRole('region', { name: 'Past statements' })).toBeNull()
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
