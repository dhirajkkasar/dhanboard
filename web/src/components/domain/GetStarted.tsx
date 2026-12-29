// The overview of a household with nothing saved yet: try the made-up demo, or add your own.
// The commands are written as they are typed on the system the server runs on.
import { Command } from '@/components/ui/Command'
import { Link } from '@/components/ui/Link'
import { useServerSystem } from '@/hooks/data'

const UNIX = {
  terminal: 'a terminal',
  demo: './dhan demo demo.db',
  serveDemo: 'DHANBOARD_DB=demo.db INBOX_SYNC_ENABLED=0 ./dhanboard-server',
}

const WINDOWS = {
  terminal: 'PowerShell',
  demo: '.\\dhan.exe demo demo.db',
  serveDemo: '$env:DHANBOARD_DB = "demo.db"; $env:INBOX_SYNC_ENABLED = "0"; .\\dhanboard-server.exe',
}

export function GetStarted() {
  const c = useServerSystem() === 'windows' ? WINDOWS : UNIX
  return (
    <section className="mt-12">
      <h2 className="mb-4">Get started</h2>
      <div className="grid gap-4 min-[821px]:grid-cols-2">
        <div className="min-w-0 rounded-xl border border-border bg-card px-5 py-4">
          <h3 className="text-xl">Try the demo</h3>
          <p className="mt-2 text-secondary">
            See Dhanboard with a made-up household first. Stop the server, then run these in {c.terminal} in the
            Dhanboard folder:
          </p>
          <Command>{c.demo}</Command>
          <Command>{c.serveDemo}</Command>
          <p className="mt-2 text-sm text-secondary">
            The demo is kept in demo.db, and the mailbox is not read for it. To come back to your own data, start the server as before.
          </p>
        </div>
        <div className="min-w-0 rounded-xl border border-border bg-card px-5 py-4">
          <h3 className="text-xl">Add your data</h3>
          <p className="mt-2 text-secondary">
            Add the people in your household and bring in what they own. It is done once; after that, statements can come
            by email.
          </p>
          <p className="mt-4"><Link href="/setup" className="ctl ctl-main inline-flex">Start the setup</Link></p>
        </div>
      </div>
    </section>
  )
}
