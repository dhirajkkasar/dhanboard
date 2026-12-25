'use client'
import { useMembers } from '@/context/MemberContext'
import { useQuery } from '@/hooks/useQuery'

/**
 * Data that follows the member selector; waits until the members are known. See useQuery for `key`. Until the answer for a
 * new selection arrives there is no data, so one person's figures never stand under another's name.
 */
export function useMemberQuery<T>(load: (memberIds: number[]) => Promise<T>, initial: T, key = '') {
  const { selectedMemberIds, loading } = useMembers()
  const who = selectedMemberIds.join(',')
  const query = useQuery<{ who: string; result: T }>(
    () => load(selectedMemberIds).then((result) => ({ who, result })), { who, result: initial }, `${who}|${key}`, !loading)
  const mine = query.data.who === who
  return { data: mine ? query.data.result : initial, loading: query.loading || !mine, error: query.error, reload: query.reload }
}
