'use client'
import { Member } from '@/constants'
import { Segmented } from '@/components/ui/Segmented'
import { SubTabs } from '@/components/ui/SubTabs'
import { RowsSkeleton } from '@/components/ui/Skeleton'
import { useMembers } from '@/context/MemberContext'

interface Props {
  tab: 'year' | 'save' | 'return'
  members: Member[]
  person: Member | null
  onPerson: (id: number) => void
}

/** Nobody to show tax for: still loading, or nobody was added. A failed load has its own message at the top. */
export function NoPerson() {
  const { loading, error } = useMembers()
  return loading ? <RowsSkeleton /> : error ? null : <p>Nobody is added yet. Tax is worked out per person.</p>
}

/** Heading, person and tabs of the three tax pages. Tax is per person, so there is no "everyone". */
export function TaxHeader({ tab, members, person, onPerson }: Props) {
  const who = person ? `member=${person.id}` : ''
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-4">
        <h1>Tax</h1>
        {members.length > 1 && <Segmented label="Whose tax" options={members.map((m) => ({ value: m.id, label: m.name }))} value={person?.id ?? null} onChange={onPerson} />}
      </div>
      <SubTabs tabs={[
        { label: 'This year', href: `/tax?${who}`, active: tab === 'year' },
        { label: 'Save tax', href: `/tax?tab=save&${who}`, active: tab === 'save' },
        { label: 'File a return', href: `/itr?${who}`, active: tab === 'return' },
      ]} />
    </>
  )
}
