// The emails the last check did not use, so that a statement it missed can be found.
import { Link } from '@/components/ui/Link'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { formatDateTime } from '@/lib/format'
import type { CheckResult } from '@/api/types'

const REASONS: Record<string, string> = {
  'sender is not on the list': 'from senders Dhanboard does not read',
  'the sender\'s signature could not be verified': 'whose sender could not be confirmed as real',
  'no PDF or CSV attached': 'with no PDF or CSV attached',
}
const words = (reason: string) => REASONS[reason] ?? reason

export function IgnoredEmails({ result }: { result: CheckResult }) {
  const { hideAmounts } = usePrivateMoney()
  const emails = result.ignored_emails ?? []
  if (emails.length === 0) return null
  const files = emails.filter((e) => e.may_have_file).length
  return (
    <details className="mt-3 max-w-3xl rounded-xl border border-border bg-card px-4 py-3">
      <summary className="cursor-pointer">
        Why {result.ignored === 1 ? '1 email was' : `${result.ignored} emails were`} ignored{files > 0 && <span className="text-warn">, {files} may have a file attached</span>}
      </summary>
      <ul className="mt-3 list-disc pl-5">{(result.ignored_by ?? []).map((b) => <li key={b.reason}>{b.count} {words(b.reason)}</li>)}</ul>
      <p className="mt-3 text-sm text-secondary">
        A statement among them? Forward it to the mailbox from an address you saved for its owner, or <Link href="/setup" className="lnk">add the file yourself</Link>.
        This list is not kept.
      </p>
      <ul aria-label="Ignored emails" className="mt-3 max-h-96 overflow-y-auto">
        {emails.map((e, i) => (
          <li key={i} className="border-t border-border py-2">
            <p className="break-words">{hideAmounts(e.subject) || 'No subject'}{e.may_have_file && <span className="ml-2 text-sm text-warn">may have a file</span>}</p>
            <p className="text-sm text-secondary">{e.domain || 'Sender not readable'}{e.received_at && `, ${formatDateTime(e.received_at)}`}; {words(e.reason)}</p>
          </li>
        ))}
      </ul>
      {emails.length < result.ignored && <p className="mt-2 text-sm text-secondary">Only the first {emails.length} are listed.</p>}
    </details>
  )
}
