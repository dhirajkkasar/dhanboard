// What the household ticked in the first-time setup, and what of it is not in yet.
import { useCallback, useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { api } from '@/api/endpoints'
import { setupQuery } from '@/api/queries'
import type { OwnedKind, SetupChange, SetupState } from '@/api/types'
import type { Member } from '@/api/types'

/** The kinds a past statement brings in, in the order asked. */
export const OWNED_KINDS: readonly [OwnedKind, string][] = [
  ['MF', 'Mutual funds'], ['STOCK_IN', 'Indian shares'], ['NPS', 'NPS'], ['EPF', 'EPF'], ['PPF', 'PPF'], ['FD', 'Fixed deposits'], ['STOCK_US', 'US shares'],
]
export const kindName = (kind: OwnedKind) => OWNED_KINDS.find(([k]) => k === kind)?.[1] ?? kind

export function useSetup() {
  const client = useQueryClient()
  const { data } = useQuery(setupQuery)
  const [problem, setProblem] = useState<string | null>(null)
  const change = useCallback(async (what: SetupChange) => {
    setProblem(null)
    try {
      client.setQueryData<SetupState>(setupQuery.queryKey, await api.setup.change(what))
      return true
    } catch (e) {
      setProblem((e as Error).message)
      return false
    }
  }, [client])
  return { setup: data, change, problem }
}

/** "mutual funds, NPS", with whose each is when there are several people. */
export function missingWords(setup: SetupState, members: readonly Member[]): string {
  return OWNED_KINDS.flatMap(([kind, label]) => {
    const whose = setup.missing.filter((m) => m.kind === kind).map((m) => members.find((p) => p.id === m.member_id)?.name).filter(Boolean)
    return whose.length ? [members.length > 1 ? `${label} (${whose.join(', ')})` : label] : []
  }).join(', ')
}
