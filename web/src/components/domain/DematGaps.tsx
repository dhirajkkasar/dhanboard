// Shares the demat account has and Dhanboard does not, from each person's latest demat statement.
import { useMembers } from '@/state/members'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { formatDate } from '@/lib/format'
import type { InboxFile } from '@/api/types'

const IN_DEMAT = / in the demat account/

/** What the demat statement and Dhanboard differ on. */
export const dematNotes = (f: InboxFile) => (f.kind === 'cdsl' ? f.reasons.filter((r) => IN_DEMAT.test(r)) : [])

/** Each person's latest demat statement that was read, if it differs. */
export function dematGaps(files: readonly InboxFile[]): InboxFile[] {
  const latest = new Map<number | null, InboxFile>()
  for (const f of files) {
    if (f.kind !== 'cdsl' || (f.status !== 'saved' && f.status !== 'matched')) continue
    const last = latest.get(f.member_id)
    if (!last || (f.received_at ?? '') > (last.received_at ?? '')) latest.set(f.member_id, f)
  }
  return [...latest.values()].filter((f) => dematNotes(f).length > 0)
}

export function DematGaps({ files }: { files: readonly InboxFile[] }) {
  const { members } = useMembers()
  const { hideAmounts } = usePrivateMoney()
  const gaps = dematGaps(files)
  if (gaps.length === 0) return null
  return (
    <section className="mt-8 max-w-3xl rounded-xl border border-warn/40 bg-card px-5 py-4" aria-labelledby="demat-gaps">
      <h2 id="demat-gaps" className="mb-1">Your demat account does not match</h2>
      <p className="text-secondary">These shares differ from what is here, so your net worth and gains may be wrong. Usually an older tradebook is missing.</p>
      {gaps.map((f) => {
        const notes = dematNotes(f)
        const whose = members.find((m) => m.id === f.member_id)?.name
        return (
          <details key={f.id} className="mt-3">
            <summary className="cursor-pointer font-medium">
              {notes.length} {notes.length === 1 ? 'difference' : 'differences'}{whose && ` for ${hideAmounts(whose)}`}, in the statement received {formatDate(f.received_at ?? '')}
            </summary>
            <ul className="mt-2 list-disc space-y-1 pl-5 text-sm text-secondary">{notes.map((r) => <li key={r}>{hideAmounts(r)}</li>)}</ul>
          </details>
        )
      })}
      <p className="mt-3 text-sm text-secondary">Compared when the statement was read. The next demat statement compares again.</p>
    </section>
  )
}
