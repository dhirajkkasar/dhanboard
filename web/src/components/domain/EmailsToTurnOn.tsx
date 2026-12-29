// Which emails to turn on at each provider, and the Gmail filters that pass them on. Steps
// follow the providers' own pages (checked in December 2026); where none says so, neither do we.
import type { ReactNode } from 'react'
import { useSetup } from '@/state/setup'
import type { OwnedKind } from '@/api/types'

interface Source { kinds: OwnedKind[]; name: string; do: string; site?: [name: string, address: string] }

const SOURCES: Source[] = [
  {
    kinds: ['MF', 'STOCK_IN'], name: 'CDSL statement (eCAS), monthly',
    do: 'If your demat account is with CDSL: give your broker your email address and consent to statements by email. It brings mutual fund transactions, and its shares are compared with yours. It comes in months with a transaction.',
    site: ['CDSL questions and answers', 'https://www.cdslindia.com/cas/faq.html'],
  },
  {
    kinds: ['STOCK_IN'], name: 'Zerodha contract notes', do: 'Nothing to turn on: Zerodha emails one to your registered address on each day you trade.',
    site: ['Zerodha support', 'https://support.zerodha.com/category/console/reports/contract-note/articles/where-can-i-get-the-contract-notes-for-the-trades-i-ve-taken'],
  },
  {
    kinds: ['NPS'], name: 'NPS transaction statement, from Protean',
    do: 'Keep your email address up to date in your Protean login. We found no official page that promises a monthly email. If none comes, download the statement and add it yourself.',
    site: ['Protean CRA', 'https://cra.nps-proteantech.in/CRA/'],
  },
  {
    kinds: ['STOCK_US'], name: 'Interactive Brokers Flex Query',
    do: 'In Performance & Reports, then Flex Queries, press the gear next to Flex Queries Delivery, and turn on email for your Activity Flex Query (CSV, with the Trades section).',
    site: ['Interactive Brokers support', 'https://www.interactivebrokers.com/support/faq/content/configure-delivery-settings-flex-queries-56713821'],
  },
  { kinds: ['STOCK_US'], name: 'Paasa order emails', do: 'Each “order executed” email is read. It has no attachment, so it needs its own filter, below.' },
]

const BY_HAND: [kinds: OwnedKind[], name: string][] = [
  [['FD'], 'fixed deposit advices'], [['EPF'], 'the EPF passbook'], [['PPF'], 'the PPF statement'], [['STOCK_US'], 'Fidelity lot files'],
]

const FILTER = 'from:(cdslstatement.com OR camsonline.com OR mfcentral.com OR proteantech.in OR interactivebrokers.com OR reportsmailer.zerodha.net) has:attachment'
const PAASA = 'from:(paasa.co)'

const Out = ({ href, children }: { href: string; children: ReactNode }) => <a className="lnk" href={href} target="_blank" rel="noreferrer">{children}</a>

export function EmailsToTurnOn() {
  const { setup } = useSetup()
  const owned = new Set((setup?.owned ?? []).map((o) => o.kind))
  // Nothing ticked in the setup: everything is listed.
  const mine = (kinds: OwnedKind[]) => owned.size === 0 || kinds.some((k) => owned.has(k))
  const byHand = BY_HAND.filter(([kinds]) => mine(kinds)).map(([, name]) => name)
  return (
    <section className="mt-10 max-w-3xl" aria-labelledby="mailbox-emails">
      <h2 id="mailbox-emails" className="mb-2">Emails to turn on</h2>
      <ul aria-label="Emails to turn on">
        {SOURCES.filter((s) => mine(s.kinds)).map((s) => (
          <li key={s.name} className="border-t border-border py-3.5">
            <p className="font-medium">{s.name}</p>
            <p className="text-sm text-secondary">{s.do}{s.site && <> <Out href={s.site[1]}>{s.site[0]}</Out></>}</p>
          </li>
        ))}
      </ul>
      <h3 className="mb-2 mt-6">Pass them on to the statements mailbox</h3>
      <p className="text-secondary">Do this once in the Gmail account of each person who gets statements:</p>
      <ol className="mt-2 list-decimal space-y-2 pl-5 text-secondary">
        <li>In Settings, under Forwarding and POP/IMAP, add the statements mailbox as a forwarding address. Gmail sends it a link: open that mailbox and confirm.</li>
        <li>
          Paste this in Gmail’s search box, then choose Create filter and Forward it to:
          <code className="mt-1 block select-all rounded-lg border border-border bg-card px-3 py-2 text-sm break-words text-primary">{FILTER}</code>
          {mine(['STOCK_US']) && <>For Paasa, a second filter: <code className="select-all rounded-lg border border-border bg-card px-2 py-0.5 text-sm text-primary">{PAASA}</code></>}
        </li>
      </ol>
      <p className="mt-2 text-sm text-secondary"><Out href="https://support.google.com/mail/answer/10957">Google’s steps for forwarding</Out></p>
      {byHand.length > 0 && (
        <p className="mt-4 text-secondary">
          Forward {new Intl.ListFormat('en-IN').format(byHand)} yourself, with Gmail’s Forward button. A filter does not work for these: only an address
          saved for a person below is trusted to send them.
        </p>
      )}
    </section>
  )
}
