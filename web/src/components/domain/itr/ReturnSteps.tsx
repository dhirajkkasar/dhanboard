import { Said } from '@/components/ui/Said'
import { useState } from 'react'
import { useItrReturn } from '@/hooks/useItrReturn'
import { DocumentsStep } from '@/components/domain/itr/DocumentsStep'
import { IncomeStep } from '@/components/domain/itr/IncomeStep'
import { DeductionsStep } from '@/components/domain/itr/DeductionsStep'
import { ReviewStep } from '@/components/domain/itr/ReviewStep'
import { DownloadStep } from '@/components/domain/itr/DownloadStep'
import type { ItrReturnDetail } from '@/api/types'

const STEPS = ['Documents', 'Income', 'Deductions', 'Review', 'Download'] as const
const REVIEW = 3

interface Props { record: ItrReturnDetail; onFiled: (file: File) => Promise<string[]>; onWorkedOut: () => void }

/** The five steps of one return. Moving to another step saves; Review works the return out. */
export function ReturnSteps({ record, onFiled, onWorkedOut }: Props) {
  const work = useItrReturn(record, onWorkedOut)
  const { form, busy, dirty, draft, readiness } = work
  const [step, setStep] = useState(0)

  async function go(next: number) {
    if (next >= REVIEW && (dirty || !draft)) {
      // A return that cannot be worked out still opens Review, which says why
      const ok = await work.assemble()
      if (!ok && next > REVIEW) return
    } else if (dirty && !(await work.save())) return
    setStep(next)
    window.scrollTo(0, 0)
  }

  const isHuf = form.pan?.[3]?.toUpperCase() === 'H'
  const missing = readiness?.missing.length ?? 0
  const generated = work.made
  const documents = Boolean(form.prefill || form.salary?.length)
  const status = [
    form.prefill ? 'Pre-filled file added' : form.salary?.length ? 'Form 16 added' : isHuf ? 'And your details' : 'Pre-filled file to add', form.salary?.length || form.other_income ? 'Check it' : 'From the tracker',
    'And tax already paid', readiness ? (missing ? `${missing} missing` : 'Nothing missing') : '', generated ? 'File is ready' : 'Not made yet',
  ]
  const complete = readiness !== null && missing === 0
  // Income and Deductions have no end of their own: they are done once the return was worked out from them with nothing missing
  const checked = complete && (draft !== null || generated)
  const done = [documents, checked, checked, complete, generated]

  return (
    <div className="grid gap-8 min-[821px]:grid-cols-[210px_minmax(0,680px)] min-[821px]:gap-12">
      <nav className="steps self-start min-[821px]:sticky min-[821px]:top-24" aria-label="Steps">
        {STEPS.map((name, i) => (
          <button key={name} className={done[i] ? 'done' : ''} aria-current={step === i ? 'step' : undefined} disabled={busy !== null} onClick={() => go(i)}>
            <i>{done[i] ? '✓' : i + 1}</i><b className="font-semibold">{name}</b><small>{status[i]}</small>
          </button>
        ))}
      </nav>
      <div>
        {work.error && <p role="alert" className="mb-5 whitespace-pre-line rounded-xl border border-loss/30 bg-loss-subtle px-4 py-3 text-loss"><Said text={work.error} /></p>}
        {/* Nothing can be typed while an answer is on its way: it replaces the form */}
        <fieldset disabled={busy !== null} className="min-w-0">
        {step === 0 && <DocumentsStep work={work} onFiled={(files) => work.uploadFiled(() => onFiled(files[0]))} />}
        {step === 1 && <IncomeStep work={work} />}
        {step === 2 && <DeductionsStep work={work} />}
        {step === 3 && <ReviewStep work={work} found={work.found?.portfolio_assets ?? {}} />}
        {step === 4 && <DownloadStep work={work} onReview={() => go(REVIEW)} />}
        </fieldset>
        <div className="mt-9 flex flex-wrap items-center justify-between gap-3">
          {step > 0 ? <button className="ctl" disabled={busy !== null} onClick={() => go(step - 1)}>Back</button> : <span />}
          <span className="flex items-center gap-3">
            {dirty && <><span className="text-sm text-secondary">Not saved yet</span><button className="ctl" disabled={busy !== null} onClick={work.save}>{busy === 'save' ? 'Saving…' : 'Save'}</button></>}
            {step < STEPS.length - 1 && <button className="ctl ctl-main" disabled={busy !== null} onClick={() => go(step + 1)}>{busy === 'assemble' ? 'Working it out…' : `Next: ${STEPS[step + 1]}`}</button>}
          </span>
        </div>
      </div>
    </div>
  )
}
