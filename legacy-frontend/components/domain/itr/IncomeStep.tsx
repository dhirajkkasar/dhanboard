'use client'
import { ItrWork } from '@/hooks/useItrReturn'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { DIVIDEND_PERIODS, foreignRows, num } from '@/lib/itr'
import { Fields, Input, Notes, Part, StateField } from '@/components/domain/itr/fields'
import { ForeignAssetOverride, Form16SummaryInput } from '@/types'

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
  const setAsset = (i: number, patch: Partial<ForeignAssetOverride>) => setForeign({
    fa_asset_overrides: rows.map((r, j) => (j === i ? { ...r, ...patch, derived: r.derived?.filter((k) => !(k in patch)) } : r)),
  })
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
          The values come from your holdings with each day&apos;s share price and SBI rate, once the calendar year has ended. Only ticker symbols are sent out.
          Holdings the tracker finds appear here after Review.
        </p>
        <button type="button" className="ctl" onClick={work.fillForeign} disabled={busy !== null}>{busy === 'foreign' ? 'Working out…' : 'Work out values'}</button>
        <Notes items={work.notes} />
        {rows.map((r, i) => (
          <div key={i} className="rounded-xl border border-border bg-card p-4">
            <Fields>
              <Input label="Company" type="text" value={r.entity} onChange={(entity) => setAsset(i, { entity })} />
              <Input label="Country" type="text" value={r.country} onChange={(country) => setAsset(i, { country })} />
              <Input label="Company address" type="text" value={r.address} onChange={(address) => setAsset(i, { address })} />
              <Input label="ZIP code" type="text" value={r.zip_code} onChange={(zip_code) => setAsset(i, { zip_code })} />
              <Input label={`Highest value (${r.currency ?? 'INR'})`} value={r.peak} onChange={(v) => setAsset(i, { peak: num(v) })} />
              <Input label={`Value on 31 Dec (${r.currency ?? 'INR'})`} value={r.closing} onChange={(v) => setAsset(i, { closing: num(v) })} />
              <Input label={`Dividends received (${r.currency ?? 'INR'})`} value={r.gross_paid} onChange={(v) => setAsset(i, { gross_paid: num(v) })} />
            </Fields>
          </div>
        ))}
        <button type="button" className="ctl" onClick={() => setForeign({ fa_asset_overrides: [...rows, { country: 'UNITED STATES OF AMERICA', entity: '' }] })}>Add a foreign share</button>
      </Part>
    </>
  )
}
