// Saving what nothing checks: the server answers the first try with the risk, and the second confirms it.
import { useState } from 'react'
import { ApiError } from '@/api/client'

export function useConfirmed() {
  const [risk, setRisk] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

  /** Whether it was saved. `confirm` is true once the risk was shown. */
  async function run(save: (confirm: boolean) => Promise<unknown>): Promise<boolean> {
    setBusy(true)
    setError(null)
    try {
      await save(risk !== null)
      setRisk(null)
      return true
    } catch (e) {
      if (e instanceof ApiError && e.code === 'CONFIRMATION_NEEDED') setRisk(e.message)
      else setError((e as Error).message)
      return false
    } finally {
      setBusy(false)
    }
  }
  /** What is typed changed, so the risk is to be accepted again. */
  const changed = () => setRisk(null)
  return { risk, error, busy, run, changed }
}
