import { useState, type ReactNode } from 'react'
import { send } from '@/api/client'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'

/** The file's name from the server's Content-Disposition, kept to plain characters. */
export function fileName(disposition: string | null, fallback: string): string {
  const coded = disposition && /filename\*=(?:UTF-8'')?"?([^";]+)"?/i.exec(disposition)
  const plain = disposition && /filename="?([^";]+)"?/i.exec(disposition)
  let name = fallback
  if (coded) {
    try {
      name = decodeURIComponent(coded[1])
    } catch {
      name = coded[1]
    }
  } else if (plain) {
    name = plain[1]
  }
  const safe = name.replace(/[^\w.() -]/g, '_').slice(0, 120)
  return safe || fallback
}

/**
 * A file from the API, fetched with the token in a header (a plain link could not send it),
 * then saved by the browser.
 */
export function Download({ path, fallback, className, children }: { path: string; fallback: string; className?: string; children: ReactNode }) {
  const [busy, setBusy] = useState(false)
  const [problem, setProblem] = useState<string | null>(null)
  const { hideAmounts } = usePrivateMoney()
  async function save() {
    setBusy(true)
    setProblem(null)
    try {
      const res = await send(path)
      const url = URL.createObjectURL(await res.blob())
      const a = document.createElement('a')
      a.href = url
      a.download = fileName(res.headers.get('Content-Disposition'), fallback)
      document.body.append(a)
      a.click()
      a.remove()
      setTimeout(() => URL.revokeObjectURL(url), 10_000)
    } catch (e) {
      setProblem((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return (
    <>
      <button type="button" className={className} disabled={busy} onClick={save}>{children}</button>
      {problem && <span role="alert" className="ml-3 text-loss">{hideAmounts(problem)}</span>}
    </>
  )
}
