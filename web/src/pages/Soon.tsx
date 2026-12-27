/** A screen that is still being moved over from the old app. */
export function Soon({ title }: { title: string }) {
  return (
    <div className="wrap space-y-3 pt-10">
      <h1>{title}</h1>
      <p className="text-secondary">This screen is being rebuilt for Dhanboard and comes in a later step.</p>
    </div>
  )
}

export function NotFound() {
  return (
    <div className="wrap space-y-3 pt-10">
      <h1>Nothing here</h1>
      <p className="text-secondary">This address is not a page of Dhanboard.</p>
    </div>
  )
}
