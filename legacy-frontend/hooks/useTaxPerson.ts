'use client'
import { usePathname, useSearchParams } from 'next/navigation'
import { useMembers } from '@/context/MemberContext'
import { positiveInt } from '@/lib/params'

/** The one person the tax pages are about. Kept in the address, so the tabs, a reload and links agree on it. */
export function useTaxPerson() {
  const { members } = useMembers()
  const params = useSearchParams()
  const pathname = usePathname()
  const asked = positiveInt(params.get('member'))
  const person = members.find((m) => m.id === asked) ?? members[0] ?? null
  const setPerson = (id: number) => {
    const next = new URLSearchParams(params)
    next.set('member', String(id))
    window.history.replaceState(null, '', `${pathname}?${next}`)
  }
  return { members, person, setPerson }
}
