/** An ID from the address, or null when it is missing or not one. */
export const positiveInt = (raw: string | null): number | null => (raw && /^[1-9]\d*$/.test(raw) ? Number(raw) : null)
