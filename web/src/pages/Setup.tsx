// The first-time setup, done once and open again at any time from the Imports page.
import { Link } from '@/components/ui/Link'
import { AddByHand } from '@/components/domain/AddByHand'
import { useImports } from '@/hooks/data'
import { DematGaps } from '@/components/domain/DematGaps'
import { AddStatements } from '@/components/domain/AddStatements'
import { SkipSetup } from '@/components/domain/SkipSetup'
import { WhatToBring } from '@/components/domain/WhatToBring'
import { WhatYouOwn } from '@/components/domain/WhatYouOwn'
import { People } from '@/components/domain/People'
import { useMembers } from '@/state/members'

export default function SetupPage() {
  const { members } = useMembers()
  const { recentFiles } = useImports()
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
          <section className="mt-12" aria-labelledby="setup-own">
            <h2 id="setup-own" className="mb-2">What do you own?</h2>
            <p className="mb-5 max-w-2xl text-secondary">Tick everything each person has, even if you sold all of it: past sales matter for tax.</p>
            <WhatYouOwn />
          </section>
          <section className="mt-12" aria-labelledby="setup-files">
            <h2 id="setup-files" className="mb-2">Bring in past statements</h2>
            <p className="mb-5 max-w-2xl text-secondary">
              Download these statements. Get every year since you began, not only the latest:
              tax and returns are worked out from what you first paid.
            </p>
            <WhatToBring />
            <h3 id="setup-add" className="mb-2 mt-8">Add the files</h3>
            <p className="mb-5 max-w-2xl text-secondary">
              Choose them all together or a few at a time, oldest first. You see what each one adds before you save it. Adding the same file
              twice does no harm.
            </p>
            <AddStatements />
            <DematGaps files={recentFiles} />
          </section>
          <section className="mt-12" aria-labelledby="setup-typed">
            <h2 id="setup-typed" className="mb-2">Property and physical gold</h2>
            <p className="mb-5 max-w-2xl text-secondary">No statement has these, so type them in if you own any.</p>
            <AddByHand />
          </section>
          <section className="mt-12 max-w-2xl" aria-labelledby="setup-email">
            <h2 id="setup-email" className="mb-2">From now on, by email</h2>
            <p className="text-secondary">
              New statements can come by themselves each month. <Link href="/imports/mailbox" className="lnk">Set up statements by email</Link>
            </p>
          </section>
          <section className="mt-12" aria-label="Finish the setup"><SkipSetup /></section>
        </>
      )}
    </div>
  )
}
