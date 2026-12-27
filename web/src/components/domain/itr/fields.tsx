import { Said } from '@/components/ui/Said'
import { ReactNode } from 'react'
import { Column, STATE_OPTIONS, num } from '@/lib/itr'
import { Field } from '@/components/ui/Field'

interface InputProps { label: string; value: string | number | null | undefined; onChange: (value: string) => void; type?: string; hint?: string }

export function Input({ label, value, onChange, type = 'number', hint }: InputProps) {
  return (
    <Field label={label} hint={hint}>
      <input className={type === 'number' ? 'input amount' : 'input'} type={type} step={type === 'number' ? 'any' : undefined}
        // A password box keeps the Aadhaar number out of view; the browser is told not to offer to save it.
        autoComplete={type === 'password' ? 'new-password' : 'off'} value={value ?? ''} onChange={(e) => onChange(e.target.value)} />
    </Field>
  )
}

export function Choice({ label, value, options, onChange }: { label: string; value: string; options: [string, string][]; onChange: (v: string) => void }) {
  return (
    <Field label={label}>
      <select className="input" value={value} onChange={(e) => onChange(e.target.value)}>
        {options.map(([v, text]) => <option key={v} value={v}>{text}</option>)}
      </select>
    </Field>
  )
}

export const StateField = ({ value, onChange }: { value?: string; onChange: (v: string) => void }) =>
  <Choice label="State" value={value ?? ''} options={STATE_OPTIONS} onChange={onChange} />

export const Fields = ({ children }: { children: ReactNode }) => <div className="grid gap-4 sm:grid-cols-2">{children}</div>

/** One line that opens into its boxes: what it is, where the figure came from, and the figure. */
export function Part({ title, note, value, open = false, children }: { title: string; note?: string; value?: ReactNode; open?: boolean; children: ReactNode }) {
  return (
    <details open={open} className="border-t border-border">
      <summary className="flex list-none items-baseline justify-between gap-4 py-3.5 hover:bg-soft/50">
        <span className="flex items-baseline gap-2.5"><span className="chev" aria-hidden />
          <span><b className="font-medium">{title}</b>{note && <span className="block text-sm text-secondary">{note}</span>}</span>
        </span>
        {value !== undefined && <span className="whitespace-nowrap">{value}</span>}
      </summary>
      <div className="space-y-5 pb-7 pl-[18px] pt-2">{children}</div>
    </details>
  )
}

/** An add/remove list of small records. */
export function RowsEditor<T extends object>({ columns, rows, blank, addText, onChange }: {
  columns: Column<T>[]; rows: T[]; blank: T; addText: string; onChange: (rows: T[]) => void
}) {
  const set = (i: number, key: string, value: string | number) => onChange(rows.map((r, j) => (j === i ? { ...r, [key]: value } : r)))
  return (
    <div className="space-y-5">
      {rows.map((r, i) => (
        <div key={i} className="rounded-xl border border-border bg-card p-4">
          <Fields>
            {columns.map((c) => (c.options
              ? <Choice key={c.key} label={c.text} value={String(r[c.key] ?? c.options[0][0])} options={c.options} onChange={(v) => set(i, c.key, v)} />
              : <Input key={c.key} label={c.text} type={c.type} value={r[c.key] as string | number | undefined} onChange={(v) => set(i, c.key, c.type ? v : num(v))} />
            ))}
          </Fields>
          <button type="button" className="lnk mt-3" onClick={() => onChange(rows.filter((_, j) => j !== i))}>Remove</button>
        </div>
      ))}
      <button type="button" className="ctl" onClick={() => onChange([...rows, blank])}>{addText}</button>
    </div>
  )
}

/** A button that opens the file picker. */
export function FileButton({ text, accept, multiple = false, disabled, onFiles }: {
  text: string; accept: string; multiple?: boolean; disabled: boolean; onFiles: (files: File[]) => void
}) {
  return (
    <label className={`ctl focus-within:outline-2 focus-within:outline-offset-2 focus-within:outline-accent ${disabled ? 'opacity-50' : 'cursor-pointer'}`}>
      {text}
      <input type="file" className="sr-only" accept={accept} multiple={multiple} disabled={disabled} onChange={(e) => {
        const files = Array.from(e.target.files ?? [])
        e.target.value = ''
        if (files.length) onFiles(files)
      }} />
    </label>
  )
}

export function Notes({ items }: { items: string[] }) {
  if (items.length === 0) return null
  return <ul role="status" className="space-y-1 rounded-xl border border-border bg-card p-4 text-sm">{items.map((n, i) => <li key={i}><Said text={n} /></li>)}</ul>
}
