// Long work the person started (a mailbox check, a price update): shown over the page so
// that nothing is clicked by mistake, or in the header once they choose to carry on.
import { createContext, use, useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'

export interface Work {
  /** What is being done, such as "Checking the mailbox". */
  title: string
  /** What it does and how long it may take. */
  hint: string
}

interface Running extends Work { startedAt: number; hidden: boolean }

interface WorkState {
  running: Running | null
  /** Runs one thing at a time and answers what it answers. */
  run: <T>(work: Work, doIt: () => Promise<T>) => Promise<T>
}

export const UPDATING_PRICES: Work = {
  title: 'Updating the prices',
  hint: 'The latest price of everything you hold is fetched. It can take a few minutes.',
}

const WorkContext = createContext<WorkState>({ running: null, run: (_, doIt) => doIt() })

export const useWork = () => use(WorkContext)

export function WorkProvider({ children }: { children: ReactNode }) {
  const [running, setRunning] = useState<Running | null>(null)
  const run = useCallback(async <T,>(work: Work, doIt: () => Promise<T>) => {
    setRunning({ ...work, startedAt: Date.now(), hidden: false })
    try {
      return await doIt()
    } finally {
      setRunning(null)
    }
  }, [])
  const state = useMemo(() => ({ running, run }), [running, run])
  const covered = running !== null && !running.hidden
  return (
    <WorkContext value={state}>
      {/* Neither the mouse nor the keyboard reaches the page behind. */}
      <div inert={covered}>{children}</div>
      {covered && <Overlay work={running} onHide={() => setRunning((r) => r && { ...r, hidden: true })} />}
    </WorkContext>
  )
}

export function Spinner({ className = 'size-4' }: { className?: string }) {
  return <span aria-hidden className={`inline-block shrink-0 animate-spin rounded-full border-2 border-current border-t-transparent motion-reduce:animate-pulse ${className}`} />
}

function Overlay({ work, onHide }: { work: Running; onHide: () => void }) {
  const [now, setNow] = useState(work.startedAt)
  const button = useRef<HTMLButtonElement>(null)
  useEffect(() => {
    const before = document.activeElement
    button.current?.focus()
    const timer = setInterval(() => setNow(Date.now()), 1000)
    return () => {
      clearInterval(timer)
      // Back to what was clicked, once the page can be reached again.
      setTimeout(() => before instanceof HTMLElement && before.isConnected && before.focus())
    }
  }, [])
  const seconds = Math.max(0, Math.floor((now - work.startedAt) / 1000))
  return (
    <div className="fixed inset-0 z-[60] grid place-items-center bg-black/40 p-5">
      <div role="dialog" aria-modal="true" aria-labelledby="work-title" aria-describedby="work-hint" className="w-full max-w-sm rounded-xl border border-border bg-card p-6 shadow-lg">
        <div className="flex items-center gap-3">
          <Spinner className="size-6" />
          <h2 id="work-title" className="text-xl">{work.title}…</h2>
        </div>
        <p id="work-hint" className="mt-3 text-secondary">{work.hint}</p>
        <p className="mt-3 text-sm text-secondary" role="timer" aria-live="off">{Math.floor(seconds / 60)}:{String(seconds % 60).padStart(2, '0')} so far</p>
        <button ref={button} type="button" className="ctl mt-5" onClick={onHide}>Continue in background</button>
      </div>
    </div>
  )
}
