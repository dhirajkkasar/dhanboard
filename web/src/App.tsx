import type { ReactNode } from 'react'
import { QueryClientProvider, type QueryClient } from '@tanstack/react-query'
import { RouterProvider } from '@tanstack/react-router'
import { PrefsProvider } from '@/state/prefs'
import { MembersProvider } from '@/state/members'
import { TokenProvider } from '@/state/token'
import { router as appRouter } from '@/router'

/** What every screen needs around it. */
export function Providers({ client, children }: { client: QueryClient; children: ReactNode }) {
  return (
    <QueryClientProvider client={client}>
      <TokenProvider>
        <PrefsProvider>
          <MembersProvider>{children}</MembersProvider>
        </PrefsProvider>
      </TokenProvider>
    </QueryClientProvider>
  )
}

export function App({ client, router = appRouter }: { client: QueryClient; router?: typeof appRouter }) {
  return (
    <Providers client={client}>
      <RouterProvider router={router} />
    </Providers>
  )
}
