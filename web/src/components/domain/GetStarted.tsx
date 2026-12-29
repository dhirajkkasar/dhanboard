// The overview of a household with nothing saved yet: try the made-up demo, or add your own.
import { useState } from 'react'
import { demo } from '@/api/demo'
import { api } from '@/api/endpoints'
import { Link } from '@/components/ui/Link'
import { openAfresh } from '@/lib/page'

export function GetStarted() {
  const [starting, setStarting] = useState(false)
  const [problem, setProblem] = useState<string | null>(null)
  async function tryDemo() {
    setStarting(true)
    setProblem(null)
    try {
      await api.startDemo()
      demo.enter()
      openAfresh()
    } catch (e) {
      setProblem((e as Error).message)
      setStarting(false)
    }
  }
  return (
    <section className="mt-12">
      <h2 className="mb-4">Get started</h2>
      <div className="grid gap-4 min-[821px]:grid-cols-2">
        <div className="min-w-0 rounded-xl border border-border bg-card px-5 py-4">
          <h3 className="text-xl">Add your data</h3>
          <p className="mt-2 text-secondary">
            Add the people in your household and bring in what they own. It is done once; after that, statements can come
            by email.
          </p>
          <p className="mt-4"><Link href="/setup" className="ctl ctl-main inline-flex">Start the setup</Link></p>
        </div>
        <div className="min-w-0 rounded-xl border border-border bg-card px-5 py-4">
          <h3 className="text-xl">Try the demo</h3>
          <p className="mt-2 text-secondary">
            Look around with a made-up household first. It is kept apart from your own data, and you can leave it at any time.
          </p>
          <p className="mt-4"><button type="button" className="ctl" disabled={starting} onClick={() => void tryDemo()}>{starting ? 'Starting the demo…' : 'Try the demo'}</button></p>
          {problem && <p role="alert" className="mt-3 text-loss">{problem}</p>}
        </div>
      </div>
    </section>
  )
}
