import { describe, expect, it, vi, afterEach } from 'vitest'
import {
  formatAbsolutePct, formatDate, formatDateTime, formatDayAgo, formatDaysAhead, formatINR, formatINR2, formatINRShort,
  formatList, formatMFCategory, formatPoints, formatUnits, formatXIRR, isoDate, maskPan, monthsSince, withSign,
} from '@/lib/format'

const MINUS = '\u2212'

describe('rupees', () => {
  it('groups in lakhs and crores, with no paise', () => {
    expect(formatINR(1234567.6)).toBe('₹12,34,568')
    expect(formatINR(123456789)).toBe('₹12,34,56,789')
    expect(formatINR(999)).toBe('₹999')
  })
  it('never shows minus zero', () => {
    expect(formatINR(-0.4)).toBe('₹0')
    expect(formatINR(Number.NaN)).toBe('₹0')
  })
  it('keeps paise when asked', () => {
    expect(formatINR2(1234.5)).toBe('₹1,234.50')
  })
})

describe('short rupees', () => {
  it('writes crores from 99.995 lakh', () => {
    expect(formatINRShort(46_700_000)).toBe('₹4.67 Cr')
    expect(formatINRShort(9_999_500)).toBe('₹1.00 Cr')
  })
  it('writes lakhs from 99,999.50', () => {
    expect(formatINRShort(1_250_000)).toBe('₹12.5 L')
    expect(formatINRShort(99_999.5)).toBe('₹1.0 L')
    expect(formatINRShort(9_999_499)).toBe('₹100.0 L')
  })
  it('writes smaller amounts whole', () => {
    expect(formatINRShort(8500)).toBe('₹8,500')
    expect(formatINRShort(99_999.4)).toBe('₹99,999')
  })
  it('puts a real minus before a loss, and none before zero', () => {
    expect(formatINRShort(-1_250_000)).toBe(`${MINUS}₹12.5 L`)
    expect(formatINRShort(-0.4)).toBe('₹0')
  })
})

describe('signs and percentages', () => {
  it('adds a plus to a gain and a real minus to a loss', () => {
    expect(withSign(1500, formatINR)).toBe('+₹1,500')
    expect(withSign(-1500, formatINR)).toBe(`${MINUS}₹1,500`)
    expect(withSign(0.2, formatINR)).toBe('₹0')
  })
  it('writes points with one decimal', () => {
    expect(formatPoints(12.44)).toBe('12.4%')
    expect(formatPoints(12.44, true)).toBe('+12.4%')
    expect(formatPoints(-3.06)).toBe(`${MINUS}3.1%`)
    expect(formatPoints(-0.04, true)).toBe('0.0%')
  })
  it('reads a yearly rate as a fraction', () => {
    expect(formatXIRR(0.124)).toBe('+12.4%')
    expect(formatXIRR(-0.040078)).toBe(`${MINUS}4.0%`)
    expect(formatXIRR(null)).toBe('—')
    expect(formatXIRR(undefined)).toBe('—')
  })
  it('reads an absolute return as points already', () => {
    expect(formatAbsolutePct(15.2)).toBe('+15.2%')
    expect(formatAbsolutePct(null)).toBe('—')
  })
})

describe('dates', () => {
  afterEach(() => vi.useRealTimers())
  it('writes a day from the API as India shows it', () => {
    expect(formatDate('2026-12-22')).toBe('22 Dec 2026')
    // Without a zone it is the computer's own time (schedule, mailbox); UTC is sent with a Z.
    expect(formatDate('2027-03-31T23:30:00')).toBe('31 Mar 2027')
    expect(formatDate('2027-03-31T23:30:00Z')).toBe('1 Apr 2027')
    expect(formatDate('not a date')).toBe('—')
    expect(formatDate('2026-12-21T20:00:00Z')).toBe('22 Dec 2026')
  })
  it('writes a time on the 24-hour clock', () => {
    expect(formatDateTime('2026-12-22T11:27:00')).toBe('22 Dec 2026, 11:27')
    expect(formatDateTime('2026-12-22T11:27:00.123456')).toBe('22 Dec 2026, 11:27')
    expect(formatDateTime('2026-12-22T11:27:00Z')).toBe('22 Dec 2026, 16:57')
    expect(formatDateTime(null)).toBe('—')
  })
  it('says today and yesterday', () => {
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date('2026-12-27T10:00:00'))
    expect(formatDayAgo('2026-12-27T08:00:00')).toBe('today')
    expect(formatDayAgo('2026-12-26T23:00:00')).toBe('yesterday')
    expect(formatDayAgo('2026-12-20T09:00:00')).toBe('20 Dec 2026')
    expect(monthsSince('2026-06-28')).toBe(5)
    expect(monthsSince('2026-06-27')).toBe(6)
    expect(isoDate(new Date())).toBe('2026-12-27')
  })
  it('counts days ahead in words', () => {
    expect(formatDaysAhead(0)).toBe('Today')
    expect(formatDaysAhead(1)).toBe('Tomorrow')
    expect(formatDaysAhead(16)).toBe('16 days')
  })
})

describe('other text', () => {
  it('joins a list as a sentence does', () => {
    expect(formatList([])).toBe('')
    expect(formatList(['a'])).toBe('a')
    expect(formatList(['a', 'b'])).toBe('a and b')
    expect(formatList(['a', 'b', 'c'])).toBe('a, b and c')
  })
  it('masks a PAN but keeps two apart', () => {
    expect(maskPan('ABCPE1234F')).toBe('XXXXE123F')
    expect(maskPan('AB')).toBe('AB')
  })
  it('shortens a fund category and units', () => {
    expect(formatMFCategory('Equity Scheme - Large Cap Fund')).toBe('Large Cap Fund')
    expect(formatMFCategory(null)).toBe('—')
    expect(formatUnits(1234.567891)).toBe('1,234.5679')
  })
})

describe('a day east and west of India', () => {
  const india = process.env.TZ
  afterEach(() => {
    process.env.TZ = india
  })
  it('is the same day', () => {
    for (const zone of ['Asia/Singapore', 'Pacific/Auckland', 'America/Los_Angeles']) {
      process.env.TZ = zone
      expect(formatDate('2026-12-22')).toBe('22 Dec 2026')
      expect(formatDate('2026-03-31')).toBe('31 Mar 2026')
    }
  })
})
