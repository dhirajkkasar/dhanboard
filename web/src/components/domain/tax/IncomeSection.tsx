import { useState } from 'react'
import { Link } from '@/components/ui/Link'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { INCOME_KIND_LABELS } from '@/lib/labels'
import { IncomeForm } from '@/components/domain/tax/IncomeForm'
import type { IncomeLine, TaxSummaryResponse } from '@/api/types'

interface Props { summary: TaxSummaryResponse; memberId: number; isHuf: boolean; onChange: () => void }

/** What the total income is made of. It decides the slab, so a missing salary is said out loud. */
export function IncomeSection({ summary, memberId, isHuf, onChange }: Props) {
  const { formatINR } = usePrivateMoney()
  const [editing, setEditing] = useState(false)
  const { fy, other_income: other } = summary
  const known = other.lines.length > 0 || other.entered !== null
  const hasSalary = other.lines.some((l) => l.kind === 'SALARY' || l.kind === 'UNSPLIT')

  const origin = (l: IncomeLine) => [
    l.source === 'FORM16' ? `From the Form 16${l.fy === fy ? '' : ` of ${l.fy}`}` : l.fy === fy ? 'Your rough figure' : `Your figure for ${l.fy}`,
    l.taxable_inr !== l.amount_inr && `${formatINR(l.amount_inr)} before deductions`,
  ].filter(Boolean).join(', ')

  return (
    <section className="mt-12 max-w-[680px]">
      <div className="mb-3 flex items-baseline justify-between gap-4">
        <h2>Total income</h2>
        <button className="lnk" aria-expanded={editing} onClick={() => setEditing(!editing)}>{known ? 'Change' : 'Add other income'}</button>
      </div>
      {!known && (
        <p className="mb-4 text-secondary">
          Only the income from holdings is known. If there is {isHuf ? 'rent or other income' : 'a salary, rent or other income'}, add it: the tax shown is too low without it.
        </p>
      )}
      {editing && <div className="mb-6"><IncomeForm key={fy} fy={fy} memberId={memberId} isHuf={isHuf} income={other}
        onCancel={() => setEditing(false)} onSaved={() => { setEditing(false); onChange() }} /></div>}
      {other.lines.map((l) => (
        <div className="ln" key={l.kind}>
          <span>{INCOME_KIND_LABELS[l.kind]}<span className="block text-sm text-secondary">{origin(l)}</span></span><span>{formatINR(l.taxable_inr)}</span>
        </div>
      ))}
      <div className="ln"><span>Interest, dividends and gains<span className="block text-sm text-secondary">From the holdings in the tracker, after losses</span></span><span>{formatINR(summary.tracked_income_inr)}</span></div>
      <div className="ln ln-total"><span>Total</span><span>{formatINR(summary.total_income_inr)}</span></div>
      <p className="mt-4 text-sm text-secondary">
        {hasSalary && <>Tax on the salary itself is left out, because the employer deducts it. </>}
        {!isHuf && <>A Form 16 added under <Link href={`/itr?member=${memberId}`} className="lnk">File a return</Link> takes the place of a rough salary. </>}
        {!hasSalary && (isHuf
          ? 'Income from money or property a member gave to the HUF may be taxable for that member instead. Each is shown separately here; ask your CA.'
          : 'Income from money given by a spouse may be taxable for the spouse instead. Each person is shown separately here; ask your CA.')}
      </p>
    </section>
  )
}
