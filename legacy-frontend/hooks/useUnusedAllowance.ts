'use client'
import { api } from '@/lib/api'
import { useMemberQuery } from '@/hooks/useMemberQuery'

export interface UnusedAllowance { memberId: number; amount: number }

/** Members who could still book tax-free long-term gains this year, and have holdings to do it with. */
export function useUnusedAllowance() {
  return useMemberQuery<UnusedAllowance[]>(async (memberIds) => {
    const all = await Promise.all(memberIds.map(async (memberId) => {
      const { profit } = await api.tax.harvestOpportunities(memberId)
      return { memberId, amount: profit.opportunities.length ? profit.exemption_remaining : 0 }
    }))
    return all.filter((a) => a.amount > 0)
  }, [])
}
