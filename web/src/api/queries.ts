// The calls the screens make, as TanStack Query options: one place for each key and path.
import { queryOptions } from '@tanstack/react-query'
import { call } from '@/api/client'
import type { InboxPage, Member, Meta, SetupState } from '@/api/types'

export const membersQuery = queryOptions({
  queryKey: ['members'] as const,
  queryFn: ({ signal }) => call<Member[]>('/members', { signal }),
  staleTime: 5 * 60_000,
})

export const metaQuery = queryOptions({
  queryKey: ['meta'] as const,
  queryFn: ({ signal }) => call<Meta>('/meta', { signal }),
  staleTime: Infinity,
})

export const setupQuery = queryOptions({
  queryKey: ['setup'] as const,
  queryFn: ({ signal }) => call<SetupState>('/setup', { signal }),
})

export const inboxQuery = (status?: string) =>
  queryOptions({
    queryKey: ['inbox', status ?? 'all'] as const,
    queryFn: ({ signal }) => call<InboxPage>('/inbox', { query: { status }, signal }),
  })
