'use client'
import { api } from '@/lib/api'
import { HarvestResponse, TaxSummaryResponse } from '@/types'
import { useQuery } from '@/hooks/useQuery'

export const useTaxYears = () => useQuery<string[]>(() => api.tax.fiscalYears().then((r) => r.fiscal_years), [])

export const useTaxSummary = (fy: string, memberId: number) =>
  useQuery<TaxSummaryResponse | null>(() => api.tax.summary(fy, memberId), null, `${fy}|${memberId}`)

export const useHarvest = (memberId: number) =>
  useQuery<HarvestResponse | null>(() => api.tax.harvestOpportunities(memberId), null, String(memberId))
