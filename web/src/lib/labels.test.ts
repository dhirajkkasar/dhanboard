import { describe, expect, it } from 'vitest'
import { statementLabel } from './labels'

describe('statementLabel', () => {
  // Every source an import can be saved under: `Source` in crates/dhan-importers/src/result.rs
  it.each([
    'cas', 'cdsl', 'mfcentral', 'nps', 'epf', 'epf_pdf', 'ppf', 'ppf_csv', 'sbi_fd', 'icici_fd', 'hdfc_fd',
    'zerodha', 'fidelity_open', 'fidelity_closed', 'ibkr', 'paasa_order', 'paasa',
  ])('has a name for %s', (source) => expect(statementLabel(source)).not.toBe(source))

  it('calls both PPF sources the same', () => expect(statementLabel('ppf_csv')).toBe('PPF statement'))
})
