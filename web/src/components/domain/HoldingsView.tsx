import { Fragment, useState } from 'react'
import { Link } from '@/components/ui/Link'
import { usePathname, useRouter, useSearchParams } from '@/lib/nav'
import { useHoldings } from '@/hooks/data'
import { Money, usePrivateMoney } from '@/hooks/usePrivateMoney'
import { useMembers } from '@/state/members'
import { ASSET_CLASS_LABELS, HOLDING_TYPES, TYPE_OF_PAGE, assetHref, holdingTypeOf } from '@/lib/labels'
import { formatDate, formatPoints, formatXIRR } from '@/lib/format'
import { holdingWarning, sumOf, maturesSoon } from '@/lib/holdings'
import { AddByHand } from '@/components/domain/AddByHand'
import { ErrorBanner } from '@/components/ui/ErrorBanner'
import { tone } from '@/components/ui/Figure'
import { RowsSkeleton } from '@/components/ui/Skeleton'
import { Segmented } from '@/components/ui/Segmented'
import type { AssetClass, AssetType, HoldingGroup, HoldingGrouping, HoldingRow, HoldingTotals } from '@/api/types'

type View = 'current' | 'closed'
type AmountKey = 'invested' | 'current_value' | 'current_pnl' | 'put_in' | 'cashed_out' | 'alltime_pnl'
type SortKey = 'name' | 'xirr' | AmountKey
interface Column { key: Exclude<SortKey, 'name'>; label: string; wide: boolean }
type Totals = Record<Column['key'], number | null>

const XIRR: Column = { key: 'xirr', label: 'XIRR', wide: true }
const ALLTIME: Column = { key: 'alltime_pnl', label: 'All-time P&L', wide: false }
const COLUMNS: Record<View, Column[]> = {
  current: [
    { key: 'invested', label: 'Invested', wide: true }, { key: 'current_value', label: 'Value', wide: false },
    { key: 'current_pnl', label: 'Gain now', wide: true }, ALLTIME, XIRR,
  ],
  closed: [{ key: 'put_in', label: 'Put in', wide: true }, { key: 'cashed_out', label: 'Cashed out', wide: false }, ALLTIME, XIRR],
}
const GROUPINGS: { value: HoldingGrouping | ''; label: string }[] = [
  { value: 'asset_type', label: 'Type' }, { value: 'asset_class', label: 'Asset class' }, { value: 'member', label: 'Owner' }, { value: '', label: 'None' },
]

const groupKey = (h: HoldingRow, by: HoldingGrouping | '') =>
  by === 'asset_type' ? holdingTypeOf(h.asset_type).key : by === 'asset_class' ? h.asset_class : by === 'member' ? String(h.member_id) : ''

const totalsOf = (t: HoldingTotals, view: View): Totals => ({
  invested: t.invested, current_value: t.current_value, current_pnl: t.current_pnl, put_in: t.closed.put_in, cashed_out: t.closed.cashed_out,
  alltime_pnl: view === 'closed' ? t.closed.alltime_pnl : t.alltime_pnl, xirr: view === 'closed' ? t.closed.xirr : t.xirr,
})

// While searching by name the totals are of the rows found; a combined XIRR needs the payments behind them, so it stays empty
const totalsFound = (rows: HoldingRow[]): Totals => ({
  invested: sumOf(rows, 'invested'), current_value: sumOf(rows, 'current_value'), current_pnl: sumOf(rows, 'current_pnl'),
  put_in: sumOf(rows, 'put_in'), cashed_out: sumOf(rows, 'cashed_out'), alltime_pnl: sumOf(rows, 'alltime_pnl'),
  xirr: rows.length === 1 ? rows[0].xirr : null,
})

function Amount({ column, value, money }: { column: Column['key']; value: number | null; money: Money }) {
  if (value === null) return <>—</>
  if (column === 'xirr') return <>{formatXIRR(value)}</>
  if (column === 'current_pnl' || column === 'alltime_pnl') return <span className={tone(value)}>{money.signed(value)}</span>
  return <>{money.formatINR(value)}</>
}

function Cells({ columns, values, money, blankXirr = false }: { columns: Column[]; values: Totals; money: Money; blankXirr?: boolean }) {
  return columns.map((c) => (
    <td key={c.key} className={`num ${c.wide ? 'only-wide' : ''}`}>
      {c.key === 'xirr' && blankXirr ? null : <Amount column={c.key} value={values[c.key]} money={money} />}
      {c.key === 'alltime_pnl' && !blankXirr && values.xirr !== null && <small className="only-phone">{formatXIRR(values.xirr)}</small>}
    </td>
  ))
}

export function HoldingsView() {
  const params = useSearchParams()
  const pathname = usePathname()
  const wanted = params.get('type') ?? TYPE_OF_PAGE[pathname]
  const type = HOLDING_TYPES.find((t) => t.key === wanted)
  const { data, loading, refreshing, error, reload } = useHoldings(type ? [...type.types] : undefined)
  const { members, selectedMemberIds } = useMembers()
  const money = usePrivateMoney()
  const router = useRouter()

  const [view, setView] = useState<View>('current')
  const [by, setBy] = useState<HoldingGrouping | ''>('asset_type')
  const [search, setSearch] = useState('')
  const [sort, setSort] = useState<{ key: SortKey; down: boolean }>({ key: 'current_value', down: true })
  const [folded, setFolded] = useState<string[]>([])
  const [opened, setOpened] = useState<string[]>([])

  const now = view === 'current'
  const columns = COLUMNS[view]
  const query = search.trim().toLowerCase()
  const found = (data?.holdings ?? []).filter((h) => h.name.toLowerCase().includes(query))
  const memberName = (id: number | null) => members.find((m) => m.id === id)?.name ?? ''

  const compare = (a: HoldingRow, b: HoldingRow) => {
    if (sort.key === 'name') return (sort.down ? -1 : 1) * a.name.localeCompare(b.name)
    const x = a[sort.key], y = b[sort.key]
    if (x === null || y === null) return x === y ? a.name.localeCompare(b.name) : x === null ? 1 : -1
    return (sort.down ? -1 : 1) * (x - y)
  }
  const rows = [...found].sort(compare)
  const totalsByKey = new Map<string, HoldingGroup>((by && data ? data.groups[by] : []).map((g) => [g.key, g]))

  const size = view === 'current' ? 'current_value' : 'cashed_out'
  const groups = [...new Set(rows.filter((h) => now || !h.is_active).map((h) => groupKey(h, by)))].map((key) => {
    const mine = rows.filter((h) => groupKey(h, by) === key)
    const known = totalsByKey.get(key)
    return {
      key, open: mine.filter((h) => h.is_active), closed: mine.filter((h) => !h.is_active),
      totals: query || !known ? totalsFound(now ? mine : mine.filter((h) => !h.is_active)) : totalsOf(known, view),
    }
  }).sort((a, b) => (b.totals[size] ?? 0) - (a.totals[size] ?? 0))
  const total = !data ? null : query ? totalsFound(now ? rows : rows.filter((h) => !h.is_active)) : totalsOf(data.total, view)

  const heading = (key: string) => (by === 'asset_type' ? holdingTypeOf(key as AssetType).label
    : by === 'asset_class' ? ASSET_CLASS_LABELS[key as AssetClass] : memberName(Number(key)))
  const allFolded = groups.length > 0 && groups.every((g) => folded.includes(g.key))
  const flip = (list: string[], key: string) => (list.includes(key) ? list.filter((k) => k !== key) : [...list, key])

  function changeView(next: View) {
    setView(next)
    if (!['name', 'alltime_pnl', 'xirr'].includes(sort.key)) setSort({ key: next === 'current' ? 'current_value' : 'cashed_out', down: true })
  }

  function details(h: HoldingRow) {
    return [
      by === 'asset_type' ? '' : holdingTypeOf(h.asset_type).label,
      by === 'member' || selectedMemberIds.length === 1 ? '' : memberName(h.member_id),
      h.is_active && h.matures_on && !maturesSoon(h) ? `matures ${formatDate(h.matures_on)}` : '',
      h.closed_on ? `closed ${formatDate(h.closed_on)}` : '',
    ].filter(Boolean).join(', ')
  }

  function renderRow(h: HoldingRow) {
    const closedHere = now && !h.is_active
    const noHistory = !h.is_active && h.put_in === null
    const warning = noHistory ? h.message ?? 'Purchases are missing, so there is no result' : holdingWarning(h)
    return (
      <tr key={h.asset_id} className={`row cursor-pointer ${closedHere ? 'is-closed' : ''}`}
        onClick={(e) => { if (!(e.target as HTMLElement).closest('a')) router.push(assetHref(h.asset_id)) }}>
        <td>
          <Link href={assetHref(h.asset_id)}>{money.hideAmounts(h.name)}</Link>
          {closedHere && <span className="ml-2 rounded-full border border-border px-2 py-0.5 text-xs">Closed</span>}
          <small>{details(h)}{warning && <span className="block text-warn">{money.hideAmounts(warning)}</span>}</small>
        </td>
        {closedHere ? (
          <>
            <td className="num only-wide">{h.put_in === null ? '—' : <>{money.formatINR(h.put_in)}<small>put in</small></>}</td>
            <td className="num">{h.cashed_out === null ? '—' : <>{money.formatINR(h.cashed_out)}<small>cashed out</small></>}</td>
            <td className="num only-wide">—</td>
            <Cells columns={[ALLTIME, XIRR]} values={{ ...h }} money={money} />
          </>
        ) : <Cells columns={columns} values={{ ...h }} money={money} />}
      </tr>
    )
  }

  const count = (active: boolean) => found.filter((h) => h.is_active === active).length
  const sortButton = (key: SortKey, label: string) => (
    <button onClick={() => setSort({ key, down: sort.key === key ? !sort.down : key !== 'name' })}>
      {label}{sort.key === key ? (sort.down ? ' ↓' : ' ↑') : ''}
    </button>
  )
  const ariaSort = (key: SortKey) => (sort.key === key ? (sort.down ? 'descending' : 'ascending') : undefined)

  return (
    <div className="wrap pt-8">
      <h1>Holdings</h1>
      <div className="mb-4 mt-6 flex flex-wrap items-center gap-3">
        <Segmented<View> label="Current or closed" value={view} onChange={changeView}
          options={[{ value: 'current', label: `Current ${count(true)}` }, { value: 'closed', label: `Closed ${count(false)}` }]} />
        <input type="search" className="input h-10! w-full sm:w-56" placeholder="Search by name" aria-label="Search holdings"
          value={search} onChange={(e) => setSearch(e.target.value)} />
        <select className="ctl" aria-label="Type" value={type?.key ?? ''}
          onChange={(e) => router.replace(e.target.value ? `/holdings?type=${e.target.value}` : '/holdings')}>
          <option value="">All types</option>
          {HOLDING_TYPES.map((t) => <option key={t.key} value={t.key}>{t.label}</option>)}
        </select>
        <label className="ctl">
          <span className="text-secondary">Group by</span>
          <select className="bg-card" value={by} onChange={(e) => { setBy(e.target.value as HoldingGrouping | ''); setFolded([]); setOpened([]) }}>
            {GROUPINGS.map((g) => <option key={g.value} value={g.value}>{g.label}</option>)}
          </select>
        </label>
        {by && groups.length > 1 && (
          <button className="ctl" onClick={() => setFolded(allFolded ? [] : groups.map((g) => g.key))}>{allFolded ? 'Expand all' : 'Collapse all'}</button>
        )}
      </div>

      {error && <ErrorBanner message={error} onRetry={reload} />}
      {loading && !data ? <RowsSkeleton rows={8} /> : !data ? null : groups.length === 0 ? (
        <p className="rounded-xl border border-border bg-card p-6">
          {query || type ? `No ${now ? '' : 'closed '}holdings match. Clear the search or choose All types.` : `There are no ${now ? '' : 'closed '}holdings yet.`}
        </p>
      ) : (
        <div className={loading || refreshing ? 'opacity-60' : ''}>
          <table className="hold">
            <thead>
              <tr>
                <th aria-sort={ariaSort('name')}>{sortButton('name', 'Name')}</th>
                {columns.map((c) => <th key={c.key} className={c.wide ? 'only-wide' : ''} aria-sort={ariaSort(c.key)}>{sortButton(c.key, c.label)}</th>)}
              </tr>
            </thead>
            {groups.map((g) => {
              const shut = by !== '' && folded.includes(g.key)
              const shown = now ? g.open : g.closed
              const showClosed = opened.includes(g.key)
              const share = now && !type && !query && data.total.current_value > 0
                ? `, ${formatPoints(((g.totals.current_value ?? 0) / data.total.current_value) * 100)} of total` : ''
              return (
                <tbody key={g.key}>
                  {by && (
                    <>
                      <tr className="gap"><td colSpan={columns.length + 1} /></tr>
                      <tr className="group">
                        <th scope="rowgroup">
                          <button aria-expanded={!shut} onClick={() => setFolded(flip(folded, g.key))}><span className="chev" aria-hidden />{heading(g.key)}</button>
                          <small>{shown.length} {now ? (shown.length === 1 ? 'holding' : 'holdings') : 'closed'}{share}</small>
                        </th>
                        <Cells columns={columns} values={g.totals} money={money} blankXirr={query !== '' && g.totals.xirr === null} />
                      </tr>
                    </>
                  )}
                  {!shut && shown.map(renderRow)}
                  {!shut && now && g.closed.length > 0 && (
                    <Fragment>
                      <tr className="closed-line">
                        <td>{g.closed.length} closed{' '}
                          <button className="lnk ml-2" aria-expanded={showClosed} onClick={() => setOpened(flip(opened, g.key))}>{showClosed ? 'Hide' : 'Show'}</button>
                        </td>
                        <td className="only-wide" /><td /><td className="only-wide" />
                        <td className="num"><Amount column="alltime_pnl" money={money}
                          value={query || !totalsByKey.get(g.key) ? sumOf(g.closed, 'alltime_pnl') : totalsByKey.get(g.key)!.closed.alltime_pnl} /></td>
                        <td className="only-wide" />
                      </tr>
                      {showClosed && g.closed.map(renderRow)}
                    </Fragment>
                  )}
                </tbody>
              )
            })}
            <tfoot>
              <tr className="gap"><td colSpan={columns.length + 1} /></tr>
              <tr><td>Total</td><Cells columns={columns} values={total!} money={money} blankXirr={query !== '' && total!.xirr === null} /></tr>
            </tfoot>
          </table>
          {now && (
            <p className="mt-4 max-w-[80ch] text-sm text-secondary">
              All-time P&amp;L is what you took out, plus today&apos;s value, minus what you put in. Group and overall totals, and their XIRR, include
              closed holdings.{type?.key === 'EPF' && ' The pension share (EPS) is not counted; open the holding to see it.'}
            </p>
          )}
        </div>
      )}
      {now && !query && (!type || type.types.includes('REAL_ESTATE') || type.types.includes('GOLD')) && (
        <section className="mt-10" aria-label="Property and physical gold">
          <p className="mb-3 text-secondary">Property and physical gold have no statement to read, so you add them here.</p>
          <AddByHand kinds={(['REAL_ESTATE', 'GOLD'] as const).filter((k) => !type || type.types.includes(k))} />
        </section>
      )}
    </div>
  )
}
