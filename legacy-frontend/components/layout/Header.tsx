'use client'
import Link from 'next/link'
import { usePathname } from 'next/navigation'
import { NAV_TABS, NO_MEMBER_FILTER, NavTab } from '@/constants'
import MemberSelector from '@/components/ui/MemberSelector'
import { StatusButton } from '@/components/layout/StatusButton'
import { usePrivateMode } from '@/context/PrivateModeContext'
import { useDarkMode } from '@/context/DarkModeContext'

const within = (path: string, page: string) => path === page || path.startsWith(`${page}/`)
const isCurrent = (path: string, tab: NavTab) => path === tab.href || tab.pages.some((p) => within(path, p))

const icon = { width: 18, height: 18, viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor', strokeWidth: 2 }

export function Header() {
  const path = usePathname()
  const { isPrivate, toggle: togglePrivate } = usePrivateMode()
  const { isDark, toggle: toggleDark } = useDarkMode()
  return (
    <>
      <header className="sticky top-0 z-40 border-b border-border bg-card print:hidden">
        <div className="wrap flex h-14 items-center gap-2 md:h-16 md:gap-3">
          <Link href="/" className="mr-auto font-serif text-[22px] md:mr-4">Portfolio</Link>
          <nav aria-label="Main" className="mr-auto hidden h-full gap-1 min-[821px]:flex">
            {NAV_TABS.map((t) => (
              <Link key={t.href} href={t.href} aria-current={isCurrent(path, t) ? 'page' : undefined}
                className="flex items-center border-b-2 border-transparent px-3 text-secondary hover:text-primary aria-[current]:border-gold aria-[current]:font-semibold aria-[current]:text-primary">
                {t.label}
              </Link>
            ))}
          </nav>
          {!NO_MEMBER_FILTER.some((p) => within(path, p)) && <MemberSelector />}
          <StatusButton />
          <button className="ctl w-10 px-0!" onClick={togglePrivate} aria-pressed={isPrivate} aria-label="Hide amounts">
            <svg {...icon} aria-hidden>
              <path d="M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12z" /><circle cx="12" cy="12" r="3" />
              {isPrivate && <path d="M3 3l18 18" />}
            </svg>
          </button>
          <button className="ctl w-10 px-0!" onClick={toggleDark} aria-pressed={isDark} aria-label="Dark colours">
            <svg {...icon} aria-hidden><path d="M21 13A9 9 0 1 1 11 3a7 7 0 0 0 10 10z" /></svg>
          </button>
        </div>
      </header>
      <nav aria-label="Main" className="fixed inset-x-0 bottom-0 z-40 flex h-14 border-t border-border bg-card min-[821px]:hidden print:hidden">
        {NAV_TABS.map((t) => (
          <Link key={t.href} href={t.href} aria-current={isCurrent(path, t) ? 'page' : undefined}
            className="flex flex-1 items-center justify-center border-t-2 border-transparent text-sm text-secondary aria-[current]:border-gold aria-[current]:font-semibold aria-[current]:text-primary">
            {t.label}
          </Link>
        ))}
      </nav>
    </>
  )
}
