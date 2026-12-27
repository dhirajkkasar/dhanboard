import type { AnchorHTMLAttributes, MouseEvent } from 'react'
import { useRouter } from '@tanstack/react-router'
import { isAppPath } from '@/lib/nav'

/**
 * A link inside the app, given as an address with its query (`/holdings?type=MF`) or a
 * `#part` of this page. A plain click moves within the app; a click with a modifier key, or
 * the middle button, opens a tab as any link does.
 */
export function Link({ href, onClick, ...rest }: AnchorHTMLAttributes<HTMLAnchorElement> & { href: string }) {
  const router = useRouter()
  // Only this app's own pages: anything else becomes a link to the top of the page.
  const to = href.startsWith('#') || isAppPath(href) ? href : '#'
  function go(e: MouseEvent<HTMLAnchorElement>) {
    onClick?.(e)
    if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return
    if ((rest.target && rest.target !== '_self') || rest.download !== undefined || to.startsWith('#')) return
    e.preventDefault()
    void router.navigate({ href: to })
  }
  return <a href={to} onClick={go} {...rest} />
}
