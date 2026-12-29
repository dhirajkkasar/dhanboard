// Property and physical gold: no statement brings them, so they are typed in.
import type { Asset, NewEntry, TypedKind } from '@/api/types'

const ISIN = /^IN[A-Z0-9]{10}$/

/** Whether it is typed in here: a gold ETF comes from a statement. */
export const isTyped = (a: Pick<Asset, 'asset_type' | 'identifier'>) =>
  a.asset_type === 'REAL_ESTATE' || (a.asset_type === 'GOLD' && !ISIN.test(a.identifier ?? ''))

/** The entry of property bought or sold for `amount`. */
export const propertyEntry = (sale: boolean, date: string, amount: number): NewEntry =>
  ({ type: sale ? 'WITHDRAWAL' : 'CONTRIBUTION', date, amount_inr: amount })

/** The entry of `grams` of gold bought or sold at `price` a gram. */
export const goldEntry = (sale: boolean, date: string, grams: number, price: number): NewEntry =>
  ({ type: sale ? 'SELL' : 'BUY', date, units: grams, price_per_unit: price, amount_inr: Math.round(grams * price * 100) / 100 })

export const TYPED_KINDS: Record<TypedKind, string> = { REAL_ESTATE: 'property', GOLD: 'physical gold' }
