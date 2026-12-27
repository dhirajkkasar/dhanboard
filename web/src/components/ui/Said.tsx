import { usePrivateMoney } from '@/hooks/usePrivateMoney'

/** Text the server wrote, which may name an amount: its digits hidden in private mode. */
export function Said({ text }: { text: string }) {
  const { hideAmounts } = usePrivateMoney()
  return <>{hideAmounts(text)}</>
}
