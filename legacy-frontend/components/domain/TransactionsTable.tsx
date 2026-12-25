'use client'
import { useState } from 'react'
import { useTransactions } from '@/hooks/useTransactions'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { TRANSACTION_LABELS } from '@/constants'
import { formatDate, formatUnits } from '@/lib/formatters'
import { ErrorBanner } from '@/components/ui/ErrorBanner'
import { Pagination } from '@/components/ui/Pagination'
import { RowsSkeleton } from '@/components/ui/Skeleton'

export function TransactionsTable({ assetId, showNotes }: { assetId: number; showNotes: boolean }) {
  const [page, setPage] = useState(1)
  const { data, loading, error, reload } = useTransactions(assetId, page)
  const { formatINR } = usePrivateMoney()
  if (error) return <ErrorBanner message={error} onRetry={reload} />
  if (!data) return loading ? <RowsSkeleton /> : null
  if (data.total === 0) return <p className="text-secondary">No transactions recorded.</p>
  return (
    <>
      <table className="tbl">
        <thead><tr><th>Date</th><th className="l">What</th><th className="only-wide">Units</th><th>Amount</th></tr></thead>
        <tbody>
          {data.items.map((t) => (
            <tr key={t.id}>
              <td className="whitespace-nowrap">{formatDate(t.date)}</td>
              <td className="l">{TRANSACTION_LABELS[t.type] ?? t.type}{showNotes && t.notes && <small>{t.notes}</small>}</td>
              <td className="only-wide">{t.units == null ? '' : formatUnits(t.units)}</td>
              <td className="whitespace-nowrap">{t.amount_inr === 0 ? '' : (
                <>{formatINR(Math.abs(t.amount_inr))}<small>{t.amount_inr < 0 ? 'out of your account' : 'to you'}</small></>
              )}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <Pagination page={data.page} total={data.total} totalPages={data.total_pages} onPageChange={setPage} />
    </>
  )
}
