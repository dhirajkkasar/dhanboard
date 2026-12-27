/** An ID from the address, or null when it is missing or not one. */
export const positiveInt = (raw: string | null | undefined): number | null =>
  raw && /^[1-9]\d{0,15}$/.test(raw) && Number.isSafeInteger(Number(raw)) ? Number(raw) : null
