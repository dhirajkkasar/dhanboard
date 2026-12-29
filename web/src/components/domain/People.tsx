// The people of the household: who is there, and adding another. A statement is matched to a
// person by its PAN, so nothing can be imported before the first one is added.
import { useRef, useState, type FormEvent } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { api } from '@/api/endpoints'
import { membersQuery } from '@/api/queries'
import { useMembers } from '@/state/members'
import { usePrivateMoney } from '@/hooks/usePrivateMoney'
import { maskPan } from '@/lib/format'
import { Field } from '@/components/ui/Field'

const PAN = /^[A-Z]{5}[0-9]{4}[A-Z]$/

export function People() {
  const client = useQueryClient()
  const { members } = useMembers()
  const { hideAmounts } = usePrivateMoney()
  const nameField = useRef<HTMLInputElement>(null)
  const [name, setName] = useState('')
  const [pan, setPan] = useState('')
  const [busy, setBusy] = useState(false)
  const [problem, setProblem] = useState<string | null>(null)

  async function add(e: FormEvent) {
    e.preventDefault()
    setProblem(null)
    const typed = pan.trim().toUpperCase()
    if (name.trim() === '') return setProblem('Type the person’s name, as it is on their statements.')
    if (!PAN.test(typed)) return setProblem('A PAN has five letters, four digits and a letter, such as ABCDE1234F.')
    setBusy(true)
    try {
      await api.members.create({ name: name.trim(), pan: typed })
      setName('')
      setPan('')
      nameField.current?.focus()
      await client.invalidateQueries({ queryKey: membersQuery.queryKey })
    } catch (err) {
      setProblem((err as Error).message)
    } finally {
      setBusy(false)
    }
  }

  return (
    <>
      {members.length > 0 && (
        <ul aria-label="People added" className="mb-6 max-w-xl">
          {members.map((m) => (
            <li key={m.id} className="ln">
              <b className="font-medium">{hideAmounts(m.name)}</b>
              <span className="text-sm text-secondary">PAN {maskPan(m.pan)}</span>
            </li>
          ))}
        </ul>
      )}
      <form onSubmit={add} noValidate autoComplete="off" className="max-w-xl">
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label="Full name" hint="As it is on the statements.">
            <input ref={nameField} className="input w-full" autoComplete="off" maxLength={200} value={name} onChange={(e) => setName(e.target.value)} />
          </Field>
          <Field label="PAN" hint="Tells whose a statement is. Kept on this computer.">
            <input className="input w-full uppercase" autoComplete="off" autoCapitalize="characters" spellCheck={false} maxLength={10} value={pan} onChange={(e) => setPan(e.target.value)} />
          </Field>
        </div>
        {problem && <p role="alert" className="mt-4 text-loss">{problem}</p>}
        <button className="ctl ctl-main mt-5" disabled={busy}>{busy ? 'Adding…' : 'Add person'}</button>
      </form>
    </>
  )
}
