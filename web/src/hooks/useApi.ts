// Data from the API, as the screens use it: the answer (or a stand-in until it comes), whether
// it is loading, the error's words, and a way to load it again.
import { keepPreviousData, useQuery, type QueryKey } from '@tanstack/react-query'
import { useMembers } from '@/state/members'

export interface Loaded<T> {
  /** The answer; the stand-in while none has come, or when the last load failed. */
  data: T
  /** No answer yet for what is asked. */
  loading: boolean
  /** Loading again, with an answer on screen (after a change on the server, say). */
  refreshing: boolean
  error: string | null
  reload: () => void
}

/**
 * With `fresh`, nothing kept from an earlier visit is shown: the answer is read again each
 * time the screen opens (a form that copies it must start from what the server has now).
 */
export function useApi<T>(key: QueryKey, load: (signal: AbortSignal) => Promise<T>, initial: T, enabled = true, fresh = false): Loaded<T> {
  const q = useQuery({ queryKey: key, queryFn: ({ signal }) => load(signal), enabled, ...(fresh ? { staleTime: 0, gcTime: 0 } : {}) })
  const old = fresh && !q.isFetchedAfterMount
  return {
    // A failed load leaves no figures behind, as the old app had it.
    data: q.isError || old ? initial : q.data ?? initial,
    loading: q.isPending || old,
    refreshing: q.isFetching,
    error: q.error ? q.error.message : null,
    // A reload asked for while one is under way joins it rather than starting again.
    reload: () => void q.refetch({ cancelRefetch: false }),
  }
}

/**
 * Data that follows whose holdings are chosen; waits until the members are known. While the
 * answer for a new choice is on its way there is no data, so one person's figures never
 * stand under another's name.
 */
export function useMemberApi<T>(key: QueryKey, load: (memberIds: number[], signal: AbortSignal) => Promise<T>, initial: T): Loaded<T> {
  const { selectedMemberIds, loading } = useMembers()
  const q = useQuery({
    queryKey: [...key, selectedMemberIds],
    queryFn: ({ signal }) => load(selectedMemberIds, signal),
    enabled: !loading,
  })
  return {
    // A failed load leaves no figures behind, as the old app had it.
    data: q.isError ? initial : q.data ?? initial,
    loading: q.isPending,
    refreshing: q.isFetching,
    error: q.error ? q.error.message : null,
    reload: () => void q.refetch({ cancelRefetch: false }),
  }
}

/** The same, keeping the earlier answer on screen while a changed key loads (a type filter, say). */
export function useMemberApiKeeping<T>(key: QueryKey, load: (memberIds: number[], signal: AbortSignal) => Promise<T>, initial: T): Loaded<T> {
  const { selectedMemberIds, loading } = useMembers()
  const who = selectedMemberIds.join(',')
  const q = useQuery({
    queryKey: [...key, selectedMemberIds],
    queryFn: async ({ signal }) => ({ who, result: await load(selectedMemberIds, signal) }),
    enabled: !loading,
    placeholderData: keepPreviousData,
  })
  // An earlier answer is kept only while it is for the same people.
  const mine = q.data?.who === who
  return {
    data: mine && !q.isError ? q.data!.result : initial,
    loading: q.isPending || q.isPlaceholderData,
    refreshing: q.isFetching,
    error: q.error ? q.error.message : null,
    reload: () => void q.refetch({ cancelRefetch: false }),
  }
}
