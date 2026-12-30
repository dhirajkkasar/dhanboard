// Screens load again when the server says their data changed, in this tab or another.
import { useEffect } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { listen } from '@/api/events'
import { CHANGED } from '@/api/client'
import { areasOfChange, staleAfter } from '@/api/keys'

export function useLiveUpdates() {
  const client = useQueryClient()
  useEffect(() => {
    const stop = new AbortController()
    const changed = (e: Event) => {
      for (const area of areasOfChange(String((e as CustomEvent<string>).detail)))
        for (const key of staleAfter(area)) void client.invalidateQueries({ queryKey: [key] })
    }
    window.addEventListener(CHANGED, changed, { signal: stop.signal })
    let opened = 0
    let line: AbortController | null = null
    // Only while the page is in view: a browser opens six connections to one site at most, and
    // a page in the background, or left but kept for the Back button, would go on holding one.
    const follow = () => {
      if (document.visibilityState === 'hidden') {
        line?.abort()
        line = null
        return
      }
      if (line) return
      line = new AbortController()
      void listen(
        ({ area }) => {
          for (const key of staleAfter(area)) void client.invalidateQueries({ queryKey: [key] })
        },
        // Opened again after a break: whatever changed meanwhile was missed.
        () => {
          if (opened++ > 0) void client.invalidateQueries()
        },
        line.signal,
      )
    }
    follow()
    document.addEventListener('visibilitychange', follow, { signal: stop.signal })
    return () => {
      stop.abort()
      line?.abort()
    }
  }, [client])
}
