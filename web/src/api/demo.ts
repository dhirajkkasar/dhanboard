// Whether this tab shows the demo: a made-up household the server keeps apart from the real
// one, under /api/demo. Kept for the tab only, so a new tab opens the person's own data.
const DEMO_KEY = 'dhanboard.demo'

export const demo = {
  on: (): boolean => {
    try {
      return sessionStorage.getItem(DEMO_KEY) === 'true'
    } catch {
      return false
    }
  },
  enter: () => sessionStorage.setItem(DEMO_KEY, 'true'),
  leave: () => sessionStorage.removeItem(DEMO_KEY),
}

/** Where calls go: the person's own data, or the demo's. */
export const base = (): string => (demo.on() ? '/api/demo' : '/api')
