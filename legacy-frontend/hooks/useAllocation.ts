'use client'
import { api } from '@/lib/api'
import { AllocationResponse } from '@/types'
import { useMemberQuery } from '@/hooks/useMemberQuery'

export function useAllocation() {
  return useMemberQuery<AllocationResponse | null>((memberIds) => api.returns.allocation(memberIds), null)
}
