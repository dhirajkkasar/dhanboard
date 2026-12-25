'use client'
import { ItrWork } from '@/hooks/useItrReturn'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { CHALLAN_COLUMNS, IN_BOTH_REGIMES, OTHER_SECTIONS, PAYMENT_COLUMNS, TCS_COLUMNS, TDS_COLUMNS, num, taxPaid } from '@/lib/itr'
import { Fields, Input, Part, RowsEditor } from '@/components/domain/itr/fields'
import { ItrInput, DeductionsInput, HealthInsuranceInput } from '@/types'

const sum = (numbers: (number | undefined)[]) => numbers.reduce<number>((a, b) => a + (b ?? 0), 0)

/** Deductions the employer reported, which no Form 16 on this return has. Offered, never claimed by themselves. */
function Offered({ form, onUse }: { form: ItrInput; onUse: (section: string, amount: number) => void }) {
  const { formatINR } = usePrivateMoney()
  const rows = Object.entries(form.prefill?.deductions ?? {}).filter(([key]) => !(form.salary ?? []).some((s) => s.chapter_via?.[key]))
  if (rows.length === 0) return null
  return (
    <div className="att mb-6">
      <h3>From the pre-filled file</h3>
      <p className="mt-1.5">Your employer reported these. Use the ones you can prove.</p>
      {rows.map(([key, amount]) => {
        const used = Boolean(form.deductions?.other?.[key])
        return (
          <div key={key} className="att-row flex flex-wrap items-center justify-between gap-3">
            <span>{key.replace('Section', '').replace('Employer', ' (employer)')}<span className="block text-sm text-secondary">{IN_BOTH_REGIMES.has(key) ? 'Both regimes' : 'Old regime only'}</span></span>
            <span className="flex items-center gap-4">{formatINR(amount)}<button type="button" className="ctl" onClick={() => onUse(key, used ? 0 : amount)}>{used ? 'Remove' : 'Use'}</button></span>
          </div>
        )
      })}
    </div>
  )
}

export function DeductionsStep({ work }: { work: ItrWork }) {
  const { form, setForm } = work
  const { formatINR } = usePrivateMoney()
  const value = form.deductions ?? {}
  const health = value.health ?? {}
  const set = (patch: DeductionsInput) => setForm({ ...form, deductions: { ...value, ...patch } })
  const setHealth = (patch: HealthInsuranceInput) => set({ health: { ...health, ...patch } })
  const amount = (n: number) => (n ? formatINR(n) : undefined)
  const paid = taxPaid(form)
  return (
    <>
      <h2>Deductions</h2>
      <p className="mb-4 mt-1.5 text-secondary">Most of these count only under the old regime; they stay here whichever you choose. Limits are applied for you, and Review compares both.</p>
      <Offered form={form} onUse={(key, n) => set({ other: { ...value.other, [key]: n } })} />
      <Part title="80C payments" note="Old regime only. PPF, life insurance, tax-saving funds, tuition fees, home loan principal. Replaces the Form 16's figure"
        value={amount(sum((value.section_80c ?? []).map((p) => p.amount)))}>
        <RowsEditor columns={PAYMENT_COLUMNS} rows={value.section_80c ?? []} blank={{}} addText="Add payment" onChange={(section_80c) => set({ section_80c })} />
      </Part>
      <Part title="80D health insurance" note="Old regime only" value={amount(sum([health.self_premium, health.parents_premium, health.self_checkup, health.parents_checkup]))}>
        {(['self', 'parents'] as const).map((who) => (
          <Fields key={who}>
            <Input label={who === 'self' ? 'Premium: you, spouse, children' : 'Premium: parents'} value={health[`${who}_premium`]} onChange={(v) => setHealth({ [`${who}_premium`]: num(v) })} />
            <Input label="Insurer" type="text" value={health[`${who}_insurer`]} onChange={(v) => setHealth({ [`${who}_insurer`]: v })} />
            <Input label="Policy number" type="text" value={health[`${who}_policy`]} onChange={(v) => setHealth({ [`${who}_policy`]: v })} />
            <Input label="Health check-up" value={health[`${who}_checkup`]} onChange={(v) => setHealth({ [`${who}_checkup`]: num(v) })} />
          </Fields>
        ))}
        <label className="flex items-center gap-2.5"><input type="checkbox" className="size-4" checked={health.parents_senior ?? false} onChange={(e) => setHealth({ parents_senior: e.target.checked })} />A parent is 60 or older</label>
      </Part>
      <Part title="Other deductions" note="Both regimes: the employer's NPS. Old regime only: own NPS, education loan, donations, rent" value={amount(sum(Object.values(value.other ?? {})))}>
        <p className="text-sm text-secondary">Leave a box empty to use the Form 16&apos;s figure. Only the employer&apos;s NPS counts under the new regime.</p>
        <Fields>
          {OTHER_SECTIONS.map(([key, text]) => <Input key={key} label={text} value={value.other?.[key] || undefined} onChange={(v) => set({ other: { ...value.other, [key]: num(v) } })} />)}
        </Fields>
      </Part>

      <h3 className="mb-3 mt-10">Tax already paid</h3>
      <div className="ln"><span>By your employer<span className="block text-sm text-secondary">Form 16, under Salary</span></span><span>{formatINR(paid.employer)}</span></div>
      <Part title="Deducted by banks and others (TDS)" note="Form 26AS. Tax left out here is a refund you lose" value={formatINR(sum((form.tds_credits ?? []).map((t) => t.tds)))}>
        <RowsEditor columns={TDS_COLUMNS} rows={form.tds_credits ?? []} blank={{ section: '194A' }} addText="Add TDS" onChange={(tds_credits) => setForm({ ...form, tds_credits })} />
      </Part>
      <Part title="Collected at source (TCS)" note="For example on money sent abroad" value={formatINR(sum((form.tcs_credits ?? []).map((t) => t.amount)))}>
        <RowsEditor columns={TCS_COLUMNS} rows={form.tcs_credits ?? []} blank={{}} addText="Add TCS" onChange={(tcs_credits) => setForm({ ...form, tcs_credits })} />
      </Part>
      <Part title="Paid by you" note="Advance tax and self-assessment tax, from the challans" value={formatINR(paid.self)}>
        <RowsEditor columns={CHALLAN_COLUMNS} rows={form.challans ?? []} blank={{}} addText="Add challan" onChange={(challans) => setForm({ ...form, challans })} />
      </Part>
      <div className="ln ln-total"><span>Total already paid</span><span>{formatINR(paid.total)}</span></div>
    </>
  )
}
