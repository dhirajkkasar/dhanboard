'use client'
import { api } from '@/lib/api'
import { PaginatedTransactions } from '@/types'
import { useQuery } from '@/hooks/useQuery'

export function useTransactions(assetId: number, page: number, pageSize = 25) {
  return useQuery<PaginatedTransactions | null>(() => api.transactions.list(assetId, page, pageSize), null, `${assetId}|${page}|${pageSize}`)
}
