// What each change from the server makes stale. A query's key starts with the area of data
// it reads; a change to an area marks every query that reads it, or something built from it.

/** Areas of data a screen reads, as the first part of its query key. */
export type Area =
  | 'members' | 'meta' | 'portfolio' | 'holdings' | 'assets' | 'goals' | 'family-info' | 'snapshots'
  | 'tax' | 'imports' | 'inbox' | 'itr' | 'setup'

const ALL: readonly Area[] = ['members', 'meta', 'portfolio', 'holdings', 'assets', 'goals', 'family-info', 'snapshots', 'tax', 'imports', 'inbox', 'itr', 'setup']
const FIGURES: readonly Area[] = ['portfolio', 'holdings', 'assets', 'goals', 'snapshots', 'tax']

/**
 * The areas a call that changes data touches, from its path, as the server names them in its
 * events (crates/dhan-api/src/routes/mod.rs, `areas`). Calls that only read name none.
 */
export function areasOfChange(path: string): string[] {
  const [route, query = ''] = path.replace(/^\/api\//, '').replace(/^\//, '').split('?')
  const first = route.split('/')[0]
  const dryRun = query.split('&').some((p) => p === 'dry_run=true' || p === 'dry_run=1')
  if (route === 'imports/preview' || route === 'imports/files' || route === 'inbox/test' || (route === 'inbox/check' && dryRun)) return []
  switch (first) {
    case 'corp-actions': return ['assets']
    case 'imports': return ['imports', 'assets']
    case 'inbox': return ['inbox', 'assets']
    case 'itr': return ['itr', 'tax']
    case '': return []
    default: return [first]
  }
}

/** The query areas to load again after the server says `area` changed. */
export function staleAfter(area: string): readonly Area[] {
  switch (area) {
    case 'members':
    case 'all':
      return ALL
    case 'assets':
      // A holding settles what the setup still misses.
      return [...FIGURES, 'setup']
    case 'prices':
      // The header's status says when prices were last updated.
      return [...FIGURES, 'inbox']
    case 'portfolio':
      return ['portfolio', 'holdings']
    case 'goals':
      // A holding's page names the goals it counts towards.
      return ['goals', 'portfolio', 'assets']
    case 'tax':
      // Payments and income typed in feed the return.
      return ['tax', 'itr']
    case 'imports':
      return ['imports', 'inbox']
    case 'inbox':
      return ['inbox', 'imports']
    case 'itr':
      return ['itr', 'tax']
    case 'family-info':
    case 'snapshots':
    case 'setup':
      return [area]
    default:
      // A change this page does not know: load everything rather than show old figures.
      return ALL
  }
}
