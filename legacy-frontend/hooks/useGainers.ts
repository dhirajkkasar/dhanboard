'use client'
import { api } from '@/lib/api'
import { GainersResponse } from '@/types'
import { useMemberQuery } from '@/hooks/useMemberQuery'

export function useGainers(n = 5) {
  return useMemberQuery<GainersResponse | null>((memberIds) => api.returns.gainers(n, memberIds), null, String(n))
}
