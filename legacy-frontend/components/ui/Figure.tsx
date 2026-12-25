import { ReactNode } from 'react'

/** A label above a figure. `tip` explains the term on hover and to screen readers. */
export function Figure({ label, tip, tone = '', children }: { label: string; tip?: string; tone?: string; children: ReactNode }) {
  return (
    <div>
      <p className="text-sm text-secondary">
        {tip ? <abbr title={tip} className="cursor-help underline decoration-dotted underline-offset-4">{label}</abbr> : label}
      </p>
      <p className={`text-[19px] font-semibold ${tone}`}>{children}</p>
    </div>
  )
}

export const tone = (n: number | null | undefined) => (!n ? '' : n < 0 ? 'text-loss' : 'text-gain')
