import { Suspense, useState } from 'react'
import { Link } from '@/components/ui/Link'
import { useRouter, useSearchParams } from '@/lib/nav'
import { api } from '@/api/endpoints'
import { useAssetDetail, type AssetDetail } from '@/hooks/data'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { useMembers } from '@/state/members'
import { ASSET_TYPE_LABELS, holdingTypeOf, holdingsHref } from '@/lib/labels'
import { formatDate, formatMFCategory, formatPoints, formatUnits, formatXIRR } from '@/lib/format'
import { holdingWarning } from '@/lib/holdings'
import { positiveInt } from '@/lib/params'
import { isTyped } from '@/lib/typed'
import { DeleteButton } from '@/components/ui/DeleteButton'
import { ErrorBanner } from '@/components/ui/ErrorBanner'
import { Figure, tone } from '@/components/ui/Figure'
import { RowsSkeleton } from '@/components/ui/Skeleton'
import { PensionNote } from '@/components/domain/PensionNote'
import { HoldingIndexComparison } from '@/components/domain/IndexComparison'
import { TaxLotTable } from '@/components/domain/TaxLotTable'
import { TransactionsTable } from '@/components/domain/TransactionsTable'
import { TypedEntryForm } from '@/components/domain/TypedEntryForm'
import { ValuationForm } from '@/components/domain/ValuationForm'
import type { FDDetail, Transaction } from '@/api/types'

const HAS_LOTS = new Set(['STOCK_IN', 'STOCK_US', 'MF', 'GOLD', 'SGB', 'RSU', 'NPS'])

function DepositTerm({ deposit, maturityAmount }: { deposit: FDDetail; maturityAmount: number | null }) {
  const { formatINR, hideAmounts } = usePrivateMoney()
  const [now] = useState(() => Date.now())
  const start = Date.parse(deposit.start_date), end = Date.parse(deposit.maturity_date)
  const done = Math.min(100, Math.max(0, ((now - start) / Math.max(1, end - start)) * 100))
  return (
    <div className="mt-8 max-w-xl">
      <span className="bar"><i style={{ width: `${done}%` }} /></span>
      <p className="mt-1.5 flex justify-between text-sm text-secondary">
        <span>Opened {formatDate(deposit.start_date)}</span>
        <span>{deposit.is_matured ? 'Matured' : 'Matures'} {formatDate(deposit.maturity_date)}</span>
      </p>
      <p className="mt-3">
        {hideAmounts(deposit.bank)}, {deposit.interest_rate_pct}% a year.
        {deposit.fd_type === 'RD' && ` ${formatINR(deposit.principal_amount)} a month.`}
        {maturityAmount != null && ` ${deposit.is_matured ? 'Paid' : 'Pays'} ${formatINR(maturityAmount)} at maturity.`}
      </p>
    </div>
  )
}

function Equation({ detail }: { detail: AssetDetail }) {
  const { formatINR, signed } = usePrivateMoney()
  const h = detail.holding
  if (!h || h.put_in === null || h.cashed_out === null || h.alltime_pnl === null || (h.is_active && h.current_value === null)) return null
  const part = (label: string, value: string, color = '') => (
    <div><p className="text-sm text-secondary">{label}</p><p className={`text-lg font-semibold ${color}`}>{value}</p></div>
  )
  const sign = (s: string) => <span className="self-end text-lg text-secondary">{s}</span>
  return (
    <div className="mt-8 flex flex-wrap gap-x-5 gap-y-3 border-y border-border py-5">
      {part('Cashed out', formatINR(h.cashed_out))}{sign('+')}
      {part('Worth today', formatINR(h.current_value ?? 0))}{sign('−')}
      {part('Put in', formatINR(h.put_in))}{sign('=')}
      {part('All-time P&L', signed(h.alltime_pnl), tone(h.alltime_pnl))}
    </div>
  )
}

function AssetDetailContent() {
  const id = positiveInt(useSearchParams().get('id'))
  // A new holding starts afresh: no form or tab carried over from the last one.
  return <AssetDetailOf key={id ?? 'none'} id={id} />
}

function AssetDetailOf({ id }: { id: number | null }) {
  const { data, loading, error, reload } = useAssetDetail(id)
  const { members } = useMembers()
  const { formatINR, formatINR2, signed, hideAmounts } = usePrivateMoney()
  const [tab, setTab] = useState<'transactions' | 'lots'>('transactions')
  const router = useRouter()
  const [form, setForm] = useState<'value' | 'buy' | 'sell' | Transaction | null>(null)
  const [changes, setChanges] = useState(0)

  if (id === null) return <p>This link has no holding in it. <Link href="/holdings" className="lnk">Open Holdings</Link></p>
  if (error) return <ErrorBanner message={error} onRetry={reload} />
  if (!data) return loading ? <RowsSkeleton rows={6} /> : null

  const { asset, holding: h, returns, deposit } = data
  const type = holdingTypeOf(asset.asset_type)
  const owner = members.find((m) => m.id === asset.member_id)?.name
  const warning = h && holdingWarning(h)
  const hasLots = HAS_LOTS.has(asset.asset_type)
  const units = asset.is_active ? returns?.total_units : null
  const typed = isTyped(asset)
  const saved = () => { setForm(null); setChanges(changes + 1); reload() }

  return (
    <>
      <Link href={holdingsHref(asset.asset_type)} className="lnk">← {type.label}</Link>
      <h1 className="mt-4 max-w-[30ch] text-[26px]! min-[821px]:text-[34px]!">{hideAmounts(asset.name)}</h1>
      <p className="mt-2 text-secondary">
        {ASSET_TYPE_LABELS[asset.asset_type]}{owner && `, owned by ${owner}`}
        {asset.scheme_category && `, ${formatMFCategory(asset.scheme_category)}`}
        {!asset.is_active && <span className="ml-3 rounded-full border border-border px-2.5 py-0.5 text-sm">Closed{h?.closed_on ? ` ${formatDate(h.closed_on)}` : ''}</span>}
      </p>
      {asset.goals.length > 0 && (
        <p className="mt-1 text-secondary">
          Counts towards {asset.goals.map((g, i) => <span key={g.id}>{i > 0 && ', '}<Link href={`/goals/detail?id=${g.id}`} className="lnk">{hideAmounts(g.name)}</Link></span>)}
        </p>
      )}
      {warning && <p className="mt-2 font-medium text-warn">{hideAmounts(warning)}</p>}
      {!returns && data.returnsMessage && <p className="mt-2 text-secondary">{hideAmounts(data.returnsMessage)}</p>}

      {asset.is_active ? (
        <>
          <p className="mt-6 font-serif text-[clamp(38px,6vw,56px)] leading-none">{h?.current_value == null ? '—' : formatINR(h.current_value)}</p>
          <div className="mt-5 flex flex-wrap items-end gap-x-10 gap-y-4">
            <Figure label="Invested">{h?.invested == null ? '—' : formatINR(h.invested)}</Figure>
            <Figure label="Gain now" tone={tone(h?.current_pnl)}>
              {h?.current_pnl == null ? '—' : signed(h.current_pnl)}
              {h?.current_pnl != null && !!h.invested && <span className="ml-2 text-sm">{formatPoints((h.current_pnl / h.invested) * 100, true)}</span>}
            </Figure>
            <Figure label="XIRR" tip="The yearly rate that fits the dates and amounts of all payments">{formatXIRR(h?.xirr)}</Figure>
            {units != null && (
              <Figure label="Units">
                {formatUnits(units)}
                {returns?.current_price != null && <span className="ml-2 text-sm font-normal text-secondary">at {formatINR2(returns.current_price)}, cost {returns.avg_price == null ? '—' : formatINR2(returns.avg_price)}</span>}
              </Figure>
            )}
            {asset.asset_type === 'REAL_ESTATE' && (
              <Figure label={h?.valued_on ? `Last valued ${formatDate(h.valued_on)}` : 'Not valued yet'}>
                <button className="ctl text-base font-normal" aria-expanded={form === 'value'} onClick={() => setForm(form === 'value' ? null : 'value')}>Update value</button>
              </Figure>
            )}
          </div>
          {form === 'value' && <ValuationForm assetId={asset.id} onCancel={() => setForm(null)} onSaved={saved} />}
        </>
      ) : (
        <>
          <p className="mt-6 text-secondary">All-time P&amp;L</p>
          <p className={`font-serif text-[clamp(38px,6vw,56px)] leading-none ${tone(h?.alltime_pnl)}`}>{h?.alltime_pnl == null ? '—' : signed(h.alltime_pnl)}</p>
          <p className="mt-2 text-secondary">{h?.alltime_pnl == null ? 'The payments needed for a result are not recorded.' : `XIRR ${formatXIRR(h.xirr)}`}</p>
        </>
      )}

      <Equation detail={data} />
      {deposit && <DepositTerm deposit={deposit} maturityAmount={returns?.maturity_amount ?? deposit.maturity_amount} />}
      <PensionNote amount={returns?.pension_contributed} />
      <HoldingIndexComparison assetId={asset.id} />

      {typed && asset.is_active && (
        <div className="mt-8 flex flex-wrap gap-2">
          <button type="button" className="ctl" aria-expanded={form === 'buy'} onClick={() => setForm('buy')}>{asset.asset_type === 'GOLD' ? 'Bought more' : 'Spent more on it'}</button>
          <button type="button" className="ctl" aria-expanded={form === 'sell'} onClick={() => setForm('sell')}>Sold it</button>
        </div>
      )}
      {typed && form !== null && form !== 'value' && (
        <TypedEntryForm key={typeof form === 'string' ? form : form.id} asset={asset} sale={form === 'sell'} entry={typeof form === 'string' ? undefined : form}
          held={asset.is_active ? returns?.total_units : 0} onSaved={saved} onCancel={() => setForm(null)} />
      )}

      <div className="subtabs mb-6 mt-10" role="tablist">
        <button role="tab" aria-selected={tab === 'transactions'} onClick={() => setTab('transactions')}>Transactions</button>
        {hasLots && <button role="tab" aria-selected={tab === 'lots'} onClick={() => setTab('lots')}>Tax lots</button>}
      </div>
      {tab === 'lots' && hasLots
        ? <TaxLotTable key={asset.id} assetId={asset.id} />
        : <TransactionsTable key={`${asset.id}-${changes}`} assetId={asset.id} showNotes={asset.asset_type === 'EPF'}
          onEdit={typed ? setForm : undefined} onDelete={typed ? (t) => api.assets.deleteEntry(asset.id, t.id).then(saved) : undefined} />}
      {asset.asset_type === 'REAL_ESTATE' && asset.valuations.length > 0 && (
        <section className="mt-10 max-w-xl" aria-labelledby="values">
          <h2 id="values" className="mb-3">Values you gave</h2>
          <ul>
            {[...asset.valuations].sort((a, b) => b.date.localeCompare(a.date)).map((v) => (
              <li key={v.id} className="ln">
                <span>{formatDate(v.date)}</span>
                <span className="flex flex-wrap items-center justify-end gap-x-4">{formatINR(v.value_inr)}
                  <DeleteButton what={`the value of ${formatDate(v.date)}`} onDelete={() => api.valuations.delete(asset.id, v.id).then(saved)} /></span>
              </li>
            ))}
          </ul>
        </section>
      )}
      {typed && (
        <p className="mt-10 text-sm text-secondary">
          Added by mistake? <DeleteButton what="this holding" label="Delete this holding" warning="This deletes it with all its entries, and cannot be undone. If you sold it, record the sale instead."
            onDelete={() => api.assets.delete(asset.id).then(() => router.push(holdingsHref(asset.asset_type)))} />
        </p>
      )}
    </>
  )
}

export default function AssetDetailPage() {
  return <div className="wrap pt-8"><Suspense fallback={<RowsSkeleton rows={6} />}><AssetDetailContent /></Suspense></div>
}
