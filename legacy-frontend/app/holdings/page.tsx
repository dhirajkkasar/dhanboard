import { Suspense } from 'react'
import { HoldingsView } from '@/components/domain/HoldingsView'

export default function Page() {
  return <Suspense><HoldingsView /></Suspense>
}
