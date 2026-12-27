/** Financial years as the API labels them: "2026-27" runs from 1 April 2026 to 31 March 2027. */
export const fyLabel = (startYear: number): string => `${startYear}-${String(startYear + 1).slice(-2)}`

const startOf = (d: Date) => (d.getMonth() >= 3 ? d.getFullYear() : d.getFullYear() - 1)

/** The year that a day falls in. */
export const fyOf = (d: Date): string => fyLabel(startOf(d))
export const currentFy = (today = new Date()): string => fyOf(today)
export const lastCompletedFy = (today = new Date()): string => fyLabel(startOf(today) - 1)

/** 1 April that starts a year, as an ISO date. */
export const fyStart = (fy: string): string => `${Number(fy.slice(0, 4))}-04-01`
/** 31 March that ends a year, as an ISO date. */
export const fyEnd = (fy: string): string => `${Number(fy.slice(0, 4)) + 1}-03-31`

/** A label the API would give: four digits, a dash, the next year's last two digits. */
export const isFy = (s: string): boolean => {
  const m = /^(\d{4})-(\d{2})$/.exec(s)
  return m !== null && (Number(m[1]) + 1) % 100 === Number(m[2])
}
