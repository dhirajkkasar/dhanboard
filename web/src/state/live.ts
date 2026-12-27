// Screens load again when the server says their data changed, in this tab or another.
import { useEffect } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { listen } from '@/api/events'
import { staleAfter } from '@/api/keys'

export function useLiveUpdates() {
  const client = useQueryClient()
  useEffect(() => {
    const stop = new AbortController()
    let opened = 0
    void listen(
      ({ area }) => {
        for (const key of staleAfter(area)) void client.invalidateQueries({ queryKey: [key] })
      },
      // Opened again after a break: whatever changed meanwhile was missed.
      () => {
        if (opened++ > 0) void client.invalidateQueries()
      },
      stop.signal,
    )
    return () => stop.abort()
  }, [client])
}
