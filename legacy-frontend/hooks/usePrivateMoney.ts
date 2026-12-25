import { usePrivateMode } from '@/context/PrivateModeContext'
import { formatINR, formatINR2, formatINRShort, withSign } from '@/lib/formatters'

const MASK = '•••••'
const masked = () => MASK
const maskAmounts = (text: string) => text.replace(/(₹|\bRs\.?|\bINR)\s?[\d,]+(\.\d+)?/gi, `$1 ${MASK}`)

/** Rupee formatters that show dots while amounts are hidden. */
export function usePrivateMoney() {
  const { isPrivate } = usePrivateMode()
  if (isPrivate) return { formatINR: masked, formatINR2: masked, short: masked, signed: masked, signedShort: masked, hideAmounts: maskAmounts }
  return {
    formatINR,
    formatINR2,
    short: formatINRShort,
    signed: (n: number) => withSign(n, formatINR),
    signedShort: (n: number) => withSign(n, formatINRShort),
    hideAmounts: (text: string) => text,         // for sentences from the server that may name an amount
  }
}

export type Money = ReturnType<typeof usePrivateMoney>
