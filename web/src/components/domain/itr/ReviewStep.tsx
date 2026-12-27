import { Said } from '@/components/ui/Said'
import { ItrWork } from '@/hooks/useItrReturn'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { MOVABLE, PROPERTY_COLUMNS, assetsToShow, num, taxPaid } from '@/lib/itr'
import { Fields, Input, Part, RowsEditor } from '@/components/domain/itr/fields'
import { Comparison } from '@/components/domain/itr/Comparison'
import { RowsSkeleton } from '@/components/ui/Skeleton'
import type { AssetsLiabilitiesInput, FoundAssets } from '@/api/types'

function AssetsAndLoans({ work, found }: { work: ItrWork; found: FoundAssets }) {
  const { form, setForm } = work
  const stored = form.assets_liabilities ?? {}
  const value = assetsToShow(stored, found, form.fy_label)
  const change = (assets_liabilities: AssetsLiabilitiesInput) => setForm({ ...form, assets_liabilities })
  // Any edit withdraws the confirmation, and keeps what was typed
  const set = (key: string, patch: AssetsLiabilitiesInput) =>
    change({ ...value, ...patch, confirmed_fy: '', typed: [...new Set([...(stored.typed ?? []), key])] })
  const confirmed = stored.confirmed_fy === form.fy_label
  return (
    <Part title="What you own and owe (Schedule AL)" note="Needed above ₹1 crore of income. What each item cost you, as held on 31 March"
      value={confirmed ? 'Confirmed' : <span className="text-warn">To confirm</span>}>
      <p className="text-sm text-secondary">Filled in from the tracker, and from the homes, vehicles, loans and life insurance on your Family page. Only savings balances are typed each year. PPF, EPF and NPS are not included.</p>
      {(confirmed || (stored.typed?.length ?? 0) > 0) && <button type="button" className="ctl" disabled={found.shares === undefined}
        onClick={() => change({ ...stored, confirmed_fy: '', typed: [] })}>Fill in again from the tracker and Family page</button>}
      <Fields>{MOVABLE.map(([key, text]) => (
        <Input key={key} label={text} value={value[key]} hint={stored.typed?.includes(key) || confirmed ? undefined : found.sources?.[key]?.join('. ')}
          onChange={(v) => set(key, { [key]: key === 'savings' && v === '' ? null : num(v) })} />
      ))}</Fields>
      <h3>Land and buildings</h3>
      <RowsEditor columns={PROPERTY_COLUMNS} rows={value.immovable ?? []} blank={{}} addText="Add property" onChange={(immovable) => set('immovable', { immovable })} />
      <label className="flex items-center gap-2.5"><input type="checkbox" className="size-4" checked={confirmed} onChange={(e) => change({ ...value, confirmed_fy: e.target.checked ? form.fy_label : '' })} />These are complete for {form.fy_label}</label>
    </Part>
  )
}

export function ReviewStep({ work, found }: { work: ItrWork; found: FoundAssets }) {
  const { form, draft, busy, readiness } = work
  const { formatINR } = usePrivateMoney()
  const missing = [...new Set([...(readiness?.missing ?? []), ...(draft?.blockers ?? [])])]
  const warnings = [...new Set(draft?.warnings ?? [])].filter((w) => !missing.includes(w))
  const paid = taxPaid(form)
  const chosen = form.regime ?? 'new'
  const comparison = draft?.regime_comparison
  const tax = Number(draft?.tax.total_tax_inr ?? 0)
  const special = (r: 'new' | 'old') => ['stcg_111a_taxable', 'ltcg_112a_taxable', 'ltcg_other_taxable'].reduce((sum, k) => sum + Number(comparison?.[r][k] ?? 0), 0)
  const balance = tax - paid.total
  const late = form.filing?.kind === 'late'

  return (
    <>
      <h2>Review</h2>
      {missing.length > 0 && (
        <div className="att mb-7 mt-4">
          <h3>{missing.length === 1 ? '1 thing is missing' : `${missing.length} things are missing`}</h3>
          <ul className="mt-2 list-disc space-y-1.5 pl-5">{missing.map((m) => <li key={m}><Said text={m} /></li>)}</ul>
        </div>
      )}
      {readiness && missing.length === 0 && <p className="mb-6 mt-2 text-gain">Nothing is missing.</p>}
      {readiness?.suggestions.map((s) => <p key={s} className="mb-6 mt-2 text-secondary"><Said text={s} /></p>)}
      {!draft || !comparison ? (busy ? <RowsSkeleton rows={4} /> : (
        <div className="my-5"><p className="mb-3">The figures changed since the return was last worked out.</p><button className="ctl ctl-main" onClick={() => work.assemble()}>Work it out again</button></div>
      )) : (
        <>
          <p className="mb-4 text-secondary">{draft.form === 'ITR1' ? 'ITR-1' : 'ITR-2'}. <Said text={draft.form_reasons.join('. ')} /></p>
          <table className="tbl">
            <thead><tr><th>Use</th>{(['new', 'old'] as const).map((r) => (
              <th key={r}><label className="inline-flex cursor-pointer items-center gap-2 text-primary">
                <input type="radio" name="regime" checked={chosen === r} disabled={busy !== null || (late && r === 'old')} onChange={() => work.assemble({ ...form, regime: r })} />{r === 'new' ? 'New regime' : 'Old regime'}</label></th>
            ))}</tr></thead>
            <tbody>
              {([['Income taxed at your slab', (r) => Number(comparison[r].normal_income)], ['Deductions used', (r) => Number(comparison[r].chapter_via_inr)], ['Gains taxed at their own rate', special]] as [string, (r: 'new' | 'old') => number][])
                .map(([text, get]) => <tr key={text}><td>{text}</td><td>{formatINR(get('new'))}</td><td>{formatINR(get('old'))}</td></tr>)}
            </tbody>
            <tfoot><tr><td>Total tax, with cess</td><td>{formatINR(Number(comparison.new.total_tax_inr))}</td><td>{formatINR(Number(comparison.old.total_tax_inr))}</td></tr></tfoot>
          </table>
          {late && <p className="mt-3 text-secondary">A late return cannot use the old regime.</p>}
          <p className="mb-7 mt-4">
            {comparison.saving_inr > 0 ? <><b>The {comparison.better} regime is {formatINR(comparison.saving_inr)} cheaper.</b> The return uses the {chosen} one.</> : <>Both regimes cost the same. The return uses the {chosen} one.</>}
          </p>
          <div className="ln"><span>Total tax</span><span>{formatINR(tax)}</span></div>
          <div className="ln"><span>Already paid<span className="block text-sm text-secondary">Employer {formatINR(paid.employer)}, others {formatINR(paid.others)}, you {formatINR(paid.self)}</span></span><span>{formatINR(-paid.total)}</span></div>
          <div className="ln ln-total"><span>{balance >= 0 ? 'To pay before filing' : 'Refund to expect'}</span><span>{formatINR(Math.abs(balance))}</span></div>
          <p className="mt-2 text-sm text-secondary">Interest for paying late is not included. The department&apos;s utility works that out.</p>
          <Comparison work={work} rows={draft.comparison} />
          {warnings.length > 0 && <div className="mt-8"><h3>Worth checking</h3><ul className="mt-2 list-disc space-y-1.5 pl-5 text-secondary">{warnings.map((w) => <li key={w}><Said text={w} /></li>)}</ul></div>}
        </>
      )}
      {readiness && readiness.sold.length > 0 && <p className="mt-6 text-sm text-secondary">Sales found this year: {readiness.sold.join(', ')}. If you sold anything else, import that statement first.</p>}
      {(draft?.needs_assets_liabilities || form.assets_liabilities) && <div className="mt-8"><AssetsAndLoans work={work} found={draft?.portfolio_assets ?? found} /></div>}
    </>
  )
}
