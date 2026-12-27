// What each change from the server makes stale. A query's key starts with the area of data
// it reads; a change to an area marks every query that reads it, or something built from it.

/** Areas of data a screen reads, as the first part of its query key. */
export type Area =
  | 'members' | 'meta' | 'portfolio' | 'holdings' | 'assets' | 'goals' | 'family-info' | 'snapshots'
  | 'tax' | 'imports' | 'inbox' | 'itr'

const ALL: readonly Area[] = ['members', 'meta', 'portfolio', 'holdings', 'assets', 'goals', 'family-info', 'snapshots', 'tax', 'imports', 'inbox', 'itr']
const FIGURES: readonly Area[] = ['portfolio', 'holdings', 'assets', 'goals', 'snapshots', 'tax']

/** The query areas to load again after the server says `area` changed. */
export function staleAfter(area: string): readonly Area[] {
  switch (area) {
    case 'members':
    case 'all':
      return ALL
    case 'assets':
      return FIGURES
    case 'prices':
      // The header's status says when prices were last updated.
      return [...FIGURES, 'inbox']
    case 'portfolio':
      return ['portfolio', 'holdings']
    case 'goals':
      // A holding's page names the goals it counts towards.
      return ['goals', 'portfolio', 'assets']
    case 'tax':
      return ['tax']
    case 'imports':
      return ['imports', 'inbox']
    case 'inbox':
      return ['inbox', 'imports']
    case 'itr':
      return ['itr', 'tax']
    case 'family-info':
    case 'snapshots':
      return [area]
    default:
      // A change this page does not know: load everything rather than show old figures.
      return ALL
  }
}
