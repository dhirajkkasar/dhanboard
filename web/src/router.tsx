import { createRootRoute, createRoute, createRouter, lazyRouteComponent, redirect, type RouterHistory } from '@tanstack/react-router'
// Screens other than the overview and holdings load when first opened.
import { Layout } from '@/components/layout/Layout'
import { NotFound } from '@/pages/NotFound'
import OverviewPage from '@/pages/Overview'
import { HoldingsView } from '@/components/domain/HoldingsView'
import { HOLDING_TYPES, holdingsHref, TYPE_OF_PAGE } from '@/lib/labels'
import { positiveInt } from '@/lib/params'
import type { AssetType } from '@/api/types'

const root = createRootRoute({ component: Layout, notFoundComponent: NotFound })

/** ?type= of Holdings: one of its headings, or none. */
export const holdingsSearch = (search: Record<string, unknown>): { type?: AssetType } => {
  const type = search.type
  return typeof type === 'string' && HOLDING_TYPES.some((t) => t.key === type) ? { type: type as AssetType } : {}
}

/** ?id= of a detail page: an ID, or none. */
export const idSearch = (search: Record<string, unknown>): { id?: number } => {
  const id = positiveInt(search.id === undefined || search.id === null ? null : String(search.id))
  return id === null ? {} : { id }
}

const holdings = createRoute({ getParentRoute: () => root, path: '/holdings', validateSearch: holdingsSearch, component: HoldingsView })

// The addresses of single asset types open Holdings with that type, as they did before.
const typePages = Object.entries(TYPE_OF_PAGE).map(([path, type]) =>
  createRoute({
    getParentRoute: () => root,
    path,
    beforeLoad: () => {
      throw redirect({ href: holdingsHref(type), replace: true })
    },
  }),
)

const tree = root.addChildren([
  createRoute({ getParentRoute: () => root, path: '/', component: OverviewPage }),
  holdings,
  createRoute({ getParentRoute: () => root, path: '/assets/detail', validateSearch: idSearch, component: lazyRouteComponent(() => import('@/pages/AssetDetail')) }),
  createRoute({ getParentRoute: () => root, path: '/goals', component: lazyRouteComponent(() => import('@/pages/Goals')) }),
  createRoute({ getParentRoute: () => root, path: '/goals/retirement', component: lazyRouteComponent(() => import('@/pages/Retirement')) }),
  createRoute({ getParentRoute: () => root, path: '/goals/detail', validateSearch: idSearch, component: lazyRouteComponent(() => import('@/pages/GoalDetail')) }),
  createRoute({ getParentRoute: () => root, path: '/tax', component: lazyRouteComponent(() => import('@/pages/Tax')) }),
  createRoute({ getParentRoute: () => root, path: '/itr', component: lazyRouteComponent(() => import('@/pages/Itr')) }),
  createRoute({ getParentRoute: () => root, path: '/personal-info', component: lazyRouteComponent(() => import('@/pages/FamilyInfo')) }),
  createRoute({ getParentRoute: () => root, path: '/imports', component: lazyRouteComponent(() => import('@/pages/Imports')) }),
  createRoute({ getParentRoute: () => root, path: '/imports/backup', component: lazyRouteComponent(() => import('@/pages/Backup')) }),
  createRoute({ getParentRoute: () => root, path: '/imports/mailbox', component: lazyRouteComponent(() => import('@/pages/Mailbox')) }),
  createRoute({ getParentRoute: () => root, path: '/setup', component: lazyRouteComponent(() => import('@/pages/Setup')) }),
  ...typePages,
])

/** The app's router; tests give it a history in memory. */
export const makeRouter = (history?: RouterHistory) => createRouter({ routeTree: tree, defaultPreload: 'intent', history })

export const router = makeRouter()

declare module '@tanstack/react-router' {
  interface Register {
    router: typeof router
  }
}
