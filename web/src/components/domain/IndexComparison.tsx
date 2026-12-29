// What the same money would have made in a Nifty 50 index fund: each payment into the holdings
// buys the fund's units on that day, and each payment out sells them. The server reads the
// fund's prices from the web, so the answer may say it could not.
import { api } from '@/api/endpoints'
import type { Benchmark } from '@/api/types'
import { useApi, useMemberApi } from '@/hooks/useApi'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { formatDate, formatXIRR } from '@/lib/format'
import { ErrorBanner } from '@/components/ui/ErrorBanner'
import { Figure } from '@/components/ui/Figure'
import { RowsSkeleton } from '@/components/ui/Skeleton'

function Shown({ data }: { data: Benchmark }) {
  const { short } = usePrivateMoney()
  const c = data.compared
  if (!c) return <p className="text-secondary">{data.message}</p>
  const behind = c.fund_value < 0
  return (
    <>
      <div className="flex flex-wrap items-end gap-x-10 gap-y-4">
        <Figure label="Yours today">{short(c.your_value)}</Figure>
        <Figure label="Your XIRR">{formatXIRR(c.your_xirr)}</Figure>
        <Figure label="The fund today">{behind ? '—' : short(c.fund_value)}</Figure>
        <Figure label="The fund's XIRR">{formatXIRR(c.fund_xirr)}</Figure>
      </div>
      {behind && <p className="mt-3 text-secondary">The fund would hold nothing today: more was taken out than the fund would have held.</p>}
      <p className="mt-4 max-w-2xl text-sm text-secondary">
        The same money, put in and taken out on the same days since {formatDate(c.from)}, in the {data.fund}
        {data.dividends_included && ': the dividends of its shares are in its price, and its costs are taken off'}. Its price of {formatDate(c.priced_on)}, from mfapi.in.
        It is an estimate of what might have been, not advice.
      </p>
    </>
  )
}

function Section({ data, loading, error, reload }: { data: Benchmark | null; loading: boolean; error: string | null; reload: () => void }) {
  return (
    <section className="mt-12" aria-labelledby="index-fund">
      <h2 id="index-fund" className="mb-4">Against a Nifty 50 index fund</h2>
      {error ? <ErrorBanner message={error} onRetry={reload} /> : loading || !data ? <RowsSkeleton rows={2} /> : <Shown data={data} />}
    </section>
  )
}

/** The chosen people's holdings beside the fund. */
export function HouseholdIndexComparison() {
  const q = useMemberApi<Benchmark | null>(['benchmark'], (ids, signal) => api.portfolio.benchmark(ids, undefined, signal), null)
  return <Section {...q} />
}

/** One holding beside the fund. */
export function HoldingIndexComparison({ assetId }: { assetId: number }) {
  const q = useApi<Benchmark | null>(['benchmark', 'asset', assetId], (signal) => api.portfolio.benchmark(undefined, assetId, signal), null)
  return <Section {...q} />
}
