'use client'
import { api } from '@/lib/api'
import { PortfolioSnapshot } from '@/types'
import { useMemberQuery } from '@/hooks/useMemberQuery'

export function useSnapshots(from?: string, to?: string) {
  return useMemberQuery<PortfolioSnapshot[]>((memberIds) => api.snapshots.list(from, to, memberIds), [], `${from}|${to}`)
}
