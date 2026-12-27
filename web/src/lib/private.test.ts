import { describe, expect, it } from 'vitest'
import { MASK, maskAmounts, moneyFormatters } from '@/lib/private'
import { positiveInt } from '@/lib/params'
import { isAppPath } from '@/lib/nav'

describe('private mode', () => {
  it('hides every amount', () => {
    const m = moneyFormatters(true)
    for (const f of [m.formatINR, m.formatINR2, m.short, m.signed, m.signedShort]) expect(f(1_250_000)).toBe(MASK)
  })
  it('hides amounts in the server’s sentences', () => {
    expect(maskAmounts('Rs. 1,23,456.50 was deducted; ₹ 500 more and INR 7')).toBe(`Rs. ${MASK} was deducted; ₹ ${MASK} more and INR ${MASK}`)
    expect(maskAmounts('Folio 12345 is closed')).toBe('Folio 12345 is closed')
    expect(maskAmounts('the tracker would have Rs -500, the passbook Rs  1,200')).toBe(`the tracker would have Rs ${MASK}, the passbook Rs ${MASK}`)
    expect(maskAmounts('₹ \u2212500 and ₹.50')).toBe(`₹ ${MASK} and ₹ ${MASK}`)
    expect(maskAmounts('₹12.5 L, ₹4.67 Cr and ₹3 lakh left')).toBe(`₹ ${MASK}, ₹ ${MASK} and ₹ ${MASK} left`)
    expect(maskAmounts('₹500 left')).toBe(`₹ ${MASK} left`)
    // A loss and a gain look the same.
    expect(maskAmounts('\u2212₹12.5 L and +₹3 L')).toBe(`₹ ${MASK} and ₹ ${MASK}`)
  })
  it('shows amounts otherwise', () => {
    const m = moneyFormatters(false)
    expect(m.formatINR(1500)).toBe('₹1,500')
    expect(m.signedShort(1_250_000)).toBe('+₹12.5 L')
    expect(m.hideAmounts('₹ 500')).toBe('₹ 500')
  })
})

describe('IDs from the address', () => {
  it('takes a whole number above zero only', () => {
    expect(positiveInt('12')).toBe(12)
    for (const bad of [null, undefined, '', '0', '-1', '1.5', '01', '1e3', '99999999999999999']) expect(positiveInt(bad)).toBeNull()
  })
})

describe('addresses of the app', () => {
  it('are paths from its root, never another site', () => {
    for (const ok of ['/', '/holdings?type=MF', '/assets/detail?id=3']) expect(isAppPath(ok)).toBe(true)
    for (const bad of ['//elsewhere.example', '/\\elsewhere.example', 'https://elsewhere.example', 'javascript:alert(1)', 'holdings']) expect(isAppPath(bad)).toBe(false)
  })
})
