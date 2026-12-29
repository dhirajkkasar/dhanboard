// Statements by email, suggested on the Imports page and never required: files can always be
// imported by hand. The suggestion is hidden for good in this browser once dismissed; the reason
// it cannot be set up here (which may pass, such as a locked secret store) only until the page is left.
import { useId, useState } from 'react'
import type { InboxPage } from '@/api/types'
import { Command } from '@/components/ui/Command'
import { Link } from '@/components/ui/Link'

const DISMISSED_KEY = 'mailboxNoteDismissed'

const dismissed = (): boolean => {
  try {
    return localStorage.getItem(DISMISSED_KEY) === 'true'
  } catch {
    return false
  }
}

/** Whether a mailbox is set: an address and its app password saved. */
export function mailboxSet(settings: InboxPage['settings']): boolean {
  return !!settings && typeof settings.address === 'string' && settings.address !== '' && settings.app_password_set === true
}

export function MailboxNote({ settings, settingsMessage }: { settings: InboxPage['settings']; settingsMessage: string | null }) {
  const [hidden, setHidden] = useState(dismissed)
  const [hiddenReason, setHiddenReason] = useState(false)
  const heading = useId()
  if (mailboxSet(settings) || (settings ? hidden : hiddenReason)) return null
  // Without a place for passwords on this machine, the mailbox cannot be set up: say why.
  if (!settings && !settingsMessage) return null
  const dismiss = () => {
    if (!settings) {
      setHiddenReason(true)
      return
    }
    try {
      localStorage.setItem(DISMISSED_KEY, 'true')
    } catch {
      // Storage turned off: hidden for this visit only.
    }
    setHidden(true)
  }
  return (
    <section aria-labelledby={heading} className="mt-6 flex items-start justify-between gap-4 rounded-xl border border-border bg-card px-4 py-3">
      <div className="min-w-0">
        <h2 id={heading} className="text-lg">{settings ? 'Set up statements by email' : 'Statements by email'}</h2>
        {settings ? (
          <>
            <p className="mt-1 text-secondary">
              Dhanboard can read your statements from a Gmail mailbox each month, so you need not import them yourself.{' '}
              <Link href="/imports/mailbox" className="lnk">Set it up</Link>, or run this in a terminal in the Dhanboard folder:
            </p>
            <Command>dhan inbox setup</Command>
            <p className="mt-2 text-sm text-secondary">
              Importing files by hand works without it. Once it is set up, the statements it reads come by email only.
            </p>
          </>
        ) : <p className="mt-1 text-secondary">{settingsMessage}</p>}
      </div>
      <button type="button" className="lnk shrink-0" aria-label="Dismiss statements by email" onClick={dismiss}>Dismiss</button>
    </section>
  )
}
