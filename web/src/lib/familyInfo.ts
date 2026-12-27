import type { FamilyCard, MissingFamilyCard } from '@/api/types'
import { CARD_KINDS } from '@/lib/familyInfoLabels'

const DATE = /\b\d{1,2}[/-]\d{1,2}[/-]\d{2,4}\b|\b\d{4}-\d{2}-\d{2}\b/g

/** Text with every digit hidden, for private mode: card details hold amounts, dates and numbers. */
export const maskDigits = (text: string): string => text.replace(/\d/g, '•')

export const isLink = (value: string) => /^https?:\/\/\S+$/i.test(value.trim())

/** Numbers and sign-in names: hidden until asked for, and worth copying. */
export function isIdentifier(name: string, value: string): boolean {
  if (isLink(value)) return false
  return /\d{4}/.test(value.replace(DATE, '').replace(/[\s-]/g, '')) || /\S@\S/.test(value) || /login|user ?id|last 4/i.test(name)
}

/** Usual fields this card does not have yet. "Customer ID / Login" counts as having "Customer ID". */
export function missingFields(card: FamilyCard): string[] {
  const written = Object.entries(card.fields ?? {})
    .filter(([, value]) => String(value).trim())
    .map(([name]) => name.toLowerCase())
  return CARD_KINDS[card.category].fields.filter((f) => !written.some((w) => w.includes(f.toLowerCase())))
}

/** Hidden numbers are not searched: a card found by one would give it away. */
export function matchesSearch(card: FamilyCard, owner: string, query: string, isPrivate = false): boolean {
  const all = [card.label, owner, CARD_KINDS[card.category].label, card.notes ?? '',
    ...Object.entries(card.fields ?? {}).flatMap(([name, value]) => (isIdentifier(name, String(value)) ? [name] : [name, String(value)]))].join(' ')
  // In private mode no digit is searched either: a card found by one would give it away.
  const text = (isPrivate ? maskDigits(all) : all).toLowerCase()
  return query.toLowerCase().split(/\s+/).every((word) => text.includes(word))
}

/** How to start a card for a holding: named after it, except shares, which go on a card named after their broker. */
export function startCard(gap: MissingFamilyCard) {
  const share = gap.category === 'ACCOUNT' && !CARD_KINDS.ACCOUNT.names.includes(gap.holding)
  return {
    category: gap.category,
    member_id: gap.member_id,
    ...(share ? { fields: { Holds: gap.holding } } : { label: gap.holding }),
  }
}

/** The first details that may be read by anyone looking over a shoulder, for the closed card. */
export function cardSummary(card: FamilyCard): string {
  const open = Object.entries(card.fields ?? {}).filter(([name, value]) => String(value).trim() && !isIdentifier(name, String(value)) && !isLink(String(value)))
  return open.slice(0, 2).map(([, value]) => String(value)).join(', ')
}
