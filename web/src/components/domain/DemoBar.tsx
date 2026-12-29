// Said on every screen of the demo, with the way back to the person's own data.
import { demo } from '@/api/demo'
import { openAfresh } from '@/lib/page'

export function DemoBar() {
  if (!demo.on()) return null
  const leave = () => {
    demo.leave()
    openAfresh()
  }
  return (
    <div role="region" aria-label="Demo" className="border-b border-warn/40 bg-gold-subtle">
      <div className="wrap flex flex-wrap items-center justify-between gap-x-4 gap-y-2 py-2.5">
        <p><b className="font-medium">This is the demo.</b> The household is made up. Change anything you like: nothing is kept, and your own data is not touched.</p>
        <button type="button" className="ctl" onClick={leave}>Leave the demo</button>
      </div>
    </div>
  )
}
