import { Outlet } from '@tanstack/react-router'
import { Header } from '@/components/layout/Header'
import { DemoBar } from '@/components/domain/DemoBar'
import { HistoryNotice } from '@/components/domain/HistoryNotice'
import { useMembers } from '@/state/members'
import { useLiveUpdates } from '@/state/live'
import { WorkProvider } from '@/state/work'

/** Every screen: the header, a warning when the members cannot be loaded, the page. */
export function Layout() {
  const { error, loading, reload } = useMembers()
  useLiveUpdates()
  return (
    <WorkProvider>
      <DemoBar />
      <Header />
      {error && !loading && (
        <div className="wrap pt-4">
          <div role="alert" className="flex items-center justify-between gap-3 rounded-xl border border-loss/30 bg-loss-subtle/40 px-4 py-3 text-sm">
            <p className="text-loss">Couldn&apos;t load members: {error.message}</p>
            <button onClick={reload}
              className="shrink-0 rounded-lg border border-loss/40 px-3 py-1 text-xs font-medium text-loss hover:bg-loss/10 transition-colors">
              Retry
            </button>
          </div>
        </div>
      )}
      <HistoryNotice />
      <main className="pb-24 min-[821px]:pb-16"><Outlet /></main>
    </WorkProvider>
  )
}
