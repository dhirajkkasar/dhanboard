// Whose holdings the screens show. The choice is kept in this browser; an ID that is no
// longer a member is dropped, and an empty choice means everyone.
import { createContext, useCallback, useContext, useMemo, useState, type ReactNode } from 'react'
import { useQuery } from '@tanstack/react-query'
import { membersQuery } from '@/api/queries'
import type { Member } from '@/api/types'

const STORAGE_KEY = 'selectedMemberIds'

function stored(): number[] | null {
  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (!raw) return null
    const ids = JSON.parse(raw) as unknown
    return Array.isArray(ids) && ids.every((id) => Number.isSafeInteger(id)) ? (ids as number[]) : null
  } catch {
    return null
  }
}

/** The stored choice, kept to members that exist; everyone when nothing of it is left. */
export function selection(members: readonly Member[], chosen: readonly number[] | null): number[] {
  const valid = (chosen ?? []).filter((id) => members.some((m) => m.id === id))
  return valid.length > 0 ? [...new Set(valid)] : members.map((m) => m.id)
}

interface Members {
  members: Member[]
  selectedMemberIds: number[]
  setSelectedMemberIds: (ids: number[]) => void
  loading: boolean
  error: Error | null
  reload: () => void
}

const MembersContext = createContext<Members | null>(null)

export function MembersProvider({ children }: { children: ReactNode }) {
  const query = useQuery(membersQuery)
  const [chosen, setChosen] = useState<number[] | null>(stored)
  const members = useMemo(() => query.data ?? [], [query.data])
  const selectedMemberIds = useMemo(() => selection(members, chosen), [members, chosen])

  const setSelectedMemberIds = useCallback((ids: number[]) => {
    setChosen(ids)
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify(ids))
    } catch {
      // Storage turned off: the choice lasts for this visit only.
    }
  }, [])

  const { refetch } = query
  const value = useMemo<Members>(() => ({
    members,
    selectedMemberIds,
    setSelectedMemberIds,
    loading: query.isPending,
    error: query.error,
    reload: () => void refetch(),
  }), [members, selectedMemberIds, setSelectedMemberIds, query.isPending, query.error, refetch])
  return <MembersContext.Provider value={value}>{children}</MembersContext.Provider>
}

export function useMembers(): Members {
  const m = useContext(MembersContext)
  if (!m) throw new Error('useMembers needs MembersProvider')
  return m
}
