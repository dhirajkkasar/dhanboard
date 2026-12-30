import { Link } from '@/components/ui/Link'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { owedOn, paidOffMonth } from '@/lib/loans'
import type { Loan } from '@/api/types'

/** The open loans of the people chosen: what each owes today and when the EMI pays it off. */
export function LoansSection({ loans, ownerOf }: { loans: readonly Loan[]; ownerOf: (memberId: number | null | undefined) => string | null }) {
  const { formatINR, hideAmounts } = usePrivateMoney()
  if (loans.length === 0) return null
  return (
    <section className="mt-12" aria-labelledby="loans">
      <div className="mb-3 flex flex-wrap items-baseline justify-between gap-4">
        <h2 id="loans">Loans</h2>
        <span className="text-sm text-secondary">{formatINR(owedOn(loans))} owed, taken off net worth</span>
      </div>
      {loans.map((l) => {
        const owner = ownerOf(l.member_id)
        return (
          <div key={l.card_id} className="ln">
            <span><b className="font-medium">{hideAmounts(l.label)}</b>{owner && <span className="block text-sm text-secondary">{owner}</span>}</span>
            <span className="text-right">
              {l.owed !== null && l.owed !== undefined && <span className="block">{`${formatINR(l.owed)} owed${l.paid_off ? `, paid off in ${paidOffMonth(l.paid_off)}` : ''}`}</span>}
              {l.note && <span className="block text-sm text-secondary">{l.note}</span>}
            </span>
          </div>
        )
      })}
      <p className="mt-3 text-sm"><Link href="/personal-info#loans" className="lnk">Open the loans on the Family page</Link></p>
    </section>
  )
}
