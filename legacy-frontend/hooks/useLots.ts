'use client'
import { api } from '@/lib/api'
import { LotsResponse } from '@/types'
import { useQuery } from '@/hooks/useQuery'

export function useLots(assetId: number, openPage = 1, matchedPage = 1, pageSize = 25) {
  return useQuery<LotsResponse | null>(
    () => api.returns.lots(assetId, openPage, matchedPage, pageSize), null, `${assetId}|${openPage}|${matchedPage}|${pageSize}`)
}
