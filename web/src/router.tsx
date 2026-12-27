import { createRootRoute, createRoute, createRouter, redirect, type RouterHistory } from '@tanstack/react-router'
import { Layout } from '@/components/layout/Layout'
import { NotFound, Soon } from '@/pages/Soon'
import OverviewPage from '@/pages/Overview'
import AssetDetailPage from '@/pages/AssetDetail'
import GoalsPage from '@/pages/Goals'
import GoalDetailPage from '@/pages/GoalDetail'
import FamilyInfoPage from '@/pages/FamilyInfo'
import TaxPage from '@/pages/Tax'
import ImportsPage from '@/pages/Imports'
import { HoldingsView } from '@/components/domain/HoldingsView'
import { HOLDING_TYPES, holdingsHref, TYPE_OF_PAGE } from '@/lib/labels'
import { positiveInt } from '@/lib/params'
import type { AssetType } from '@/api/types'

const root = createRootRoute({ component: Layout, notFoundComponent: NotFound })

const page = <P extends string>(path: P, title: string) =>
  createRoute({ getParentRoute: () => root, path, component: () => <Soon title={title} /> })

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
  createRoute({ getParentRoute: () => root, path: '/assets/detail', validateSearch: idSearch, component: AssetDetailPage }),
  createRoute({ getParentRoute: () => root, path: '/goals', component: GoalsPage }),
  createRoute({ getParentRoute: () => root, path: '/goals/detail', validateSearch: idSearch, component: GoalDetailPage }),
  createRoute({ getParentRoute: () => root, path: '/tax', component: TaxPage }),
  page('/itr', 'Income tax return'),
  createRoute({ getParentRoute: () => root, path: '/personal-info', component: FamilyInfoPage }),
  createRoute({ getParentRoute: () => root, path: '/imports', component: ImportsPage }),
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
