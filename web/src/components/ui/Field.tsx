import { ReactNode } from 'react'

export function Field({ label, hint, className = '', children }: { label: string; hint?: string; className?: string; children: ReactNode }) {
  return (
    <label className={`block ${className}`}>
      <span className="mb-1.5 block text-sm text-secondary">{label}</span>
      {children}
      {hint && <span className="mt-1 block text-sm text-secondary">{hint}</span>}
    </label>
  )
}
