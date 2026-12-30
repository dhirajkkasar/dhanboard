// A browser opens only six connections to one site, so a page nobody sees must hold none.
import { afterEach, expect, it, vi } from 'vitest'
import { renderHook } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { useLiveUpdates } from '@/state/live'

afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

it('listens only while the page is in view, and loads again on the way back', async () => {
  const lines: AbortSignal[] = []
  vi.stubGlobal('fetch', vi.fn(async (_url: string, init: RequestInit) => {
    lines.push(init.signal!)
    return new Response(new ReadableStream(), { status: 200 })
  }))
  let state: DocumentVisibilityState = 'visible'
  vi.spyOn(document, 'visibilityState', 'get').mockImplementation(() => state)
  const turn = (to: DocumentVisibilityState) => {
    state = to
    document.dispatchEvent(new Event('visibilitychange'))
  }
  const client = new QueryClient()
  const again = vi.spyOn(client, 'invalidateQueries')
  const wrapper = ({ children }: { children: ReactNode }) => <QueryClientProvider client={client}>{children}</QueryClientProvider>
  const { unmount } = renderHook(() => useLiveUpdates(), { wrapper })
  await vi.waitFor(() => expect(lines).toHaveLength(1))

  turn('hidden')
  expect(lines[0].aborted).toBe(true)
  expect(again).not.toHaveBeenCalled()

  turn('visible')
  turn('visible')
  await vi.waitFor(() => expect(again).toHaveBeenCalledOnce())
  expect(lines).toHaveLength(2)

  unmount()
  expect(lines[1].aborted).toBe(true)
  turn('visible')
  expect(lines).toHaveLength(2)
})
