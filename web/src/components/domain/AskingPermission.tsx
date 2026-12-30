import { useEffect, useState } from 'react'

const LONG = 4000

/**
 * While the mailbox's settings load: after a few seconds, that the computer may be waiting for the
 * person. A Mac asks again after each update, because the downloads are not signed.
 */
export function AskingPermission() {
  const [long, setLong] = useState(false)
  useEffect(() => {
    const timer = setTimeout(() => setLong(true), LONG)
    return () => clearTimeout(timer)
  }, [])
  if (!long) return null
  return (
    <p role="status" className="mb-6 max-w-2xl rounded-xl border border-warn/40 bg-gold-subtle px-4 py-3">
      This is taking longer than usual. Your computer may be asking whether Dhanboard may use the passwords it saved: look for
      that message, also behind other windows. On a Mac choose Always Allow; it asks again after each update of Dhanboard.
    </p>
  )
}
