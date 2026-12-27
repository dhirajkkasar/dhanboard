# Glossary

The words Dhanboard uses for one household's money, carried over from the Python app's
`CONTEXT.md`. How each is built lives in the code; [architecture.md](architecture.md) says
where, and [tax-rules.md](tax-rules.md) gives the rates.

## Assets

- **US Stock**: any US-listed equity or ETF held via a foreign broker. Stored as asset type `STOCK_US`, `currency=USD`, `identifier` = ticker symbol (e.g. `AAPL`). `VOO` (ETF) is a US Stock, not a separate type.
- **RSU Vest**: employer stock granted at vest, distinct from a market purchase. Stored as `STOCK_US` with txn type `VEST` (preserves vesting history for perquisite-tax notes).
- **Ticker**: canonical asset identity for US holdings. `identifier` = `Symbol` upper-cased; `ISIN` kept as reference in notes/`isin` field only (the price feed looks prices up by `identifier`).

## IBKR import

- **IBKR Flex Trades CSV**: the Activity Flex Query export (`Trades` section, CSV). The only supported IBKR report in v1.
- **IBKR Trade**: one `ExchTrade` row on a `STK` asset. `Buy/Sell` column decides direction (`BUY` → outflow, `SELL` → inflow); Quantity sign is the fallback. Units stored as absolute value; fractional units allowed.
- **TradeID**: IBKR's native row id. Imported as `txn_id = ibkr_<TradeID>` — the deduplication key, stable across re-imports.
- **Monthly USD/INR rate**: conversion rate for the foreign trades of one calendar month: SBI's TT buying rate last published in the month **before** (Rule 115). A rate the user gives wins. A month without a rate blocks the import; the broker's `FXRateToBase` column is ignored.
- **Cost basis (BUY)**: `(|Proceeds| + |Commission| + |Taxes|) × monthly rate`, outflow (negative). **Net proceeds (SELL)**: `(|Proceeds| − |Commission| − |Taxes|) × monthly rate`, inflow (positive).
- **Out of scope (v1)**: dividends, withholding tax, options, RSU/ESPP grants, non-USD `CurrencyPrimary`, non-`STK` asset classes. Non-trade rows are skipped with a warning.

## ITR preparation

Local, offline preparation of the annual return; the generated JSON is imported with the official **Common Offline Utility**, never uploaded from this app (the portal rejects third-party JSON — see *Software Provider ID*).

- **Return Draft**: the per-(PAN, AY) aggregation the builder consumes — income buckets, loss set-off, carry-forward, foreign rows, tax, warnings. The API's assemble step.
- **Pre-filled File**: the JSON the tax department offers for one PAN and AY, with what employers, banks and earlier returns reported. A source beside the tracker, not the return itself.
- **Schedule AL**: what a person with income above ₹1 crore owned and owed on 31 March, at cost. A disclosure; it changes no tax.
- **Difference**: a figure where the return and the Pre-filled File disagree. *Open* until the user keeps their own, takes the department's or types another.
- **Original, Late and Revised Return**: filed by the due date (`s.139(1)`), after it (`s.139(4)`), or in place of one already filed (`s.139(5)`).
- **Acknowledgement Number**: the 15 digits given to a filed return; a Revised Return names it with the filing date.
- **Basic Pay**: basic salary with dearness allowance, the base for the limit on the employer's NPS. Not on the Form 16.
- **Assessment Year (AY)**: the year the return is filed *for*; FY + 1 (FY `2025-26` → AY `2026-27`). Tax rules are FY-keyed, JSON schemas are AY-keyed.
- **Tracked Income**: a year's interest, dividends and gains after losses, worked out from the holdings.
- **Other Income**: what the tracker cannot see: salary, rent, other. Typed as rough figures, or read from a Form 16. With Tracked Income it makes the total income.
- **Form 16 Summary**: the deterministic parse of one employer's Form 16 PDF (salary, exemptions, TDS, declared Chapter VI-A). A PAN may have zero (no salary) to many.
- **Regime**: the two income-tax systems — *new* (`s.115BAC`, the default) and *old* (slabs + Chapter VI-A). The draft compares both and names the cheaper. The new regime forgoes Chapter VI-A **except** the *New-Regime Survivors* below — it is not a blanket exclusion.
- **Chapter VI-A**: the deductions (80C/80D/…) claimed in the input document, clamped to each section's statutory cap and to the income they're deducted from. Honoured under the **old regime**; under the *new* regime, only the New-Regime Survivors apply — everything else is forgone.
- **New-Regime Survivors**: the specific deductions the `s.115BAC(2)` proviso does *not* disallow, so they apply under both regimes — `80CCD(2)` (employer's NPS contribution, which a Form 16 under the new regime does show) and `80CCH` (Agnipath Scheme). Not a Chapter VI-A item at all, but adjacent and often confused with one: `57(iia)` (family pension deduction) was simply never on the new regime's disallowed list in the first place.
- **Perquisite Value**: salary income from an RSU `VEST` under `s.17(2)` — FMV at vest, computable from the VEST row's `units × price_per_unit × forex_rate`. The employer's Form 16 carries its own authoritative aggregate for the FY; the VEST-derived figure is a cross-check against that, not a replacement for it.
- **Carry-forward loss**: an unabsorbed capital loss, tracked per year and set off in later years (8 years), Intra-head before inter-head, STCL before LTCL.
- **Schedule FA window**: foreign-asset disclosure uses the **calendar year** (1 Jan–31 Dec), while income schedules use the FY.
- **Rule 115 / TTBR**: foreign income converted at the SBI Telegraphic Transfer Buying Rate of the month **preceding** the transfer (gains) or the event month otherwise.
- **Software Provider ID**: the registered-vendor stamp the portal requires for direct JSON upload. This app has none, by design — hence the offline-utility handoff.
