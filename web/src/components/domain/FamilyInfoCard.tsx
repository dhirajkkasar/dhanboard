import { useState } from 'react'
import type { FamilyCard, Loan } from '@/api/types'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { cardSummary, isIdentifier, isLink, maskDigits, missingFields } from '@/lib/familyInfo'
import { usePrefs as usePrivateMode } from '@/state/prefs'

function CopyButton({ name, value }: { name: string; value: string }) {
  const [copied, setCopied] = useState(false)
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(value)
      setCopied(true)
      setTimeout(() => setCopied(false), 1500)
    } catch {
      setCopied(false)
    }
  }
  return <button onClick={copy} aria-label={`Copy ${name}`} className="lnk ml-3 text-sm print:hidden">{copied ? 'Copied' : 'Copy'}</button>
}

/** A number stays hidden until Show. On paper it is printed, unless amounts are hidden too. */
function Hidden({ name, value }: { name: string; value: string }) {
  const { isPrivate } = usePrivateMode()
  const [asked, setShown] = useState(false)
  const shown = asked && !isPrivate
  const digits = value.replace(/\s/g, '')
  const masked = `••••${!isPrivate && digits.length > 6 ? ` ${digits.slice(-4)}` : ''}`
  return (
    <>
      <span className="print:hidden">{shown ? value : masked}</span>
      <span className="hidden print:inline">{isPrivate ? '••••' : value}</span>
      {!isPrivate && <button onClick={() => setShown(!shown)} aria-label={`${shown ? 'Hide' : 'Show'} ${name}`} className="lnk ml-3 text-sm print:hidden">{shown ? 'Hide' : 'Show'}</button>}
      {!isPrivate && <CopyButton name={name} value={value} />}
    </>
  )
}

function FieldValue({ name, value }: { name: string; value: string }) {
  const { isPrivate } = usePrivateMode()
  if (isPrivate && !isIdentifier(name, value)) return <>{maskDigits(value)}</>
  if (isLink(value)) return <a href={value.trim()} target="_blank" rel="noopener noreferrer" className="lnk break-all">{value}</a>
  return isIdentifier(name, value) ? <Hidden name={name} value={value} /> : <>{value}</>
}

/** The month a loan's last EMI falls in, as `Jun 2037`. */
const month = (iso: string) => new Date(`${iso}T00:00:00Z`).toLocaleDateString('en-IN', { month: 'short', year: 'numeric', timeZone: 'UTC' })

/** What an open loan comes to today, worked out by the server from the card's own fields. */
function LoanToday({ loan }: { loan: Loan }) {
  const { formatINR } = usePrivateMoney()
  return (
    <p className="mt-3 max-w-[70ch]">
      {loan.owed != null && <>About {formatINR(loan.owed)} owed now{loan.paid_off ? `, paid off in ${month(loan.paid_off)} at this EMI` : ''}. </>}
      {loan.note && <span className="text-secondary">{loan.note}</span>}
    </p>
  )
}

/** One line that opens into its details. `open` is controlled, so printing can open them all. */
export function FamilyInfoCard({ card, loan, owner, open, onToggle, onEdit }: {
  card: FamilyCard
  /** For an open loan: what it comes to today. */
  loan?: Loan
  owner: string | null        // null when there is nobody to tell apart
  open: boolean
  onToggle: () => void
  onEdit: () => void
}) {
  const { isPrivate } = usePrivateMode()
  const plain = (text: string) => (isPrivate ? maskDigits(text) : text)
  const fields = Object.entries(card.fields ?? {}).filter(([, value]) => String(value).trim())
  const toAdd = missingFields(card)
  const id = `card-${card.id}`
  return (
    <div className="break-inside-avoid border-t border-border">
      <button aria-expanded={open} aria-controls={id} onClick={onToggle} className="flex w-full items-baseline justify-between gap-4 py-3.5 text-left hover:bg-soft/50">
        <span className="flex min-w-0 items-baseline gap-2.5"><span className="chev print:hidden" aria-hidden /><span><b className="font-semibold">{plain(card.label)}</b>{!open && <span className="ml-3 text-sm text-secondary">{plain(cardSummary(card))}</span>}</span></span>
        {owner && owner !== card.label && <span className="shrink-0 text-sm text-secondary">{owner}</span>}
      </button>
      {open && (
        <div id={id} className="pb-6 pl-[18px]">
          <dl className="grid grid-cols-[minmax(110px,180px)_minmax(0,1fr)] gap-x-5 gap-y-2.5">
            {fields.map(([name, value]) => (
              <div key={name} className="contents"><dt className="text-secondary">{plain(name)}</dt><dd className="break-words"><FieldValue name={name} value={String(value)} /></dd></div>
            ))}
          </dl>
          {loan && <LoanToday loan={loan} />}
          {card.notes && <p className="mt-3 max-w-[70ch] whitespace-pre-wrap text-secondary">{plain(card.notes)}</p>}
          <p className="mt-3 text-sm text-secondary print:hidden"><button onClick={onEdit} aria-label={`Edit ${plain(card.label)}`} className="lnk">Edit</button>{toAdd.length > 0 && <span className="ml-4">Not filled in: {toAdd.join(', ')}</span>}</p>
        </div>
      )}
    </div>
  )
}
