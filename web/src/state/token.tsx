// When the server asks for its token, the screens make way for a field to give it.
import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { NEEDS_TOKEN, token } from '@/api/client'

interface TokenState {
  needed: boolean
  /** Shows the field: a call was refused for want of the token. */
  ask: () => void
}

const TokenContext = createContext<TokenState>({ needed: false, ask: () => {} })

export const useToken = () => useContext(TokenContext)

export function TokenProvider({ children }: { children: ReactNode }) {
  const [needed, setNeeded] = useState(false)
  const ask = useCallback(() => setNeeded(true), [])
  useEffect(() => {
    window.addEventListener(NEEDS_TOKEN, ask)
    return () => window.removeEventListener(NEEDS_TOKEN, ask)
  }, [ask])
  const value = useMemo(() => ({ needed, ask }), [needed, ask])
  return <TokenContext.Provider value={value}>{needed ? <TokenForm onDone={() => setNeeded(false)} /> : children}</TokenContext.Provider>
}

/** A token that can go in a header: printable ASCII, no spaces. */
export const sendable = (value: string): boolean => /^[\x21-\x7e]{1,4096}$/.test(value.trim())

function TokenForm({ onDone }: { onDone: () => void }) {
  const client = useQueryClient()
  const [value, setValue] = useState('')
  const hadOne = token.get() !== null
  return (
    <main className="wrap grid min-h-screen place-items-center">
      <form className="w-full max-w-md space-y-4 rounded-xl border border-border bg-card p-6"
        onSubmit={(e) => {
          e.preventDefault()
          if (!sendable(value)) return
          token.set(value)
          client.clear()
          onDone()
        }}>
        <h1>Dhanboard</h1>
        <p className="text-secondary">
          {hadOne ? 'The server did not accept that token.' : 'This server asks for its token.'} It is the API_TOKEN in the server&apos;s .env file.
          This tab keeps it until you close it.
        </p>
        <label className="block space-y-1">
          <span className="text-sm font-medium">Token</span>
          <input className="input" type="password" autoComplete="off" spellCheck={false} value={value} onChange={(e) => setValue(e.target.value)} autoFocus />
        </label>
        {value.trim() && !sendable(value) && <p className="text-sm text-loss">A token is letters, digits and signs, with no spaces inside.</p>}
        <button className="ctl ctl-main w-full" type="submit" disabled={!sendable(value)}>Open</button>
      </form>
    </main>
  )
}
