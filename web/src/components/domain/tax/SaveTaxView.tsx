import { currentFy } from '@/lib/fy'
import { ReactNode } from 'react'
import { Link } from '@/components/ui/Link'
import { useHarvest } from '@/hooks/data'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { assetHref } from '@/lib/labels'
import { formatDate, formatUnits } from '@/lib/format'
import { fyEnd } from '@/lib/fy'
import { ErrorBanner } from '@/components/ui/ErrorBanner'
import { RowsSkeleton } from '@/components/ui/Skeleton'

function Name({ id, name, units, children }: { id: number; name: string; units: number; children?: ReactNode }) {
  const { hideAmounts } = usePrivateMoney()
  return <td><Link href={assetHref(id)} className="font-medium hover:text-accent">{hideAmounts(name)}</Link><small>Sell {formatUnits(units)} units{children}</small></td>
}

export function SaveTaxView({ memberId }: { memberId: number }) {
  const { data, loading, error, reload, message, answered } = useHarvest(memberId)
  const { formatINR, signed, hideAmounts } = usePrivateMoney()
  if (error) return <ErrorBanner message={error} onRetry={reload} />
  if (!data) {
    if (loading || !answered) return <RowsSkeleton />
    // The server worked out no chances for this year: say why, rather than show nothing.
    return <p className="text-secondary">{message ? hideAmounts(message) : `There is nothing to sell for ${currentFy()} yet. Look again once the new year's figures are in.`}</p>
  }
  const { profit, opportunities: losses } = data
  return (
    <div className={loading ? 'opacity-60' : ''}>
      <p className="max-w-[72ch] text-secondary">Sales that can lower tax, this year or later. To count for {data.fy} they have to be made by {formatDate(fyEnd(data.fy))}.</p>
      <section className="mt-8">
        <h2>Gains you can take tax-free</h2>
        <p className="mb-4 mt-2">
          {profit.exemption_remaining > 0
            ? <><b>{formatINR(profit.exemption_remaining)}</b> of the {formatINR(profit.exemption_limit)} yearly allowance is unused. {profit.opportunities.length ? 'Each line below is a choice on its own.' : 'No holding has a long-term gain to use it on.'}</>
            : `The ${formatINR(profit.exemption_limit)} yearly allowance is already used up.`}
        </p>
        {profit.opportunities.length > 0 && (
          <table className="tbl">
            <thead><tr><th>Holding</th><th>Sale value</th><th>Tax-free gain</th></tr></thead>
            <tbody>
              {profit.opportunities.map((o) => (
                <tr key={o.asset_id}><Name id={o.asset_id} name={o.asset_name} units={o.units_to_sell} /><td>{formatINR(o.sale_value)}</td><td className="text-gain">{signed(o.gain)}</td></tr>
              ))}
            </tbody>
          </table>
        )}
      </section>
      <section className="mt-12">
        <h2 className="mb-4">Losses you can use</h2>
        {losses.length === 0 ? <p className="text-secondary">No holding has a loss that can be used right now.</p> : (
          <table className="tbl">
            <thead><tr><th>Holding</th><th className="only-wide">Sale value</th><th>Loss</th><th>Tax saved</th></tr></thead>
            <tbody>
              {losses.map((o) => (
                <tr key={o.asset_id}>
                  <Name id={o.asset_id} name={o.asset_name} units={o.units_to_sell} />
                  <td className="only-wide">{formatINR(o.sale_value)}</td><td className="text-loss">{signed(-Math.abs(o.unrealised_loss))}</td><td>{o.tax_saved >= 1 ? formatINR(o.tax_saved) : <span className="text-secondary">Nothing this year<small>Carries forward for 8 years</small></span>}</td>
                </tr>
              ))}
            </tbody>
            <tfoot><tr><td>All of them together</td><td className="only-wide" /><td className="text-loss">{signed(-Math.abs(data.loss_totals.loss))}</td><td>{formatINR(data.loss_totals.tax_saved)}</td></tr></tfoot>
          </table>
        )}
      </section>
      <p className="mt-8 max-w-[72ch] text-sm text-secondary">
        Check exit loads before selling. Units bought back start a new holding period. When you combine lines, keep the tax-free gains within the allowance together.
      </p>
    </div>
  )
}
