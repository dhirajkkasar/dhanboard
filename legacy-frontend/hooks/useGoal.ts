'use client'
import { useEffect, useState } from 'react'
import { api } from '@/lib/api'
import { Goal, GoalProjection } from '@/types'
import { useQuery } from '@/hooks/useQuery'

export const useGoal = (id: number | null) => useQuery<Goal | null>(() => api.goals.get(id!), null, String(id), id !== null)

/** Where a goal ends up with other numbers, asked shortly after the typing stops. Null until then or when they make no sense. */
export function useTriedProjection(goalId: number, monthly: string, returnPct: string, isSaved: boolean) {
  const [result, setResult] = useState<{ key: string; projection: GoalProjection } | null>(null)
  const m = Number(monthly), r = Number(returnPct)
  const valid = monthly !== '' && returnPct !== '' && m >= 0 && r >= 0 && r <= 30
  const key = `${goalId}|${m}|${r}`
  useEffect(() => {
    if (!valid || isSaved) return
    let current = true
    const timer = setTimeout(() => {
      api.goals.tryProjection(goalId, m, r).then((projection) => { if (current) setResult({ key, projection }) }).catch(() => {})
    }, 250)
    return () => {
      current = false
      clearTimeout(timer)
    }
  }, [goalId, m, r, valid, isSaved, key])
  return { valid, projection: result?.key === key ? result.projection : null }
}
