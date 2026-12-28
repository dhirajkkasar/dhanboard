/** The mark: a D of four bars, one for each asset class. The same shape is in public/favicon.svg and docs/images. */
export function Logo({ className }: { className?: string }) {
  return (
    <svg aria-hidden viewBox="8 8 46 48" className={className}>
      <path fill="currentColor" d="M8 8H30A24 24 0 0 1 48.73 17H8ZM8 34H53.92A24 24 0 0 1 51.33 43H8ZM8 47H48.73A24 24 0 0 1 30 56H8Z" />
      <path className="fill-gold" d="M8 21H51.33A24 24 0 0 1 53.92 30H8Z" />
    </svg>
  )
}
