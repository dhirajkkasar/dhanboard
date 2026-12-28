/** A command to type in a terminal, shown on its own line as it is typed. */
export function Command({ children }: { children: string }) {
  return <code className="cmd mt-2">{children}</code>
}
