'use client'

interface PaginationProps {
  page: number
  total: number
  totalPages: number
  onPageChange: (page: number) => void
  oldestFirst?: boolean
}

export function Pagination({ page, total, totalPages, onPageChange, oldestFirst = false }: PaginationProps) {
  if (totalPages <= 1) return null
  return (
    <div className="flex items-center justify-between gap-4 pt-4 text-secondary">
      <span>{total} in all</span>
      <div className="flex items-center gap-3">
        <button className="ctl" disabled={page <= 1} onClick={() => onPageChange(page - 1)}>{oldestFirst ? 'Older' : 'Newer'}</button>
        <span>{page} of {totalPages}</span>
        <button className="ctl" disabled={page >= totalPages} onClick={() => onPageChange(page + 1)}>{oldestFirst ? 'Newer' : 'Older'}</button>
      </div>
    </div>
  )
}
