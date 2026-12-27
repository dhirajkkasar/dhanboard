import { describe, expect, it } from 'vitest'
import { selection } from '@/state/members'
import type { Member } from '@/api/types'

const people: Member[] = [
  { id: 1, pan: 'ABCPE1234F', name: 'Asha', is_default: true, created_at: '2026-12-20T09:30:00' },
  { id: 2, pan: 'ABCPB0002B', name: 'Ravi', is_default: false, created_at: '2026-12-20T09:30:00' },
]

describe('whose holdings', () => {
  it('is everyone at first', () => expect(selection(people, null)).toEqual([1, 2]))
  it('keeps a stored choice', () => expect(selection(people, [2])).toEqual([2]))
  it('drops members that are gone, and repeats', () => expect(selection(people, [9, 2, 2])).toEqual([2]))
  it('is everyone when nothing of the choice is left', () => expect(selection(people, [9])).toEqual([1, 2]))
})
