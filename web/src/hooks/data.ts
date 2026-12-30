// The data each screen reads, with the old app's hook names, so screens moved over read alike.
import { api } from '@/api/endpoints'
import type { HarvestResponse, TaxSummaryResponse, FamilyCardInput, GoalProjection, AssetType, FDDetail, Goal, HoldingRow, LotsResponse, PaginatedTransactions, PortfolioSnapshot, ReturnResult, AssetPage, Retirement } from '@/api/types'
import { currentFy } from '@/lib/fy'
import { useCallback, useEffect, useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { useApi, useMemberApi, useMemberApiKeeping } from '@/hooks/useApi'
import { useMembers } from '@/state/members'
import { usePathname, useRouter, useSearchParams } from '@/lib/nav'
import { positiveInt } from '@/lib/params'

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

export interface AssetDetail {
  asset: AssetPage
  holding: HoldingRow | null      // the same row, and so the same figures, as on the Holdings page
  returns: ReturnResult | null    // units, prices and the pension share
  deposit: FDDetail | null
  /** Why `returns` is null, when it is. */
  returnsMessage: string | null
}

/** One holding: its record, its row of Holdings, its returns and deposit terms. */
export const useAssetDetail = (id: number | null) =>
  useApi<AssetDetail | null>(['assets', id], async (signal) => {
    const asset = await api.assets.get(id!, signal)
    const holdings = await api.portfolio.holdings([asset.asset_type], undefined, signal)
    return {
      asset,
      holding: holdings.holdings.find((h) => h.asset_id === asset.id) ?? null,
      returns: asset.returns,
      deposit: asset.deposit,
      returnsMessage: asset.returns_message,
    }
  }, null, id !== null)

export const useTransactions = (assetId: number, page: number, pageSize = 25) =>
  useApi<PaginatedTransactions | null>(['assets', assetId, 'transactions', page, pageSize],
    (signal) => api.assets.transactions(assetId, page, pageSize, signal), null)

export const useLots = (assetId: number, openPage = 1, matchedPage = 1, pageSize = 25) =>
  useApi<LotsResponse | null>(['assets', assetId, 'lots', openPage, matchedPage, pageSize],
    (signal) => api.assets.lots(assetId, openPage, matchedPage, pageSize, signal), null)

export const useGoal = (id: number | null) =>
  useApi<Goal | null>(['goals', id], (signal) => api.goals.get(id!, signal), null, id !== null)

/** Where a goal ends up with other numbers, asked shortly after the typing stops. Null until then or when they make no sense. */
export function useTriedProjection(goalId: number, monthly: string, returnPct: string, isSaved: boolean) {
  const [result, setResult] = useState<{ key: string; projection: GoalProjection } | null>(null)
  const m = Number(monthly), r = Number(returnPct)
  const valid = monthly !== '' && returnPct !== '' && m >= 0 && r >= 0 && r <= 30
  const key = `${goalId}|${m}|${r}`
  useEffect(() => {
    if (!valid || isSaved) return
    const stop = new AbortController()
    const timer = setTimeout(() => {
      api.goals.tryProjection(goalId, m, r, stop.signal).then((projection) => setResult({ key, projection })).catch(() => {})
    }, 250)
    return () => {
      stop.abort()
      clearTimeout(timer)
    }
  }, [goalId, m, r, valid, isSaved, key])
  return { valid, projection: result?.key === key ? result.projection : null }
}

/** The assumptions a retirement plan is asked with; one left out takes the default. */
export type RetirementAsked = Partial<Record<
  'age_now' | 'retire_at' | 'plan_to' | 'monthly_spending' | 'monthly_saving' | 'inflation_pct' | 'return_before_pct'
  | 'return_after_pct' | 'epf_pct' | 'ppf_pct' | 'nps_annuity_pct' | 'annuity_rate_pct', number>>

/** The retirement plan for `asked`, asked a moment after the typing stops; the last answer stays while the next comes. */
export function useRetirement(asked: RetirementAsked) {
  const key = JSON.stringify(asked)
  const [answer, setAnswer] = useState<{ data: Retirement | null; error: string | null }>({ data: null, error: null })
  const [attempt, setAttempt] = useState(0)
  useEffect(() => {
    const stop = new AbortController()
    const timer = setTimeout(() => {
      api.portfolio.retirement(JSON.parse(key) as RetirementAsked, stop.signal)
        .then((data) => setAnswer({ data, error: null }))
        .catch((e: unknown) => {
          if (!stop.signal.aborted) setAnswer((a) => ({ data: a.data, error: (e as Error).message }))
        })
    }, 250)
    return () => {
      stop.abort()
      clearTimeout(timer)
    }
  }, [key, attempt])
  return { ...answer, retry: () => setAttempt((n) => n + 1) }
}

/** The family's cards and the holdings none of them mention, loaded again after each change. */
export function useFamilyInfo() {
  const client = useQueryClient()
  const { data, loading, error, reload } = useApi(['family-info'], (signal) => api.familyInfo.list(signal), null)
  const refresh = useCallback(() => client.invalidateQueries({ queryKey: ['family-info'] }), [client])

  const save = useCallback(async (input: FamilyCardInput, id?: number) => {
    if (id === undefined) await api.familyInfo.create(input)
    else await api.familyInfo.update(id, input)
    await refresh()
  }, [refresh])

  const remove = useCallback(async (id: number) => {
    await api.familyInfo.delete(id)
    await refresh()
  }, [refresh])

  return { cards: data?.cards ?? [], gaps: data?.gaps ?? [], loading, error, reload, save, remove }
}

/** The Family page's open loans today, kept with its cards so that a change to one reloads both. */
export function useLoans() {
  const { data, error } = useApi(['family-info', 'loans'], (signal) => api.familyInfo.loans(signal), null)
  return { loans: data?.loans ?? [], error }
}

/** The years the tax rules cover. */
export function useTaxYears() {
  const { data, ...rest } = useApi(['meta'], (signal) => api.meta(signal), null)
  return { ...rest, data: data?.fiscal_years ?? [] }
}

/** One member's year of tax, read once for the year's figures and the chances to save. */
const useTaxPage = (memberId: number, fy: string) => useApi(['tax', memberId, fy], (signal) => api.tax.page(memberId, fy, signal), null)

export function useTaxSummary(fy: string, memberId: number) {
  const { data, ...rest } = useTaxPage(memberId, fy)
  return { ...rest, data: (data?.summary ?? null) as TaxSummaryResponse | null }
}

/** This year's chances to save tax; null outside the year under way. */
export function useHarvest(memberId: number) {
  const { data, ...rest } = useTaxPage(memberId, currentFy())
  return { ...rest, data: (data?.harvest ?? null) as HarvestResponse | null, message: data ? data.harvest_message : null, answered: data !== null }
}

/** The one person the tax pages are about. Kept in the address, so the tabs, a reload and links agree on it. */
export function useTaxPerson() {
  const { members } = useMembers()
  const params = useSearchParams()
  const pathname = usePathname()
  const router = useRouter()
  const asked = positiveInt(params.get('member'))
  const person = members.find((m) => m.id === asked) ?? members[0] ?? null
  const setPerson = (id: number) => {
    const next = new URLSearchParams(params)
    next.set('member', String(id))
    router.replace(`${pathname}?${next}`)
  }
  return { members, person, setPerson }
}

/** Everything the Imports page shows: the inbox's jobs, files and missing statements, and the imports made. */
export function useImports() {
  const inbox = useApi(['inbox', 'all'], (signal) => api.inbox.page(undefined, signal), null)
  const batches = useApi(['imports', 'batches'], (signal) => api.imports.batches(signal), [])
  const files = inbox.data?.files ?? []
  return {
    status: inbox.data?.status ?? null,
    /** The mailbox's settings (never a secret), or null with `settingsMessage` saying why. */
    settings: inbox.data?.settings ?? null,
    settingsMessage: inbox.data?.settings_message ?? null,
    waiting: files.filter((f) => f.status === 'waiting'),
    dismissed: files.filter((f) => f.status === 'dismissed'),
    recentFiles: files.filter((f) => f.status === 'saved' || f.status === 'matched'),
    missing: inbox.data?.missing ?? [],
    batches: batches.data,
    /** The imports could not be read: the page says so instead of "no imports yet". */
    batchesFailed: batches.error !== null,
    loading: inbox.loading || batches.loading,
    error: inbox.error ?? batches.error,
    reload: () => {
      inbox.reload()
      batches.reload()
    },
  }
}
