'use client'
import { useCallback, useEffect, useState } from 'react'

/**
 * Data from the API. `key` stands for everything `load` depends on: when it changes, the data is loaded again and an
 * answer to the earlier key is dropped, however late it arrives. A failed load leaves no data behind, so figures of an
 * earlier selection are never shown under a new one. With `ready` false nothing is loaded yet.
 */
export function useQuery<T>(load: () => Promise<T>, initial: T, key = '', ready = true) {
  const [data, setData] = useState<T>(initial)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState<string | null>(null)
  const [version, setVersion] = useState(0)

  useEffect(() => {
    if (!ready) return
    let current = true
    setLoading(true)
    setError(null)
    load()
      .then((result) => { if (current) setData(result) })
      .catch((e: Error) => {
        if (!current) return
        setData(initial)
        setError(e.message)
      })
      .finally(() => { if (current) setLoading(false) })
    return () => { current = false }
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ready, key, version])

  const reload = useCallback(() => setVersion((v) => v + 1), [])
  return { data, loading, error, reload, setData }
}
