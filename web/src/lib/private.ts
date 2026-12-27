import { formatINR, formatINR2, formatINRShort, withSign } from '@/lib/format'

export const MASK = '•••••'
const masked = () => MASK

// A rupee amount in a sentence: its sign, digits and any unit (L, Cr, lakh) go together.
const AMOUNT = /[-+\u2212]?(₹|\bRs\.?|\bINR)\s*[-+\u2212]?\s*(?:\d+(?:,\d+)*(?:\.\d+)?|\.\d+)(?:\s?(?:L|Cr|K|lakhs?|crores?)\b)?/gi

/** Amounts written in a sentence from the server, with their digits hidden. */
export const maskAmounts = (text: string): string => text.replace(AMOUNT, `$1 ${MASK}`)

/** Rupee formatters, as dots while amounts are hidden. */
export function moneyFormatters(isPrivate: boolean) {
  if (isPrivate) {
    return { formatINR: masked, formatINR2: masked, short: masked, signed: masked, signedShort: masked, hideAmounts: maskAmounts }
  }
  return {
    formatINR,
    formatINR2,
    short: formatINRShort,
    signed: (n: number) => withSign(n, formatINR),
    signedShort: (n: number) => withSign(n, formatINRShort),
    hideAmounts: (text: string) => text, // for sentences from the server that may name an amount
  }
}

export type Money = ReturnType<typeof moneyFormatters>
