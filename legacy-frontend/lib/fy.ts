/** Financial years as the API labels them: "2026-27" runs from 1 April 2026 to 31 March 2027. */
export const fyLabel = (startYear: number): string => `${startYear}-${String(startYear + 1).slice(-2)}`

const startOf = (d: Date) => (d.getMonth() >= 3 ? d.getFullYear() : d.getFullYear() - 1)
export const currentFy = (): string => fyLabel(startOf(new Date()))
export const lastCompletedFy = (): string => fyLabel(startOf(new Date()) - 1)

/** 31 March that ends a year, as an ISO date. */
export const fyEnd = (fy: string): string => `${Number(fy.slice(0, 4)) + 1}-03-31`
