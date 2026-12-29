// The first-time setup, done once and open again at any time from the Imports page.
import { Link } from '@/components/ui/Link'
import { AddStatements } from '@/components/domain/AddStatements'
import { People } from '@/components/domain/People'
import { useMembers } from '@/state/members'

export default function SetupPage() {
  const { members } = useMembers()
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
        <>
          <section className="mt-12" aria-labelledby="setup-files">
            <h2 id="setup-files" className="mb-2">Bring in past statements</h2>
            <p className="mb-5 max-w-2xl text-secondary">
              Download each statement from its first day to today, not only the latest month: gains, losses and tax are worked out from
              what you paid. Choose the PDF or CSV files as the provider gives them. You see what each would add before it is saved,
              and a file added twice counts once.
            </p>
            <AddStatements />
          </section>
          <section className="mt-12 max-w-2xl" aria-labelledby="setup-email">
            <h2 id="setup-email" className="mb-2">From now on, by email</h2>
            <p className="text-secondary">
              New statements can come by themselves each month. <Link href="/imports/mailbox" className="lnk">Set up statements by email</Link>
            </p>
          </section>
        </>
      )}
    </div>
  )
}
