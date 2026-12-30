// Statements by email: the mailbox Dhanboard reads, set up or changed here. Never required:
// files can always be imported by hand. Passwords go only to this computer or over https, are
// kept by the server in the system's secret store, and are cleared from the fields as soon as
// they are sent; nothing is kept in the browser, and saved ones show only as "saved".
import { useId, useState, type FormEvent } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { api } from '@/api/endpoints'
import { useImports } from '@/hooks/data'
import { useMembers } from '@/state/members'
import { AskingPermission } from '@/components/domain/AskingPermission'
import { EmailsToTurnOn } from '@/components/domain/EmailsToTurnOn'
import { People } from '@/components/domain/People'
import { Field } from '@/components/ui/Field'
import { Link } from '@/components/ui/Link'
import { ErrorBanner } from '@/components/ui/ErrorBanner'
import { RowsSkeleton } from '@/components/ui/Skeleton'
import type { ConnectionTest, MailboxSettings, MailboxSettingsInput, Member } from '@/api/types'

const LOCAL_HOSTS = ['localhost', '127.0.0.1', '[::1]', '::1']

/** Passwords are sent only to this computer, or over https. */
export function privateLine(where: { protocol: string; hostname: string }): boolean {
  return where.protocol === 'https:' || LOCAL_HOSTS.includes(where.hostname)
}

const SAVED_HINT = 'Saved. Leave empty to keep it.'

/** Asks browsers and password managers not to offer, fill or save these: the server keeps them. */
const NOT_SAVED_BY_BROWSER = { autoComplete: 'off', 'data-1p-ignore': 'true', 'data-lpignore': 'true', 'data-bwignore': 'true' } as const

const tested = (r: ConnectionTest): string =>
  r.ok
    ? `Connected: ${r.unprocessed ?? 0} ${r.unprocessed === 1 ? 'email' : 'emails'} not read yet.`
    : `Not connected: ${r.reason ?? 'no reason given'}`

const listOf = (typed: string): string[] => typed.split(',').map((a) => a.trim()).filter((a) => a !== '')

/** Who gets the summary email, as the server picks it: the default member, or with none the first who has an address. */
function SummaryGoesTo({ saved, members }: { saved: MailboxSettings; members: Member[] }) {
  const first = (m: Member) => saved.member_addresses[String(m.id)]?.[0]
  const to = members.find((m) => m.is_default) ?? [...members].sort((a, b) => a.id - b.id).find((m) => first(m))
  const address = to && first(to)
  return (
    <p className="border-t border-border pt-4 text-sm text-secondary">
      {to && address
        ? `After each statement check, a summary email goes to ${to.name}, at ${address}. It has the household’s net worth and other amounts.`
        : `Nobody gets the summary email yet. To get one after each statement check, save an address ${to ? `for ${to.name}` : 'for a person'} above.`}
    </p>
  )
}

function MailboxForm({ saved, members }: { saved: MailboxSettings; members: Member[] }) {
  const client = useQueryClient()
  const savedAddresses = (id: number) => (saved.member_addresses[String(id)] ?? []).join(', ')
  const [address, setAddress] = useState(saved.address ?? '')
  // Secrets live only in these fields, and only until they are sent.
  const [appPassword, setAppPassword] = useState('')
  const [camsPassword, setCamsPassword] = useState('')
  const [births, setBirths] = useState<Record<number, string>>({})
  // Each member's addresses as typed; untouched ones show what is saved, even if the members
  // arrive after the form.
  const [typed, setTyped] = useState<Record<number, string>>({})
  const addressesOf = (id: number) => typed[id] ?? savedAddresses(id)
  const [busy, setBusy] = useState(false)
  const [done, setDone] = useState<string | null>(null)
  const [problem, setProblem] = useState<string | null>(null)

  function changes(): MailboxSettingsInput {
    const input: MailboxSettingsInput = {}
    if (address.trim() !== '' && address.trim() !== saved.address) input.address = address.trim()
    if (appPassword.trim() !== '') input.app_password = appPassword
    if (camsPassword.trim() !== '') input.cams_password = camsPassword.trim()
    const dates = Object.entries(births).filter(([, d]) => d !== '')
    if (dates.length) input.birth_dates = Object.fromEntries(dates)
    const lists = members
      .filter((m) => listOf(addressesOf(m.id)).join(', ') !== savedAddresses(m.id) && listOf(addressesOf(m.id)).length > 0)
      .map((m) => [String(m.id), listOf(addressesOf(m.id))])
    if (lists.length) input.member_addresses = Object.fromEntries(lists)
    return input
  }

  async function test(prefix = '') {
    try {
      const r = await api.inbox.test()
      if (r.ok) setDone(`${prefix}${tested(r)}`)
      else {
        setDone(prefix ? prefix.trim() : null)
        setProblem(tested(r))
      }
    } catch (e) {
      setProblem((e as Error).message)
    }
  }

  async function save(e: FormEvent) {
    e.preventDefault()
    setDone(null)
    setProblem(null)
    const input = changes()
    // Sent or not, the secrets leave the page now.
    setAppPassword('')
    setCamsPassword('')
    setBirths({})
    if (Object.keys(input).length === 0) {
      setDone('Nothing to save.')
      return
    }
    setBusy(true)
    try {
      await api.inbox.saveSettings(input)
      void client.invalidateQueries({ queryKey: ['inbox'] })
      await test('Saved. ')
    } catch (err) {
      setProblem((err as Error).message)
    } finally {
      setBusy(false)
    }
  }

  async function testOnly() {
    setDone(null)
    setProblem(null)
    setBusy(true)
    await test()
    setBusy(false)
  }

  const ready = !!saved.address && saved.app_password_set
  return (
    <form className="mt-8 max-w-xl space-y-4" onSubmit={save} autoComplete="off">
      <Field label="Gmail address that receives the statements">
        <input className="input w-full" type="email" autoComplete="off" value={address} onChange={(e) => setAddress(e.target.value)} placeholder="A Gmail address kept for statements" />
      </Field>
      <Field label="App password" hint={saved.app_password_set ? SAVED_HINT : 'The 16 letters Google shows, with or without spaces.'}>
        <input className="input w-full" type="password" value={appPassword} onChange={(e) => setAppPassword(e.target.value)} {...NOT_SAVED_BY_BROWSER} />
      </Field>
      <Field label="CAMS password" hint={saved.cams_password_set ? SAVED_HINT : 'The password you chose on the CAMS form, for its statements.'}>
        <input className="input w-full" type="password" value={camsPassword} onChange={(e) => setCamsPassword(e.target.value)} {...NOT_SAVED_BY_BROWSER} />
      </Field>
      <p className="text-sm text-secondary">Dhanboard keeps these passwords in this computer’s own secret store. If the browser offers to save them, there is no need.</p>
      {members.map((m) => (
        <fieldset key={m.id} className="space-y-3 border-t border-border pt-4">
          <legend className="sr-only">{m.name}</legend>
          <Field
            label={`${m.name}’s birth date`}
            hint={saved.members_with_birth_date.includes(m.id) ? SAVED_HINT : 'NPS and Paasa use it in their PDF passwords.'}
          >
            <input className="input max-w-56" type="date" autoComplete="off" value={births[m.id] ?? ''} onChange={(e) => setBirths({ ...births, [m.id]: e.target.value })} />
          </Field>
          <Field label={`Addresses ${m.name} forwards statements from`} hint="Separated by commas.">
            <input className="input w-full" type="text" autoComplete="off" value={addressesOf(m.id)} onChange={(e) => setTyped({ ...typed, [m.id]: e.target.value })} />
          </Field>
        </fieldset>
      ))}
      <SummaryGoesTo saved={saved} members={members} />
      <div className="flex flex-wrap items-center gap-3 pt-2">
        <button type="submit" className="ctl ctl-main" disabled={busy}>{busy ? 'Saving…' : 'Save'}</button>
        {ready && <button type="button" className="ctl" disabled={busy} onClick={testOnly}>Test the mailbox</button>}
      </div>
      {done && <p role="status" className="rounded-xl border border-border bg-card px-4 py-3">{done}</p>}
      {problem && <p role="alert" className="rounded-xl border border-loss/30 bg-loss-subtle px-4 py-3 text-loss">{problem}</p>}
    </form>
  )
}

export default function MailboxPage() {
  const { settings, settingsMessage, loading, error, reload } = useImports()
  const { members, loading: membersLoading, error: membersError } = useMembers()
  const warning = useId()
  const here = privateLine(window.location)
  return (
    <div className="wrap pt-8">
      <p className="text-sm"><Link href="/imports" className="lnk">Imports</Link></p>
      <h1>Statements by email</h1>
      <p className="mt-2 max-w-2xl text-secondary">
        Dhanboard can read your statements from a Gmail mailbox kept for them, so you need not import them yourself. It is never
        required: importing files by hand works with or without it.
      </p>
      {error && <div className="mt-6"><ErrorBanner message={error} onRetry={reload} /></div>}
      {loading || membersLoading ? <div className="mt-6"><AskingPermission /><RowsSkeleton rows={3} /></div> : !settings ? (
        settingsMessage && <p className="mt-6 rounded-xl border border-border bg-card px-4 py-3">{settingsMessage}</p>
      ) : !here ? (
        <p className="mt-6 rounded-xl border border-border bg-card px-4 py-3">
          Passwords are only sent to this computer or over https. Open Dhanboard on the computer it runs on, at
          http://localhost:{window.location.port || '80'}, to set up the mailbox.
        </p>
      ) : (
        <>
          <section className="mt-8 max-w-2xl" aria-labelledby="mailbox-steps">
            <h2 id="mailbox-steps" className="mb-2">Before you start</h2>
            <ol className="list-decimal space-y-1 pl-5 text-secondary">
              <li>Create a Gmail account for statements only.</li>
              <li>In its Google Account, under Security, turn on 2-Step Verification.</li>
              <li>Then open App passwords (search for it in the Google Account), create one named Dhanboard, and copy its 16 letters.</li>
            </ol>
            <p role="note" aria-labelledby={warning} className="mt-4 rounded-xl border border-warn/40 bg-gold-subtle px-4 py-3">
              <b id={warning} className="font-medium">Never enter the normal password of a Google account here.</b>{' '}
              Dhanboard needs only the app password, which reads this one mailbox and can be removed in the Google Account at any time.
            </p>
          </section>
          <EmailsToTurnOn />
          {members.length === 0 && !membersError ? (
            <section className="mt-8" aria-labelledby="mailbox-people">
              <h2 id="mailbox-people" className="mb-2">Whose statements are these?</h2>
              <p className="mb-5 max-w-2xl text-secondary">
                A statement is matched to a person by PAN. Add the first person here; others can be added in the{' '}
                <Link href="/setup" className="lnk">setup</Link>.
              </p>
              <People />
            </section>
          ) : (
          /* Mounted once: a save reloads the settings, and the form keeps its answer on screen. */
          <MailboxForm saved={settings as unknown as MailboxSettings} members={members} />
          )}
        </>
      )}
    </div>
  )
}
