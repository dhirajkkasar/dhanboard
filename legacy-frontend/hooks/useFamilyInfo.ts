'use client'
import { useCallback, useEffect, useState } from 'react'
import { api } from '@/lib/api'
import { FamilyCard, FamilyCardInput, MissingFamilyCard } from '@/types'

/** The family's cards and the holdings none of them mention, reloaded after each change. */
export function useFamilyInfo() {
  const [cards, setCards] = useState<FamilyCard[]>([])
  const [gaps, setGaps] = useState<MissingFamilyCard[]>([])
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState<string | null>(null)

  const reload = useCallback(async () => {
    try {
      const [list, missing] = await Promise.all([api.importantData.list(), api.importantData.gaps()])
      setCards(list)
      setGaps(missing)
      setError(null)
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setLoading(false)
    }
  }, [])

  useEffect(() => {
    reload()
  }, [reload])

  const save = useCallback(async (input: FamilyCardInput, id?: number) => {
    if (id === undefined) await api.importantData.create(input)
    else await api.importantData.update(id, input)
    await reload()
  }, [reload])

  const remove = useCallback(async (id: number) => {
    await api.importantData.delete(id)
    await reload()
  }, [reload])

  return { cards, gaps, loading, error, reload, save, remove }
}
