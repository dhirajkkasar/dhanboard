// The data each screen reads, with the old app's hook names, so screens moved over read alike.
import { api } from '@/api/endpoints'
import type { AssetType, PortfolioSnapshot } from '@/api/types'
import { currentFy } from '@/lib/fy'
import { useApi, useMemberApi, useMemberApiKeeping } from '@/hooks/useApi'

/** Every holding of the chosen members, open and closed, with the totals by type, class and owner. */
export const useHoldings = (types?: readonly AssetType[]) =>
  useMemberApiKeeping(['holdings', types?.join(',') ?? ''], (ids, signal) => api.portfolio.holdings(types, ids, signal), null)

/** Holdings of the whole household, whoever is chosen: goals count them all. */
export function useHouseholdHoldings() {
  const { data, loading, error, reload } = useApi(['holdings', '', 'household'], (signal) => api.portfolio.holdings(undefined, undefined, signal), null)
  return { holdings: data?.holdings ?? [], loading, error, reload }
}

/** The overview's figures: totals, breakdown, allocation, the best and worst `n`. */
export const usePortfolio = (n = 3) =>
  useMemberApi(['portfolio', n], (ids, signal) => api.portfolio.page(ids, n, signal), null)

export function useAllocation() {
  const p = usePortfolio()
  return { ...p, data: p.data?.allocation ?? null }
}

export function useGainers() {
  const p = usePortfolio()
  return { ...p, data: p.data?.gainers ?? null }
}

export const useSnapshots = (from?: string, to?: string) =>
  useMemberApi<PortfolioSnapshot[]>(['snapshots', from ?? '', to ?? ''], (ids, signal) => api.snapshots.list(from, to, ids, signal), [])

/** Goals count everyone's holdings, whoever is chosen. */
export function useGoals() {
  const { data, loading, error, reload } = useApi(['goals'], (signal) => api.goals.list(signal), [])
  return { goals: data, loading, error, reload }
}

export interface UnusedAllowance { memberId: number; amount: number }

/** Members who could still book tax-free long-term gains this year, and have holdings to do it with. */
export const useUnusedAllowance = () =>
  useMemberApi<UnusedAllowance[]>(['tax', 'allowance', currentFy()], async (ids, signal) => {
    const all = await Promise.all(ids.map(async (memberId) => {
      // One member's tax page failing (a year without rules, say) leaves the others' items.
      const harvest = await api.tax.harvest(memberId, currentFy(), signal).catch(() => null)
      return { memberId, amount: harvest && harvest.profit.opportunities.length ? harvest.profit.exemption_remaining : 0 }
    }))
    return all.filter((a) => a.amount > 0)
  }, [])

/** How fresh the data is, and the statements that need someone. */
export function useStatus() {
  const { data, error } = useApi(['inbox', 'waiting'], (signal) => api.inbox.page('waiting', signal), null)
  const status = data ? { schedule: data.status, waiting: data.files, missing: data.missing } : null
  return { status, error }
}
