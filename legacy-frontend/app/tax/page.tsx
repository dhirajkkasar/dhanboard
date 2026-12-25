'use client'
import { Suspense } from 'react'
import { useSearchParams } from 'next/navigation'
import { useTaxPerson } from '@/hooks/useTaxPerson'
import { SaveTaxView } from '@/components/domain/tax/SaveTaxView'
import { NoPerson, TaxHeader } from '@/components/domain/tax/TaxHeader'
import { YearView } from '@/components/domain/tax/YearView'
import { RowsSkeleton } from '@/components/ui/Skeleton'

function TaxContent() {
  const saving = useSearchParams().get('tab') === 'save'
  const { members, person, setPerson } = useTaxPerson()
  return (
    <>
      <TaxHeader tab={saving ? 'save' : 'year'} members={members} person={person} onPerson={setPerson} />
      {!person ? <NoPerson /> : saving ? <SaveTaxView key={person.id} memberId={person.id} /> : <YearView key={person.id} memberId={person.id} isHuf={person.pan?.[3]?.toUpperCase() === 'H'} />}
    </>
  )
}

export default function TaxPage() {
  return <div className="wrap pt-8"><Suspense fallback={<RowsSkeleton />}><TaxContent /></Suspense></div>
}
