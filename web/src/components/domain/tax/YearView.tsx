import { Fragment, useState } from 'react'
import { Link } from '@/components/ui/Link'
import { useTaxSummary, useTaxYears } from '@/hooks/data'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { TAX_ROW_LABELS, assetHref } from '@/lib/labels'
import { formatDate } from '@/lib/format'
import { currentFy } from '@/lib/fy'
import { IncomeSection } from '@/components/domain/tax/IncomeSection'
import { Payments } from '@/components/domain/tax/Payments'
import { ErrorBanner } from '@/components/ui/ErrorBanner'
import { RowsSkeleton } from '@/components/ui/Skeleton'
import type { TaxRow, TaxSummaryResponse } from '@/api/types'

const rate = (r: TaxRow) => (r.is_slab ? (r.rate_pct ? `Your slab, up to ${r.rate_pct}%` : 'Within the tax-free slab') : r.key === 'ltcg_112a' ? `${r.rate_pct}% above the tax-free part` : `${r.rate_pct}%`)

function Breakdown({ summary }: { summary: TaxSummaryResponse }) {
  const { formatINR, hideAmounts } = usePrivateMoney()
  const [open, setOpen] = useState<string[]>([])
  const { rows, rebate_inr, total_tax_inr } = summary.estimate
  if (rows.length === 0) return <p className="text-secondary">No gains, interest or dividends in {summary.fy}.</p>
  return (
    <table className="tbl">
      <thead><tr><th>Income</th><th className="only-wide">Amount</th><th className="only-wide">Taxable</th><th>Tax</th></tr></thead>
      <tbody>
        {rows.map((r) => {
          const shown = open.includes(r.key)
          return (
            <Fragment key={r.key}>
              <tr>
                <td>
                  <button className="flex items-baseline gap-2 text-left font-semibold" aria-expanded={shown}
                    onClick={() => setOpen(shown ? open.filter((k) => k !== r.key) : [...open, r.key])}><span className="chev" aria-hidden />{TAX_ROW_LABELS[r.key]}</button>
                  <small className="pl-[18px]">{rate(r)}{r.holdings.length > 0 && `. ${r.holdings.length} ${r.holdings.length === 1 ? 'holding' : 'holdings'}`}<span className="only-phone block">{formatINR(r.amount_inr)}, of which {formatINR(r.taxable_inr)} taxable</span></small>
                </td>
                <td className="only-wide">{formatINR(r.amount_inr)}</td><td className="only-wide">{formatINR(r.taxable_inr)}</td><td>{formatINR(r.tax_inr)}</td>
              </tr>
              {shown && r.holdings.map((h) => (
                <tr key={h.asset_id} className="text-secondary">
                  <td className="pl-9!"><Link href={assetHref(h.asset_id)} className="hover:text-accent">{hideAmounts(h.asset_name)}</Link><span className="only-phone block">{formatINR(h.amount_inr)}</span></td>
                  <td className="only-wide">{formatINR(h.amount_inr)}</td><td className="only-wide" /><td />
                </tr>
              ))}
            </Fragment>
          )
        })}
        {Math.abs(rebate_inr) >= 1 && <tr><td>{rebate_inr > 0 ? 'Rebate for a low total income' : 'Rebate the salary loses, because the total is higher'}</td><td className="only-wide" /><td className="only-wide" /><td>{formatINR(-rebate_inr)}</td></tr>}
      </tbody>
      <tfoot><tr><td>Estimated tax, with surcharge and cess</td><td className="only-wide" /><td className="only-wide" /><td>{formatINR(total_tax_inr)}</td></tr></tfoot>
    </table>
  )
}

export function YearView({ memberId, isHuf }: { memberId: number; isHuf: boolean }) {
  const running = currentFy()
  const { data: years } = useTaxYears()
  const [fy, setFy] = useState(running)
  const { data, loading, error, reload } = useTaxSummary(fy, memberId)
  const { formatINR } = usePrivateMoney()
  const summary = data?.fy === fy ? data : null
  const e = summary?.estimate
  const part = (label: string, value: number) => <div><p className="text-sm text-secondary">{label}</p><p className="text-lg font-semibold">{formatINR(value)}</p></div>
  const sign = (s: string) => <span className="self-end text-lg text-secondary">{s}</span>

  return (
    <>
      <div className="flex flex-wrap items-start justify-between gap-4">
        <p className="text-secondary">{fy === running ? (e && e.still_to_pay_inr < 0 ? 'Paid more than is due' : 'Still to pay') : 'Estimated tax'}, {fy}</p>
        <label className="ctl"><span className="text-secondary">Year</span>
          <select className="bg-card" value={fy} onChange={(ev) => setFy(ev.target.value)}>
            {[...new Set([running, ...years.filter((y) => y <= running)])].sort().reverse().map((y) => <option key={y}>{y}</option>)}
          </select>
        </label>
      </div>
      {error && <ErrorBanner message={error} onRetry={reload} />}
      {!summary || !e ? loading && <RowsSkeleton /> : (
        <div className={loading ? 'opacity-60' : ''}>
          <p className="font-serif text-[clamp(38px,6vw,56px)] leading-none">{formatINR(fy === running ? Math.abs(e.still_to_pay_inr) : e.total_tax_inr)}</p>
          {fy === running ? (
            <>
              <p className="mt-3">{e.still_to_pay_inr < 0 ? 'You get the difference back by filing a return.'
                : !e.advance_tax_applies ? 'No advance tax: it starts when ₹10,000 or more is due for the year.'
                : e.next_advance_tax_date ? <>The next advance-tax date is <b>{formatDate(e.next_advance_tax_date)}</b>.</> : 'All advance-tax dates of this year have passed.'}</p>
              <div className="mt-6 flex flex-wrap gap-x-5 gap-y-3 border-y border-border py-5">
                {part('Estimated tax', e.total_tax_inr)}{sign('−')}{part('Already paid', e.paid_inr)}{sign('=')}
                {part(e.still_to_pay_inr < 0 ? 'Paid too much' : 'Still to pay', Math.abs(e.still_to_pay_inr))}
              </div>
            </>
          ) : <p className="mt-3">This year has ended. <Link href={`/itr?member=${memberId}`} className="lnk">File a return</Link> works out the exact tax.{e.paid_inr > 0 && <> Of this estimate, {formatINR(e.paid_inr)} is paid.</>}</p>}
          <p className="mt-4 max-w-[78ch] text-sm text-secondary">
            On gains, interest, dividends and other income {fy === running ? 'so far this year. Deposit interest is counted up to 31 March' : 'of that year'}.
          </p>
          <section className="mt-10"><h2 className="mb-4">What is taxed</h2><Breakdown summary={summary} /></section>
          <IncomeSection key={`income-${fy}`} summary={summary} memberId={memberId} isHuf={isHuf} onChange={reload} />
          <Payments fy={fy} memberId={memberId} payments={e.payments} total={e.paid_inr} onChange={reload} />
        </div>
      )}
    </>
  )
}
