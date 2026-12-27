import { usePrivateMoney } from '@/hooks/usePrivateMoney'

export function ErrorBanner({ message, onRetry }: { message: string; onRetry?: () => void }) {
  const { hideAmounts } = usePrivateMoney()
  return (
    <div role="alert" className="flex items-center justify-between gap-4 rounded-xl border border-loss/30 bg-loss-subtle px-4 py-3">
      <p className="text-loss">{hideAmounts(message)}</p>
      <button onClick={onRetry ?? (() => window.location.reload())} className="ctl shrink-0">Try again</button>
    </div>
  )
}
