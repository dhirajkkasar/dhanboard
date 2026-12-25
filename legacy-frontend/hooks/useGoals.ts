'use client'
import { api } from '@/lib/api'
import { Goal } from '@/types'
import { useQuery } from '@/hooks/useQuery'

/** Goals count everyone's holdings, whoever is selected. */
export function useGoals() {
  const { data, loading, error, reload } = useQuery<Goal[]>(api.goals.list, [])
  return { goals: data, loading, error, reload }
}
