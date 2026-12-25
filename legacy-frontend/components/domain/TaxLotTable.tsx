'use client'
import { useState } from 'react'
import { useLots } from '@/hooks/useLots'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { formatDate, formatUnits } from '@/lib/formatters'
import { ErrorBanner } from '@/components/ui/ErrorBanner'
import { tone } from '@/components/ui/Figure'
import { Pagination } from '@/components/ui/Pagination'
import { RowsSkeleton } from '@/components/ui/Skeleton'

/** What is still held, purchase by purchase, and the purchases each sale used up. */
export function TaxLotTable({ assetId }: { assetId: number }) {
  const [openPage, setOpenPage] = useState(1)
  const [soldPage, setSoldPage] = useState(1)
  const { data, loading, error, reload } = useLots(assetId, openPage, soldPage)
  const { formatINR, formatINR2, signed } = usePrivateMoney()
  if (error) return <ErrorBanner message={error} onRetry={reload} />
  if (!data) return loading ? <RowsSkeleton /> : null
  const { open_lots: held, matched_sells: sold } = data
  if (held.total + sold.total === 0) return <p className="text-secondary">No purchases recorded.</p>
  return (
    <div className="space-y-10">
      {held.total > 0 && (
        <section>
          <h3 className="mb-3">Still held</h3>
          <table className="tbl">
            <thead>
              <tr><th>Bought</th><th className="only-wide">Units</th><th className="only-wide">Price paid</th><th>Cost</th><th className="only-wide">Value</th><th>Gain</th><th className="only-wide">Term</th></tr>
            </thead>
            <tbody>
              {held.items.map((l) => (
                <tr key={l.lot_id}>
                  <td>{formatDate(l.buy_date)}<small className="only-phone">{l.is_short_term ? 'Short-term' : 'Long-term'}</small></td>
                  <td className="only-wide">{formatUnits(l.units_remaining)}</td>
                  <td className="only-wide">{formatINR2(l.buy_price_per_unit)}</td>
                  <td>{formatINR(l.buy_amount_inr)}</td>
                  <td className="only-wide">{l.current_value == null ? '—' : formatINR(l.current_value)}</td>
                  <td className={tone(l.unrealised_gain)}>{l.unrealised_gain == null ? '—' : signed(l.unrealised_gain)}</td>
                  <td className="only-wide">{l.is_short_term ? 'Short-term' : 'Long-term'}<small>{l.holding_days} days</small></td>
                </tr>
              ))}
            </tbody>
          </table>
          <Pagination oldestFirst page={held.page} total={held.total} totalPages={held.total_pages} onPageChange={setOpenPage} />
        </section>
      )}
      {sold.total > 0 && (
        <section>
          <h3 className="mb-3">Sold</h3>
          <table className="tbl">
            <thead>
              <tr><th>Sold</th><th className="l">Bought</th><th className="only-wide">Units</th><th className="only-wide">Price paid</th><th className="only-wide">Sale price</th><th>Gain</th></tr>
            </thead>
            <tbody>
              {sold.items.map((s, i) => (
                <tr key={`${s.lot_id}-${s.sell_date}-${i}`}>
                  <td>{formatDate(s.sell_date)}</td>
                  <td className="l">{formatDate(s.buy_date)}</td>
                  <td className="only-wide">{formatUnits(s.units_sold)}</td>
                  <td className="only-wide">{formatINR2(s.buy_price_per_unit)}</td>
                  <td className="only-wide">{formatINR2(s.sell_price_per_unit)}</td>
                  <td className={tone(s.realised_gain_inr)}>{signed(s.realised_gain_inr)}</td>
                </tr>
              ))}
            </tbody>
          </table>
          <Pagination oldestFirst page={sold.page} total={sold.total} totalPages={sold.total_pages} onPageChange={setSoldPage} />
        </section>
      )}
    </div>
  )
}
