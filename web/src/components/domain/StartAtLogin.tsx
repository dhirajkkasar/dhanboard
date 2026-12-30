import { useState } from 'react'
import { api } from '@/api/endpoints'
import type { AtLogin } from '@/api/types'
import { useApi } from '@/hooks/useApi'

/** The switch for starting at each login, or why there is none here. */
export function StartAtLogin() {
  const { data, reload } = useApi<AtLogin | null>(['start-at-login'], (signal) => api.login.status(signal), null)
  const [wanted, setWanted] = useState<boolean | null>(null)
  const [said, setSaid] = useState<string | null>(null)
  const [problem, setProblem] = useState<string | null>(null)
  if (!data) return null

  async function change(on: boolean) {
    setWanted(on)
    setSaid(null)
    setProblem(null)
    try {
      await api.login.set(on)
      setSaid(on ? 'Dhanboard starts by itself from your next login.' : 'Dhanboard no longer starts by itself.')
    } catch (e) {
      setProblem((e as Error).message)
    } finally {
      reload()
      setWanted(null)
    }
  }

  return (
    <div className="mt-3 max-w-2xl">
      {data.available && (
        <label className="flex w-fit cursor-pointer items-center gap-2.5 text-primary">
          <input type="checkbox" className="accent-primary" checked={wanted ?? data.on} disabled={wanted !== null} onChange={(e) => void change(e.target.checked)} />
          Start Dhanboard when I log in to this computer
        </label>
      )}
      {data.available && <p className="mt-1 text-sm">Prices, statements and backups then stay up to date with no window open.</p>}
      {data.note && <p className="mt-1 text-sm">{data.note}</p>}
      {said && <p role="status" className="mt-1 text-sm">{said}</p>}
      {problem && <p role="alert" className="mt-1 text-sm text-loss">{problem}</p>}
    </div>
  )
}
