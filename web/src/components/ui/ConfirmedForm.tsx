import type { FormEvent, ReactNode } from 'react'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import type { useConfirmed } from '@/hooks/useConfirmed'

/** A form for what nothing checks: shows the risk after the first try, then "Save anyway". */
export function ConfirmedForm({ label, saving, save, onSave, onCancel, children }: {
  label?: string; saving: ReturnType<typeof useConfirmed>; save: string; onSave: () => void; onCancel: () => void; children: ReactNode
}) {
  const { hideAmounts } = usePrivateMoney()
  const { risk, error, busy, changed } = saving
  return (
    <form aria-label={label} onChange={changed} className="mt-6 max-w-xl rounded-xl border border-border bg-card p-5"
      onSubmit={(e: FormEvent) => { e.preventDefault(); onSave() }}>
      {label && <h3 className="mb-4">{label}</h3>}
      <div className="grid gap-4 sm:grid-cols-2">{children}</div>
      {risk && <p role="alert" className="mt-4 text-warn">{hideAmounts(risk)}</p>}
      {error && <p role="alert" className="mt-4 text-loss">{hideAmounts(error)}</p>}
      <div className="mt-5 flex gap-3">
        <button className="ctl ctl-main" disabled={busy}>{risk ? 'Save anyway' : save}</button>
        <button type="button" className="ctl" onClick={onCancel}>Cancel</button>
      </div>
    </form>
  )
}
