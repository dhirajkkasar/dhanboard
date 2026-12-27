// Two choices kept in this browser: dark colours, and hiding amounts (private mode).
import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from 'react'
import { moneyFormatters, type Money } from '@/lib/private'

const DARK_KEY = 'darkMode'
const PRIVATE_KEY = 'privateMode'

const read = (key: string): boolean => {
  try {
    return localStorage.getItem(key) === 'true'
  } catch {
    return false
  }
}
const write = (key: string, value: boolean) => {
  try {
    localStorage.setItem(key, String(value))
  } catch {
    // Storage turned off: the choice lasts for this visit only.
  }
}

interface Prefs {
  isDark: boolean
  toggleDark: () => void
  isPrivate: boolean
  /** Showing amounts again asks first, so a glance over a shoulder needs a decision. */
  togglePrivate: () => void
}

const PrefsContext = createContext<Prefs | null>(null)

export function PrefsProvider({ children, confirm = (q: string) => window.confirm(q) }: { children: ReactNode; confirm?: (q: string) => boolean }) {
  const [isDark, setDark] = useState(() => read(DARK_KEY))
  const [isPrivate, setPrivate] = useState(() => read(PRIVATE_KEY))
  // Amounts typed into fields are dotted by the page's styles (styles.css, .input.amount).
  useEffect(() => {
    document.documentElement.classList.toggle('private', isPrivate)
  }, [isPrivate])

  const toggleDark = useCallback(() => {
    setDark((was) => {
      const next = !was
      write(DARK_KEY, next)
      document.documentElement.classList.toggle('dark', next)
      return next
    })
  }, [])

  const togglePrivate = useCallback(() => {
    if (isPrivate && !confirm('Exit private mode? Your portfolio values will be visible.')) return
    write(PRIVATE_KEY, !isPrivate)
    setPrivate(!isPrivate)
  }, [isPrivate, confirm])

  const value = useMemo(() => ({ isDark, toggleDark, isPrivate, togglePrivate }), [isDark, toggleDark, isPrivate, togglePrivate])
  return <PrefsContext.Provider value={value}>{children}</PrefsContext.Provider>
}

export function usePrefs(): Prefs {
  const prefs = useContext(PrefsContext)
  if (!prefs) throw new Error('usePrefs needs PrefsProvider')
  return prefs
}

/** Rupee formatters that show dots while amounts are hidden. */
export function useMoney(): Money {
  const { isPrivate } = usePrefs()
  return useMemo(() => moneyFormatters(isPrivate), [isPrivate])
}
