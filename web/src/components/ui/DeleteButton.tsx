import { useState } from 'react'

/** Asks once more, in place, before it deletes. */
export function DeleteButton({ what, label = 'Delete', warning, onDelete }: { what: string; label?: string; warning?: string; onDelete: () => Promise<unknown> }) {
  const [asking, setAsking] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  async function remove() {
    setBusy(true)
    setError(null)
    try {
      await onDelete()
    } catch (e) {
      setError((e as Error).message)
      setBusy(false)
    }
  }

  if (!asking) return <button type="button" className="lnk" aria-label={label === 'Delete' ? `Delete ${what}` : undefined} onClick={() => setAsking(true)}>{label}</button>
  return (
    <span role="group" aria-label={`Delete ${what}?`} className="inline-flex flex-wrap items-center gap-x-3 gap-y-1 whitespace-normal text-left">
      <span>{warning ?? 'Delete it?'}</span>
      <button type="button" className="lnk text-loss!" disabled={busy} onClick={() => void remove()}>Yes, delete</button>
      <button type="button" className="lnk" disabled={busy} onClick={() => setAsking(false)}>Keep it</button>
      {error && <span role="alert" className="text-loss">{error}</span>}
    </span>
  )
}
