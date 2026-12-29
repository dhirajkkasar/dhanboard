// The first-time setup, done once and open again at any time from the Imports page.
import { Command } from '@/components/ui/Command'
import { Link } from '@/components/ui/Link'
import { People } from '@/components/domain/People'
import { useServerSystem } from '@/hooks/data'
import { useMembers } from '@/state/members'

export default function SetupPage() {
  const { members } = useMembers()
  const windows = useServerSystem() === 'windows'
  return (
    <div className="wrap pt-8">
      <h1>Set up Dhanboard</h1>
      <section className="mt-8" aria-labelledby="setup-people">
        <h2 id="setup-people" className="mb-2">Who is in your household?</h2>
        <p className="mb-5 max-w-2xl text-secondary">
          Add everyone whose investments you want to see, starting with yourself. You can add more people later.
        </p>
        <People />
      </section>
      {members.length > 0 && (
        <section className="mt-12 max-w-2xl" aria-labelledby="setup-next">
          <h2 id="setup-next" className="mb-2">Next</h2>
          <p className="text-secondary">
            Bring in the statements you already have. With the server running, run this in {windows ? 'PowerShell' : 'a terminal'} in
            the Dhanboard folder:
          </p>
          <Command>{windows ? '.\\dhan.exe quick-start' : './dhan quick-start'}</Command>
          <p className="mt-4 text-secondary">
            Then let the new ones come by themselves: <Link href="/imports/mailbox" className="lnk">Set up statements by email</Link>
          </p>
        </section>
      )}
    </div>
  )
}
