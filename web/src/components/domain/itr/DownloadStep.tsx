import { Said } from '@/components/ui/Said'
import { ItrWork } from '@/hooks/useItrReturn'
import { Download } from '@/components/ui/Download'
import { formatDate } from '@/lib/format'

export function DownloadStep({ work, onReview }: { work: ItrWork; onReview: () => void }) {
  const { record, draft, validation, busy, made, unsettled } = work
  const blockers = draft?.blockers ?? []
  return (
    <>
      <h2>Download</h2>
      <p className="mb-5 mt-2 max-w-[62ch]">The file opens in the tax department&apos;s offline utility, where you check it and submit. Nothing is sent from here.</p>
      {blockers.length > 0 && <p className="mb-5 text-warn">Finish <button className="lnk" onClick={onReview}>Review</button> first: {blockers[0]}{blockers.length > 1 && `, and ${blockers.length - 1} more`}</p>}
      <div className="flex flex-wrap gap-3">
        <button className={made ? 'ctl' : 'ctl ctl-main'} disabled={busy !== null || blockers.length > 0} onClick={() => work.generate()}>{busy === 'generate' ? 'Making the file…' : made ? 'Make it again' : 'Make the return file'}</button>
        {made && <Download className="ctl ctl-main" path={`/itr/returns/${record.id}/json`} fallback="itr.json">Download return file</Download>}
      </div>
      {unsettled && (
        <div className="att mt-6" role="alert">
          <p><Said text={unsettled} /></p>
          <div className="mt-4 flex flex-wrap gap-3">
            <button className="ctl ctl-main" onClick={onReview}>Go to Review</button>
            <button className="ctl" disabled={busy !== null} onClick={() => work.generate(true)}>Make it anyway</button>
          </div>
        </div>
      )}
      {made && record.generated_at && <p className="mt-4 text-secondary">{record.form_type === 'ITR1' ? 'ITR-1' : 'ITR-2'} for assessment year {record.ay_label}, made on {formatDate(`${record.generated_at}Z`)}, form version {record.schema_version}.</p>}
      {made && (
        <div className="mt-8 max-w-[62ch]">
          <h3 className="mb-3">In the official utility</h3>
          <ol className="list-decimal space-y-1.5 pl-5">
            <li>Choose File Return, then &quot;Import draft ITR filled in Online mode or import JSON generated from Excel/HTML utility&quot;, and attach the file.</li>
            <li>Skip the questions, then open each schedule and press Confirm. That checks it and sends nothing.</li>
            <li>Compare the tax with Review here. Interest for late payment is added there.</li>
          </ol>
        </div>
      )}
      {validation && !validation.ok && (
        <div className="mt-6" role="alert">
          <p className="text-loss">The file was not made, because it does not fit the official form yet:</p>
          <ul className="mt-2 list-disc space-y-1.5 pl-5">{validation.issues.map((i, n) => <li key={n}><Said text={i.message} /> <span className="text-sm text-secondary">({i.path})</span></li>)}</ul>
        </div>
      )}
    </>
  )
}
