# Tax rules

The Indian tax rules Dhanboard applies. The rates themselves are data, not code: one file per financial year
in `crates/dhan-rules/data/tax_rates/`, compiled into the programs. Adding a year is adding a
file (FY 2027-28 is provisional, carried from 2026-27 until the Finance Act says otherwise).
Where these notes and the files differ, the files are what the app uses; where the law is
unclear, check an official source and ask the owner before changing a rule.

## Capital gains (FY 2025-26)

## 1. Asset-wise Capital Gains Tax Rules

### 1.1 Equity Shares / Equity Mutual Funds / Equity ETFs
- **Short-Term (≤12 months)**
  - Tax Rate: 20%
- **Long-Term (>12 months)**
  - Tax Rate: 12.5%
  - Exemption: ₹1.25 lakh per year
- **Indexation**: Not allowed
- **Conditions**: STT must be paid

---

### 1.2 Debt Mutual Funds

#### Investments BEFORE April 1, 2023
- ≤24 months: Taxed at slab rate (STCG)
- >24 months: LTCG taxed (earlier with indexation benefits)

#### Investments AFTER April 1, 2023
- Any holding period: Taxed at slab rate
- No LTCG benefit
- No indexation

---

### 1.3 Funds that do not hold Indian shares
What a fund holds decides its tax, not that it is called an equity fund.

| Fund holds | Long-term after | STCG | LTCG | ₹1.25L exemption |
|---|---|---|---|---|
| ≥65% Indian listed shares | 12 months | 20% | 12.5% | Yes |
| Overseas shares, gold or silver (index fund, FoF) | 24 months | Slab | 12.5% | No |
| Overseas, gold or silver **ETF** (listed) | 12 months | Slab | 12.5% | No |
| >65% debt, or a FoF with ≥65% in such funds; bought from 1 April 2023 | Never | Slab | Slab | No |

- The last row is a "specified mutual fund" (s.50AA; s.76(5)(b) of the Income-tax Act 2025).
- **Sold before 1 April 2025** the definition was "at most 35% in Indian shares", so overseas, gold and
  silver units bought from 1 April 2023 were slab-taxed too.
- Source: ICICI Prudential AMC tax reckoner, FY 2026-27.

---

### 1.4 Physical Gold
- ≤24 months: Taxed at slab rate
- >24 months: LTCG taxed at 12.5%
- Older regime allowed indexation

---

### 1.5 Foreign Equities (Direct Stocks Abroad)
- ≤24 months: Taxed at slab rate
- >24 months: LTCG taxed at 12.5%
- No exemption threshold

**Schedule FA** (an ordinary resident's return, ITR-2), for the calendar year that ends in the financial year:

- **Table A2** lists the broker's account: its highest balance at the end of a day in the year (shares sold for tax on
  the day they vest are not in it), its value on 31 December, and what was paid or
  credited to it, with its nature. The app puts one row for each account; with both sales and dividends the row is the
  sales (dividends are in Table A3 as well).
- **Table A3** lists each vesting or purchase held at any time in the year as its own row, because the form asks for one
  date of acquiring and one initial value.
- Rupee figures use SBI's telegraphic transfer buying rate of the day in question: the day of the investment, of the highest
  value, of the sale, or 31 December. Where the portfolio has no price in dollars, its rupee amount is used.
- Not said by the department: the rate for sale proceeds, that each vesting needs its own row, and which nature to give an
  account with several. Those are this app's reading.

Source: the Income Tax Department's [Step-by-Step Guide to Fill FSI, TR and FA](https://www.incometax.gov.in/iec/foportal/sites/default/files/2026-03/Step%20by%20Step%20Guide%20FA%20FSI.pdf)
(March 2026, sections 5 and 6), and its ITR-2 schema for AY 2026-27.

---

### 1.6 Real Estate (Property)
- ≤24 months: Taxed at slab rate
- >24 months:
  - Option 1: 12.5% (no indexation)
  - Option 2: 20% (with indexation under older regime)

---

## 2. Capital Loss Set-Off Rules

### 2.1 Allowed Set-Off

| Loss Type | Can Offset Against |
|----------|-------------------|
| STCL     | STCG + LTCG (any asset class) |
| LTCL     | LTCG only |

### 2.2 Additional Rules
- Loss must be **realized** (asset sold)
- Losses can be **carried forward for 8 years**
- Set-off allowed **across asset classes**

---

## 3. Impact of April 1, 2023 Rule Change

| Asset Class | Before Apr 1, 2023 | After Apr 1, 2023 |
|------------|-------------------|-------------------|
| Debt Mutual Funds | LTCG + indexation | Taxed at slab rate |
| Gold / Intl Funds | Indexation available | Mostly removed |
| Equity | Same structure | Rates increased |

### Key Impact:
- Debt mutual funds lost tax efficiency
- Shift towards equity for tax optimization

---

## 4. Unified Tax Table

| Asset | STCG | LTCG | Exemption | Notes |
|------|------|------|----------|------|
| Equity (Shares/MF/ETF) | 20% | 12.5% | ₹1.25L | Most tax-efficient |
| Debt MF (Post-2023) | Slab | Slab | None | No LTCG benefit |
| Debt MF (Pre-2023) | Slab | LTCG (indexed earlier) | None | Legacy benefit |
| Gold ETF / Intl Funds | Slab | 12.5% | None | See 1.3 |
| Physical Gold | Slab | 12.5% | None | Similar to debt |
| Foreign Stocks | Slab | 12.5% | None | No exemption |
| Real Estate | Slab | 12.5% / 20% indexed | None | Dual regime |

---

## 5. Key Insights

- Equity assets are most tax-efficient due to exemption + lower LTCG
- Debt funds lost LTCG/indexation benefits post-2023
- International and gold funds get 12.5% LTCG, but no exemption
- STCL is flexible (can offset all gains)
- LTCL is restrictive (only LTCG)
- Tax optimization strategies rely heavily on loss harvesting

---

## 6. Practical Tax Optimization Logic

- Use STCL to offset both STCG and LTCG
- Use LTCL only for LTCG planning
- Prioritize booking losses strategically before year-end

---

## 7. Regime, slabs and the ITR preparation engine

ITR preparation (`crates/dhan-itr`) works out the whole return's tax under **both**
regimes from the same income, so the two can be compared side by side. Slabs and rebates
come from `crates/dhan-rules/data/tax_rates/{FY}.yaml` (`income_tax:` is the new regime,
`income_tax.old_regime:` the old one).

### 7.1 Slabs (per FY config)

| FY | New regime (s.115BAC) | Old regime |
|---|---|---|
| 2024-25 | 3L/7L/10L/12L/15L → 0/5/10/15/20/30% | 2.5L/5L/10L → 0/5/20/30% |
| 2025-26 to 2027-28 | 4L/8L/12L/16L/20L/24L → 0/5/10/15/20/25/30% | 2.5L/5L/10L → 0/5/20/30% |

Used by the yearly estimate:
- A typed **salary** gets the standard deduction; typed **rent** is taxed after a flat 30% deduction
- **Advance tax** is due only when ₹10,000 or more is left after TDS
- **Surcharge** stops at 15% on dividends and on gains with a rate of their own; dividends bear their share of the slab tax

Surcharge (10/15/25/37% above 50L/1Cr/2Cr/5Cr, capital gains capped at 15%) and
cess (4%) apply to both regimes.

### 7.2 Section 87A rebate

- **New regime** (Finance Act 2025): FY 2024-25 ₹7L / ₹25,000; FY 2025-26 and
  2026-27 ₹12L / ₹60,000, with **marginal relief** just above the threshold.
  The rebate is computed on income *other than* gains taxed at special rates
  (111A/112/112A), so it cannot shelter them.
- **Old regime**: ₹5L / ₹12,500, **no** marginal relief, but it offsets the
  *whole* liability — including tax on special-rate gains.

### 7.3 Special rates (regime-independent)

- STCG u/s 111A (listed equity/equity MF): **20%**
- LTCG u/s 112A (listed equity/equity MF): **12.5%**, first **₹1.25L** exempt
- Other LTCG u/s 112: **12.5%**

### 7.4 Chapter VI-A

Claimed per section in the input document (the Form 16 summary's `chapter_via`, keyed by
the schema's own names: `Section80C`, `Section80D`, ...), from the Form 16 or typed.
It reduces income under the **old regime**, within each section's limit
(`chapter_via_limits`) and the income it is deducted from. The **new regime**
(s.115BAC) keeps only 80CCD(2), the employer's NPS, and 80CCH.

- **80CCD(2)** is limited to a share of *basic pay plus dearness allowance*: 14%
  under the new regime, 10% under the old one unless the employer is the government
  (CBDT validation rules 598 and 345 for AY 2026-27). The utility reads the basic
  pay from the salary lines and drops the deduction without it.

### 7.5 Late and revised returns

- **Late** (s.139(4), after the due date): the new regime only
- **Revised** (s.139(5)): replaces a filed return and names its acknowledgement
  number and date. For AY 2026-27 it is possible until 31 March 2027, with a fee
  after 31 December 2026 (s.234-I)
- **Gold bond (SGB) coupons** are income from other sources, never a capital gain:
  no capital loss is set off against them

### 7.6 Gains by period (Schedule CG, table F)

What is left of each class of gains after losses is split by the date of sale into
the five advance-tax periods, and must equal Schedule BFLA (rules 168-172, 577, 578).
Losses take the earliest gains first. A gain without a known date counts in the
first period, so interest is never understated.

### 7.7 Assets and liabilities (Schedule AL)

Owed when total income is above ₹1 crore. Everything is stated at **cost** on 31 March, not at market value: a home at the part of the cost the person
paid, gold funds with shares and securities, and loans only as far as they were taken for the assets listed. The app states life insurance at the premiums
paid so far, not the sum assured; that is a reading of "cost", so check it with an accountant.

### 7.8 What the app does *not* compute

234A/B/C interest and 234F fees are left at 0 — the Common Offline Utility
recomputes them from Table F quarters and challan dates, and hand-setting
computed fields makes the import invalid.
- Prefer equity instruments for long-term tax efficiency