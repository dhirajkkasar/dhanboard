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
