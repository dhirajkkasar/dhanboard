// The emails the last check did not use. Those that read like a statement are shown at once,
// with how to get them read; the rest are folded away.
import { Link } from '@/components/ui/Link'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { formatDateTime } from '@/lib/format'
import type { CheckResult, IgnoredEmail } from '@/api/types'

const UNKNOWN = 'sender is not on the list'
const REASONS: Record<string, string> = {
  [UNKNOWN]: 'from senders Dhanboard does not read',
  'the sender\'s signature could not be verified': 'whose sender could not be confirmed as real',
  'no PDF or CSV attached': 'with no PDF or CSV attached',
}
const words = (reason: string) => REASONS[reason] ?? reason

function Emails({ label, emails }: { label: string; emails: IgnoredEmail[] }) {
  const { hideAmounts } = usePrivateMoney()
  return (
    <ul aria-label={label} className="mt-3 max-h-96 overflow-y-auto">
      {emails.map((e, i) => (
        <li key={i} className="border-t border-border py-2 break-words">
          <p>{hideAmounts(e.subject) || 'No subject'}</p>
          <p className="text-sm text-secondary">{e.sender || e.domain || 'Sender not readable'}{e.received_at && `, ${formatDateTime(e.received_at)}`}; {words(e.reason)}</p>
        </li>
      ))}
    </ul>
  )
}

export function IgnoredEmails({ result }: { result: CheckResult }) {
  const emails = result.ignored_emails ?? []
  if (emails.length === 0) return null
  const likely = emails.filter((e) => e.likely_statement), others = emails.filter((e) => !e.likely_statement)
  return (
    <div className="mt-3 max-w-3xl rounded-xl border border-border bg-card px-4 py-3">
      {likely.length > 0 && (
        <section aria-label="Emails that look like statements" className="mb-3">
          <p className="font-medium text-warn">{likely.length === 1 ? '1 ignored email looks' : `${likely.length} ignored emails look`} like a statement</p>
          <p className="mt-1 text-sm text-secondary">
            {likely.some((e) => e.reason === UNKNOWN) && <>If you know the sender, save the address for its owner in <Link href="/imports/mailbox" className="lnk">email settings</Link>, then check again. </>}
            Or <Link href="/setup" className="lnk">add the file yourself</Link>.
          </p>
          <Emails label="Looks like a statement" emails={likely} />
        </section>
      )}
      <details>
        <summary className="cursor-pointer">Why {result.ignored === 1 ? '1 email was' : `${result.ignored} emails were`} ignored</summary>
        <ul className="mt-3 list-disc pl-5">{(result.ignored_by ?? []).map((b) => <li key={b.reason}>{b.count} {words(b.reason)}</li>)}</ul>
        <p className="mt-3 text-sm text-secondary">This list is not kept.{emails.length < result.ignored && ` Only ${emails.length} are listed.`}</p>
        {others.length > 0 && <Emails label="Other ignored emails" emails={others} />}
      </details>
    </div>
  )
}
