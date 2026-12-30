import { useEffect, useState } from 'react'
import { flushSync } from 'react-dom'
import { useFamilyInfo, useLoans } from '@/hooks/data'
import { useMembers } from '@/state/members'
import { usePrefs as usePrivateMode } from '@/state/prefs'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { matchesSearch, startCard } from '@/lib/familyInfo'
import { CARD_KINDS, FAMILY_SECTIONS } from '@/lib/familyInfoLabels'
import { ErrorBanner } from '@/components/ui/ErrorBanner'
import { RowsSkeleton } from '@/components/ui/Skeleton'
import { FamilyInfoCard } from '@/components/domain/FamilyInfoCard'
import { CardDraft, FamilyInfoForm } from '@/components/domain/FamilyInfoForm'

const GAPS_SHOWN = 4
const anchor = (title: string) => title.toLowerCase().replace(/\W+/g, '-')

export default function FamilyInfoPage() {
  const { cards, gaps, loading, error, reload, save, remove } = useFamilyInfo()
  const { loans } = useLoans()
  const { members, selectedMemberIds } = useMembers()
  const { isPrivate } = usePrivateMode()
  const { hideAmounts } = usePrivateMoney()
  const [search, setSearch] = useState('')
  const [open, setOpen] = useState<number[]>([])
  const [printing, setPrinting] = useState(false)
  const [allGaps, setAllGaps] = useState(false)
  const [draft, setDraft] = useState<CardDraft | null>(null)

  const query = search.trim()
  const ownerOf = (id: number | null) => (id === null ? 'Shared' : members.find((m) => m.id === id)?.name ?? '')
  const isShown = (id: number | null) => id === null || selectedMemberIds.includes(id)
  const shown = cards.filter((c) => isShown(c.member_id) && (!query || matchesSearch(c, ownerOf(c.member_id), query, isPrivate)))
  const missing = query ? [] : gaps.filter((g) => isShown(g.member_id))
  const sections = FAMILY_SECTIONS.map((s) => ({ title: s.title, cards: s.categories.flatMap((category) => shown.filter((c) => c.category === category)) })).filter((s) => s.cards.length)
  const newOwner = selectedMemberIds.length === 1 ? selectedMemberIds[0] : null      // a new card starts with the one person looked at

  // Paper cannot be clicked open: every card opens, also when printing from the browser's own menu
  useEffect(() => {
    const before = () => flushSync(() => setPrinting(true))
    const after = () => setPrinting(false)
    window.addEventListener('beforeprint', before)
    window.addEventListener('afterprint', after)
    return () => {
      window.removeEventListener('beforeprint', before)
      window.removeEventListener('afterprint', after)
    }
  }, [])

  return (
    <div className="wrap pt-8">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div><h1>Family info</h1><p className="mt-1.5 text-secondary">What exists and where it is kept. No passwords.</p></div>
        <div className="flex gap-3 print:hidden">
          <button className="ctl" onClick={() => window.print()} title={isPrivate ? 'Amounts are hidden, so numbers are hidden on paper too' : 'Choose "Save as PDF" in the print window for a file'}>Print</button>
          <button className="ctl ctl-main" onClick={() => setDraft({ category: 'BANK', member_id: newOwner })}>Add a card</button>
        </div>
      </div>
      <input type="search" className="input my-6 max-w-sm print:hidden" value={search} onChange={(e) => setSearch(e.target.value)} placeholder="Search names and details" aria-label="Search family info" />
      {error && <ErrorBanner message={error} onRetry={reload} />}
      {loading ? <RowsSkeleton /> : error ? null : (
        <div className="grid gap-10 min-[821px]:grid-cols-[190px_minmax(0,1fr)] print:block">
          <nav aria-label="Sections" className="flex gap-1 self-start overflow-x-auto min-[821px]:sticky min-[821px]:top-24 min-[821px]:flex-col print:hidden">
            {sections.map((s) => <a key={s.title} href={`#${anchor(s.title)}`} className="whitespace-nowrap rounded-lg px-3 py-2 text-secondary hover:bg-soft hover:text-primary">{s.title}</a>)}
          </nav>
          <div className="min-w-0">
            {missing.length > 0 && (
              <section className="att mb-9 print:hidden">
                <h3 className="mb-2">No card mentions these yet</h3>
                {(allGaps ? missing : missing.slice(0, GAPS_SHOWN)).map((g) => (
                  <div className="att-row flex items-baseline justify-between gap-4" key={`${g.member_id}-${g.category}-${g.holding}`}>
                    <span><b className="font-medium">{hideAmounts(g.holding)}</b> <span className="ml-1 text-sm text-secondary">{[CARD_KINDS[g.category].label, members.length > 1 && ownerOf(g.member_id)].filter(Boolean).join(', ')}</span></span>
                    <button className="lnk shrink-0" aria-label={`Add card for ${hideAmounts(g.holding)}`} onClick={() => setDraft(startCard(g))}>Add card</button>
                  </div>
                ))}
                {missing.length > GAPS_SHOWN && <button className="lnk mt-2" aria-expanded={allGaps} onClick={() => setAllGaps(!allGaps)}>{allGaps ? 'Show fewer' : `Show all ${missing.length}`}</button>}
              </section>
            )}
            {sections.length === 0 && <p>{query ? 'Nothing matches. Hidden numbers are not searched.' : 'Nothing here yet. Choose Add a card to begin.'}</p>}
            {sections.map((s) => (
              <section key={s.title} id={anchor(s.title)} className="mb-9 scroll-mt-24">
                <h2 className="mb-2.5 break-after-avoid">{s.title}</h2>
                {s.cards.map((card) => (
                  <FamilyInfoCard key={card.id} card={card} loan={loans.find((l) => l.card_id === card.id)} owner={members.length > 1 ? ownerOf(card.member_id) : null}
                    open={printing || query !== '' || open.includes(card.id)}
                    onToggle={() => setOpen(open.includes(card.id) ? open.filter((id) => id !== card.id) : [...open, card.id])}
                    onEdit={() => setDraft({ card, category: card.category, member_id: card.member_id })} />
                ))}
              </section>
            ))}
          </div>
        </div>
      )}
      {draft && <FamilyInfoForm draft={draft} members={members} onSave={save} onDelete={remove} onClose={() => setDraft(null)} />}
    </div>
  )
}
