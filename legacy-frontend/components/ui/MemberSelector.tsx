'use client'
import { useMembers } from '@/context/MemberContext'
import { usePopover } from '@/components/ui/usePopover'

/** Whose holdings the page shows. */
export default function MemberSelector() {
  const { members, selectedMemberIds, setSelectedMemberIds, loading } = useMembers()
  const { open, setOpen, ref } = usePopover()
  if (loading || members.length < 2) return null

  const everyone = selectedMemberIds.length === members.length
  const label = everyone ? 'Everyone'
    : selectedMemberIds.length === 1 ? members.find((m) => m.id === selectedMemberIds[0])?.name ?? 'Choose'
    : `${selectedMemberIds.length} people`
  const all = () => setSelectedMemberIds(members.map((m) => m.id))

  function toggle(id: number) {
    const next = selectedMemberIds.includes(id) ? selectedMemberIds.filter((x) => x !== id) : [...selectedMemberIds, id]
    if (next.length === 0) all()
    else setSelectedMemberIds(next)
  }

  return (
    <div ref={ref} className="relative">
      <button onClick={() => setOpen(!open)} aria-expanded={open} aria-label={`Whose holdings: ${label}`} className="ctl max-w-40">
        <span className="truncate">{label}</span><span className="chev chev-down" aria-hidden />
      </button>
      {open && (
        <div className="absolute right-0 z-50 mt-2 w-72 rounded-xl border border-border bg-card p-2 shadow-lg">
          <button onClick={() => { all(); setOpen(false) }} className="flex w-full items-center rounded-lg px-3 py-2.5 text-left font-medium hover:bg-soft">
            Everyone
          </button>
          {members.map((m) => (
            <div key={m.id} className="flex items-center rounded-lg hover:bg-soft">
              <label className="flex min-w-0 flex-1 cursor-pointer items-center gap-3 px-3 py-2.5">
                <input type="checkbox" className="size-4 accent-gold" checked={selectedMemberIds.includes(m.id)} onChange={() => toggle(m.id)} />
                <span className="truncate">{m.name}</span>
              </label>
              <button className="lnk px-3 py-2 text-sm" aria-label={`Only ${m.name}`}
                onClick={() => { setSelectedMemberIds([m.id]); setOpen(false) }}>Only</button>
            </div>
          ))}
        </div>
      )}
    </div>
  )
}
