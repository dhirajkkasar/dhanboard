import { Link } from '@/components/ui/Link'

export interface SubTab { label: string; href: string; active: boolean }

export function SubTabs({ tabs }: { tabs: SubTab[] }) {
  return (
    <nav className="subtabs mb-8 mt-6 print:hidden" aria-label="Section">
      {tabs.map((t) => <Link key={t.href} href={t.href} aria-current={t.active ? 'page' : undefined}>{t.label}</Link>)}
    </nav>
  )
}
