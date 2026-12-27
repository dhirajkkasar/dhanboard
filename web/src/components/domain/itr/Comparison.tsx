import { Said } from '@/components/ui/Said'
import { useState } from 'react'
import { ItrWork } from '@/hooks/useItrReturn'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { num } from '@/lib/itr'
import { Input } from '@/components/domain/itr/fields'
import type { ItrComparisonRow } from '@/api/types'

const isLoss = (row: ItrComparisonRow) => row.key === 'stcl' || row.key === 'ltcl'

/** What to do about one difference: keep ours, take theirs, or type the right amount and say why. */
function Decide({ row, work }: { row: ItrComparisonRow; work: ItrWork }) {
  const [typing, setTyping] = useState(false)
  const [amount, setAmount] = useState('')
  const [reason, setReason] = useState('')
  const usesTheirs = isLoss(row) && row.used === row.theirs
  if (typing) return (
    <div className="mt-3 space-y-3">
      <Input label="The right amount" value={amount} onChange={setAmount} />
      <Input label="Why it differs" type="text" value={reason} onChange={setReason} />
      <div className="flex flex-wrap gap-4">
        <button type="button" className="lnk" disabled={!amount || !reason.trim()} onClick={() => work.decide(row.key, { use: 'typed', amount: num(amount), reason })}>Use this amount</button>
        <button type="button" className="lnk" onClick={() => setTyping(false)}>Cancel</button>
      </div>
    </div>
  )
  return (
    <div className="mt-1.5 flex flex-wrap gap-x-4 gap-y-1">
      {!(isLoss(row) && !usesTheirs && !row.open) && <button type="button" className="lnk" onClick={() => work.decide(row.key, { use: 'ours' })}>{isLoss(row) ? 'Use your records' : 'Keep yours'}</button>}
      {!usesTheirs && row.can_take && <button type="button" className="lnk" onClick={() => work.decide(row.key, { use: 'theirs' })}>Use the department&apos;s</button>}
      {row.can_type && <button type="button" className="lnk" onClick={() => setTyping(true)}>Type another</button>}
    </div>
  )
}

/** The return's figures beside the ones in the department's pre-filled file. */
export function Comparison({ work, rows }: { work: ItrWork; rows: ItrComparisonRow[] }) {
  const { formatINR } = usePrivateMoney()
  if (rows.length === 0) return null
  const open = rows.filter((r) => r.open).length
  const differs = (r: ItrComparisonRow) => Math.abs(r.difference) > 1 || Math.abs(r.ours - r.theirs) > 1
  return (
    <section className="mb-9 mt-6">
      <h3>Beside the department&apos;s figures</h3>
      <p className="mb-4 mt-1.5 text-secondary">{open === 0 ? 'Every figure agrees, or you decided about it.' : `${open === 1 ? 'One figure differs' : `${open} figures differ`}. Decide about each: a difference can lead to a notice.`} Gains, provident fund interest and foreign shares are not in their file.</p>
      <table className="tbl">
        <thead><tr><th>Figure</th><th>This return</th><th>Department</th></tr></thead>
        <tbody>{rows.map((r) => (
          <tr key={r.key}>
            <td>
              {r.label}
              {r.note && <small><Said text={r.note} /></small>}
              {isLoss(r) && differs(r) && <small>Your records have {formatINR(r.ours)}</small>}
              {differs(r) && !r.open && !(isLoss(r) && r.used === r.theirs) && <small><Said text={r.reason || 'You kept yours'} /></small>}
              {(r.open || (isLoss(r) && differs(r))) && <Decide row={r} work={work} />}
            </td>
            <td className={r.open ? 'text-warn' : ''}>{formatINR(r.used)}</td>
            <td>{formatINR(r.theirs)}</td>
          </tr>
        ))}</tbody>
      </table>
    </section>
  )
}
