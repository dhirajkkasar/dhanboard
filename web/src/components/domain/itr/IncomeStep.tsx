import { ItrWork } from '@/hooks/useItrReturn'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { ACCOUNT_COLUMNS, DIVIDEND_PERIODS, byCompany, foreignRows, num, ownFigures } from '@/lib/itr'
import { formatDate } from '@/lib/format'
import { Fields, Input, Notes, Part, RowsEditor, StateField } from '@/components/domain/itr/fields'
import type { ForeignAssetOverride, Form16SummaryInput } from '@/api/types'

const orNull = (v: string) => (v.trim() === '' ? null : num(v))

export function IncomeStep({ work }: { work: ItrWork }) {
  const { form, setForm, found, busy } = work
  const { formatINR } = usePrivateMoney()
  const salary = form.salary ?? []
  const other = form.other_income ?? {}
  const foreign = form.foreign ?? {}
  const setSalary = (i: number, patch: Partial<Form16SummaryInput>) => setForm({ ...form, salary: salary.map((s, j) => (j === i ? { ...s, ...patch } : s)) })
  const setOther = (patch: typeof other) => setForm({ ...form, other_income: { ...other, ...patch } })
  const setForeign = (patch: typeof foreign) => setForm({ ...form, foreign: { ...foreign, ...patch } })
  const rows = foreignRows(form, found)
  // typing in a cell the app filled makes it the user's own
  const setAssets = (at: number[], patch: Partial<ForeignAssetOverride>) => setForeign({
    fa_asset_overrides: rows.map((r, j) => (at.includes(j) ? { ...r, ...patch, derived: r.derived?.filter((k) => !(k in patch)) } : r)),
  })
  const accounts = form.foreign_accounts ?? []
  const interest = (other.savings_interest ?? 0) + (other.other_interest ?? 0)

  // the employer's NPS is limited to a share of basic pay, so the return waits for it
  const needsBasic = (s: Form16SummaryInput) => s.basic_salary == null && Boolean(s.chapter_via?.Section80CCDEmployer || form.deductions?.other?.Section80CCDEmployer)
  return (
    <>
      <h2>Income</h2>
      <p className="mb-4 mt-1.5 text-secondary">Gains and deposit interest come from the tracker, the rest from your documents. Open a line to check or change it.</p>
      {salary.length === 0 && form.pan?.[3]?.toUpperCase() !== 'H' && <p className="ln text-secondary">No salary. Add the pre-filled file or a Form 16 in Documents if there is one.</p>}
      {salary.map((s, i) => (
        <Part key={`${salary.length}-${i}`} title={`Salary${s.employer_name ? `, ${s.employer_name}` : ''}`} note={s.source === 'prefill' ? 'Pre-filled file. Add the Form 16 for exemptions and deductions' : 'Form 16'} value={needsBasic(s) ? <span className="text-warn">Enter basic pay</span> : formatINR(s.gross_salary ?? 0)}>
          <p className="text-sm text-secondary">Basic pay is read from the Form 16 when your employer lists it there. If it is empty, add up the year&apos;s from your payslips, with dearness allowance if you get any. It is needed when your employer pays into NPS.</p>
          <Fields>
            <Input label="Employer" type="text" value={s.employer_name} onChange={(v) => setSalary(i, { employer_name: v })} />
            <Input label="Employer TAN" type="text" value={s.employer_tan} onChange={(v) => setSalary(i, { employer_tan: v.toUpperCase() })} />
            <Input label="Gross salary" value={s.gross_salary} onChange={(v) => setSalary(i, { gross_salary: num(v) })} />
            <Input label="Basic pay for the year" value={s.basic_salary} onChange={(v) => setSalary(i, { basic_salary: orNull(v) })} />
            <Input label="Exempt allowances (section 10)" value={s.exemptions_10} onChange={(v) => setSalary(i, { exemptions_10: num(v) })} />
            {(s.exemptions_10 ?? 0) > 0 && <Input label="Exempt under the new regime too" value={s.exemptions_10_new_regime} onChange={(v) => setSalary(i, { exemptions_10_new_regime: orNull(v) })} />}
            <Input label="Professional tax" value={s.professional_tax} onChange={(v) => setSalary(i, { professional_tax: num(v) })} />
            <Input label="Tax deducted (TDS)" value={s.tds} onChange={(v) => setSalary(i, { tds: num(v) })} />
            <Input label="Employer address" type="text" value={s.employer_address} onChange={(v) => setSalary(i, { employer_address: v })} />
            <Input label="Employer city" type="text" value={s.employer_city} onChange={(v) => setSalary(i, { employer_city: v })} />
            <StateField value={s.employer_state_code} onChange={(v) => setSalary(i, { employer_state_code: v })} />
            <Input label="Employer PIN code" value={s.employer_pin} onChange={(v) => setSalary(i, { employer_pin: orNull(v) })} />
          </Fields>
          <button type="button" className="lnk" onClick={() => setForm({ ...form, salary: salary.filter((_, j) => j !== i) })}>Remove this salary</button>
        </Part>
      ))}
      <Part title="Interest" note="Pre-filled file or AIS, and the tracker for deposits" value={interest ? formatINR(interest) : undefined}>
        <Fields>
          <Input label="Savings accounts" value={other.savings_interest} onChange={(v) => setOther({ savings_interest: num(v) })} />
          <Input label="Deposits (empty: from the tracker)" value={other.term_deposit_interest_override} onChange={(v) => setOther({ term_deposit_interest_override: orNull(v) })} />
          <Input label="Other interest" value={other.other_interest} onChange={(v) => setOther({ other_interest: num(v) })} />
        </Fields>
      </Part>
      <Part title="Dividends" note="Pre-filled file or AIS for Indian ones" value={formatINR((other.dividends ?? 0) + (foreign.dividends ?? 0))}>
        <Fields>
          <Input label="From India" value={other.dividends} onChange={(v) => setOther({ dividends: num(v) })} />
          <Input label="From abroad" value={foreign.dividends} onChange={(v) => setForeign({ dividends: num(v) })} />
          <Input label="Tax paid abroad" value={foreign.tax_paid_abroad} onChange={(v) => setForeign({ tax_paid_abroad: num(v) })} />
        </Fields>
        {(other.dividends ?? 0) + (foreign.dividends ?? 0) > 0 && (
          <>
            <p className="text-sm text-secondary">When they were received. Leave empty to use the tracker&apos;s dates; fill in if the total includes others, such as foreign ones.</p>
            <Fields>
              {DIVIDEND_PERIODS.map(([key, text]) => (
                <Input key={key} label={text} value={other.dividend_quarters?.[key] || undefined} onChange={(v) => setOther({ dividend_quarters: { ...other.dividend_quarters, [key]: num(v) } })} />
              ))}
            </Fields>
          </>
        )}
      </Part>
      <Part title="Foreign shares (Schedule FA)" note="Every one held at any time in the calendar year, sold or not" value={rows.length || undefined}>
        <p className="text-sm text-secondary">
          Each vesting or purchase has its own values. They come from your holdings with each day&apos;s share price and SBI rate, once the calendar year has ended. Only ticker symbols are sent out.
          Holdings the tracker finds appear here after Review.
        </p>
        <button type="button" className="ctl" onClick={work.fillForeign} disabled={busy !== null}>{busy === 'foreign' ? 'Working out…' : 'Work out values'}</button>
        <Notes items={work.notes} />
        {byCompany(rows).map((group) => {
          const { row: first, i: at } = group[0]
          const all = group.map((g) => g.i)
          return (
            <div key={at} className="rounded-xl border border-border bg-card p-4">
              <Fields>
                <Input label="Company" type="text" value={first.entity} onChange={(entity) => setAssets(all, { entity })} />
                <Input label="Country" type="text" value={first.country} onChange={(country) => setAssets(all, { country })} />
                <Input label="Company address" type="text" value={first.address} onChange={(address) => setAssets(all, { address })} />
                <Input label="ZIP code" type="text" value={first.zip_code} onChange={(zip_code) => setAssets(all, { zip_code })} />
              </Fields>
              {group.map(({ row: r, i }) => {
                const unit = r.currency ?? 'INR'
                return (
                  <fieldset key={r.lot ?? i} className="mt-5 border-t border-border pt-3">
                    {r.lot && r.acquire_date && <legend className="float-left mb-3 w-full font-medium">Acquired {formatDate(r.acquire_date)}</legend>}
                    <div className="clear-both">
                      <Fields>
                        {r.lot && <Input label={`Value when acquired (${unit})`} value={r.initial} onChange={(v) => setAssets([i], { initial: num(v) })} />}
                        <Input label={`Highest value (${unit})`} value={r.peak} onChange={(v) => setAssets([i], { peak: num(v) })} />
                        <Input label={`Value on 31 Dec (${unit})`} value={r.closing} onChange={(v) => setAssets([i], { closing: num(v) })} />
                        <Input label={`Dividends received (${unit})`} value={r.gross_paid} onChange={(v) => setAssets([i], { gross_paid: num(v) })} />
                        {r.lot && <Input label={`Received from sales (${unit})`} value={r.gross_proceeds} onChange={(v) => setAssets([i], { gross_proceeds: num(v) })} />}
                      </Fields>
                    </div>
                  </fieldset>
                )
              })}
            </div>
          )
        })}
        <button type="button" className="ctl" onClick={() => setForeign({ fa_asset_overrides: [...rows, { country: 'UNITED STATES OF AMERICA', entity: '' }] })}>Add a foreign share</button>
        <h3 className="pt-4">Accounts they are held in</h3>
        <p className="text-sm text-secondary">
          The return also lists the broker&apos;s account (Table A2). Its details are on the account&apos;s statement, and are kept for next year.
          With one account, <b className="font-medium">Work out values</b> fills its figures from the shares; add any cash kept in it.
        </p>
        <RowsEditor columns={ACCOUNT_COLUMNS} rows={accounts} blank={{ country: 'UNITED STATES OF AMERICA', status: 'OWNER' }} addText="Add an account"
          onChange={(next) => setForm({ ...form, foreign_accounts: ownFigures(accounts, next) })} />
      </Part>
    </>
  )
}
