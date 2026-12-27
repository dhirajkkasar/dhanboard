// The address as the screens read it: its path, its query, and moving to another.
import { useMemo } from 'react'
import { useRouter as useTanstackRouter, useRouterState } from '@tanstack/react-router'

/** An address of this app: a path from its root, never `//elsewhere` or `/\\elsewhere`. */
export const isAppPath = (href: string): boolean => /^\/(?![/\\])/.test(href)

const inApp = (href: string): string => (isAppPath(href) ? href : '/')

export function usePathname(): string {
  return useRouterState({ select: (s) => s.location.pathname })
}

/** The query as written in the address (`?type=MF&id=3`). */
export function useSearchParams(): URLSearchParams {
  const search = useRouterState({ select: (s) => s.location.searchStr })
  return useMemo(() => new URLSearchParams(search), [search])
}

export function useRouter() {
  const router = useTanstackRouter()
  return useMemo(() => ({
    push: (href: string) => void router.navigate({ href: inApp(href) }),
    // Changing a filter keeps the page where it is.
    replace: (href: string) => void router.navigate({ href: inApp(href), replace: true, resetScroll: false }),
  }), [router])
}
