# Migration log

One entry per step of the migration plan: what was built, how it was checked, what the reviews
found and how each finding was settled. Python reference: financial-tracker at `3732ab2`.

Decisions settled with the owner on 2026-12-25: SQLite only; every step's commit goes to `main`;
the CLI is `dhan`; the schema is cut from 25 tables to about 17 and the API from 93 routes to 55,
with a one-time migration from the Python SQLite file; demo data is made up; mailbox, Keychain and
notifications stay macOS features; page loads and imports are the speed targets.

## A1: bootstrap the workspace (2026-12-25)

**Built:** Cargo workspace with 12 library crates and 2 programs (empty, layered), pinned Rust 1.100.1,
workspace lints (clippy pedantic, `unsafe_code` forbidden), `cargo deny` policy, CI on Linux and
macOS, crate-layer check, personal-data scanner with a pre-commit hook, README with "Run it locally",
CLAUDE.md with the architecture rules, and the old Next.js app in `legacy-frontend/` (read-only, removed in G3).

**Checked:** fmt, clippy `-D warnings`, tests, layer check (also against planted violations),
`cargo deny check`, the scanner against planted PANs (any case, in file names, in binary files,
added then removed in history, in commit messages), Aadhaar, mobile numbers, email addresses,
secrets and unlisted statement files, in all three modes. The legacy frontend builds with
`npm ci && npm run build`.

**Bug review (19 findings) and security review (12 findings), settled:**
- Layer check used bash 4 features (macOS has bash 3.2) and passed when `jq` was missing: rewritten.
- The first personal-data scan missed files with spaces, binary files, file names, lower-case PANs,
  most email domains, Aadhaar, phones and secrets, and only ran after a push on the latest commit:
  replaced by `tools/check_no_personal_data.py` (tree, staged and full-history modes), a pre-commit
  hook, and a CI job over every commit. A second review of that fix found that the staged and
  history modes skipped binary files, lines starting with `+`, statement files and lock files
  correctly; the Python rewrite reads whole file versions from git instead and passed every case.
- `.gitignore` missed SQLite WAL files, statements, ITR files and credentials, and an early version
  ignored source files named `form16*` and SQL migrations: rewritten and tested against both.
- CI actions pinned to commit SHAs, credentials not persisted, timeouts, full runs on `main`,
  Dependabot for actions and crates, OpenSSL banned in favour of rustls.
- Lints: unwrap, expect and print allowed in tests; duplicated lint lines removed.
- README run instructions fixed for macOS (rustup environment, Node, checks identical to CI).
- Left as is: a crates.io crate sharing a workspace crate's name would confuse the layer check
  (no such crate is planned).

**For the owner:** turn on GitHub Secret scanning and Push protection in the repository's
Settings, Code security (free for public repositories).

## A2: record the Python app's outputs (2026-12-25)

**Built:** `tools/parity/record.sh` and a pytest plugin that runs the Python suite (1,985 tests at
`3732ab2`, all passing) and records every PDF it opens with pdfplumber's text and tables (134),
the password-protected PDFs with their passwords (9), every pyxirr call (129) and every ITR
document a builder produced (129). See `tools/parity/README.md`.

**Checked:** two runs give byte-identical recordings (after fixing three sources of change:
fpdf creation dates, random encryption salts, PDFium file IDs); the recorder refuses a checkout
holding PDFs of its own, so nothing recorded can be a real statement; the personal-data scan
passes. Its made-up values (three PANs, two phone numbers, one email address used by the
Python tests) were added to the allowlists.

**Bug review (12 findings) and security review (8 findings), settled.** The security review
found nothing real in the recordings (it read every recorded value and traced each to the
Python test generators). Fixed: the recorded PDFs were git-ignored; ITR recordings lacked their
inputs; locked PDFs were not linked to their text; the recorder ran in the caller's environment
(a `.env` could have pointed it at a real database or mailbox), so it now clones a fresh copy
into a scratch environment with a scratch database and scheduled jobs off; the "made by the
test suite" check was empty and now checks the fixed creation date; an output-folder argument
could delete any folder and is gone; failures are now shown; a file-ID edit could have broken a
PDF without a classic trailer; ITR file names could collide; error messages held the temporary
path. The scanner now treats `.jsonl`/`.tsv` as statement-like, checks ungrouped Aadhaar numbers
with their check digit, ignores decimals that look like phone numbers, and only accepts
obviously fake entries in `tools/allowed-values.txt`.

**Changed from the plan:** API responses are compared live in phase F instead of being recorded
here, because the Rust API has 55 routes in place of 93.

## A3: core types (2026-12-25)

**Built:** `dhan-domain`: `AssetType`, `AssetClass` and `TxnType` (stored names as in Python, and
each Python grouping of transaction types as a named predicate), `Paise` and `Inr`, `Pan`, `Fy`
and `Ay`, `india()` time zone, `stable_hash`/`sha256_hex` for IDs, `py_float_str`, and `Asset`,
`Txn`, `Member`. Dates use `jiff`: `cargo deny` flags `chrono` and `chrono-tz` as unmaintained
(RUSTSEC-2026-0543, -0555), so the plan's crate table changes there.

**Checked:** 37 tests, including the ported `test_itr_ay.py`, rupee-to-paise rounding against 40
values computed by CPython, float printing against 27 CPython `repr()` values, and property tests
for PANs, year labels and money round trips.

**Bug review (12 findings) and security review (10 findings), settled:**
- API amounts were rounded as exact decimals, so `10.005` became 1000 paise where Python stores
  1001: now rounded like Python.
- Amounts are limited to ±₹10^13, release builds stop on overflow, and `i64::MIN` can no longer
  reach the arithmetic; `1e28` in JSON is refused instead of panicking.
- `Pan` lost `Display` (a `{pan}` in a log line would have printed it whole).
- Financial years are limited to 1900..=2998 and every date function is total; year labels with
  leading zeros (`02024-25`, `2024-0025`) parse as in Python.
- `Asset.member_id` is optional, as in the Python schema; domain structs no longer derive serde
  (the API will have its own types); the lot-ID and stock-unit groupings Python uses elsewhere
  are added; error messages echo at most 32 characters of the input.
- Left as deliberate differences from Python: only ASCII digits and letters count in year labels
  and PANs (Python also accepts e.g. Arabic-Indic digits, or `ı` upper-cased to `I`), and years
  outside 1900..=2998 are refused.

## A4: bundled rules (2026-12-25)

**Built:** `dhan-rules`: the four tax-rate files (FY 2024-25 to 2027-28) with the capital-gains
resolver (asset type, then type overrides, then tax class, then class overrides; a fund's
holdings per the AMFI list outrank the class it is reported under), the income-tax block for
both regimes, the AMFI scheme list with `classify_mf` and `fund_tax_class`, the Rule 115 TT Buy
table, and the AY 2026-27 ITR-1 and ITR-2 schemas. All compiled in, read once on first use.
YAML is read with `serde_norway` (serde_yaml is unmaintained).

**Checked:** 37 unit tests, ported from `test_tax_rule_resolver.py`, `test_fund_tax_rules.py`,
`test_schema_loader.py`, `test_mf_classifier.py` and `test_itr_fx.py`, and 4 parity tests against
`tools/parity/reference/rules.json`, which `record.sh` now records from Python: 12,096
capital-gains answers (every year, asset type, class, eight ISINs and four purchase dates), the
income-tax blocks of every year and regime, a SHA-256 of the whole scheme list as Python reads
it (18,873 ISINs), the class of every fund in it, and `classify_mf` for every category. All
match. Breaking the override merge makes the parity test fail, so it is not vacuous.

**Bug review:** no bugs for any input from the bundled files. Settled: a recorded ISIN that was
in no list replaced by a real overseas bond fund, so the "debt whatever the reported class" path
is now pinned against Python; `null` is refused where Python reads it differently (days,
exemption, eligibility, match conditions); `ItrRates::PYTHON_DEFAULTS` added for callers that,
like Python, must not fail for a year without rules. For phase B: Python's income-tax readers
never fail (a missing year gives zero standard deduction, no Schedule AL, no caps), so each
caller must keep its own fallback.

**Security review:** settled: the `.gitignore` exception for the data folder now names the two
files only (it re-allowed backups and database files there), and the scanner also treats
`.bak`, `.backup`, `.dump` and SQLite side files as statement-like; the TT Buy table refuses
repeated months or currencies (also `usd` beside `USD`) and rates outside 0 to 10,000, and an
explicit rate is checked too; error messages cut the input they repeat. The user's own TT Buy
table will live in the data directory (phase E), never in the repository. `unsafe-libyaml-norway`
(under serde_norway) is the one crate here with unsafe code; it only reads bundled files and the
user's small rate table.

**Deliberate differences from Python:** unknown keys, unknown asset types and classes, repeated
keys, rates outside 0 to 100, and a missing `income_tax` block or key are refused (Python
ignores them or falls back to zero tax or 4% cess); `YYYY-MM` months are parsed, not compared as
strings; a year's rules come only from the bundled files (adding a year is a file plus one line).

## B1: lots and returns (2026-12-25)

**Built:** `dhan-engine`: tax lots from transactions, sale matching (FIFO, or the lot a sale
names), unrealised gain, grandfathered cost, gains by holding period; XIRR (a port of the
pyxirr 0.10.8 solver the Python app calls, public domain), the app's `compute_xirr` guards and
rounding, CAGR and absolute return. `dhan-domain` gains `py_round` (Python's `round`) and
`py_sum` (Python's compensated `sum()` of floats).

**Checked:** 26 tests, ported from `test_lot_engine.py` and `test_returns.py`, a property test
that the faster matching gives exactly what Python's loop gives, and all 129 XIRR calls the
Python suite made: every one within 1e-9 and identical after the app's 6-decimal rounding (121
identical to the bit at first: see B3 for why, now all 129; the bug reviewer's 9,036 random
cases were all identical to the bit).
Fixed inputs pin each solver path (Newton, Brent, the scan, no solution).
`test_ppf_xirr.py` tests the PPF returns strategy, a service, so it moves to phase E.

**Bug review:** unrealised gains were added with `+=` where Python's `sum()` compensates
(0.1 + 0.2 + 0.3 gives 0.6 in Python): now `py_sum`. `min`/`max` now keep Python's argument
order. The solver test now reaches Brent's method and the scan. Notes for later callers:
`itr/foreign_holdings.py` calls `match_lots` without a threshold (365, though its lots were
built for 730); transactions must come in Python's order (`list_by_asset`), since rows on one
date keep their order; the API must send match fields under Python's names
(`realised_gain_inr`).

**Security review:** NaN or infinite units are refused with an error (a NaN sale used to sell
every lot at a fake loss); matching no longer rescans used-up lots for every sale (20,000 lots
and sales took 3.5 s in Python's way, now milliseconds). Ratios (`absolute_return`) can still be
infinite for absurd input: the API must not send non-finite numbers.

**Deliberate differences from Python:** where Python stops with an exception the engine returns
`None` or an error: CAGR for a negative end value (complex number) or a huge rate over a short
time (`OverflowError`); rows sharing a lot ID that add up to no units (`ZeroDivisionError`);
units that are not finite. A lot without its own ID is still named after its transaction's ID,
as in Python, so a statement whose lot ID is a bare number like "17" could merge with
transaction 17's lot; no supported statement uses such IDs.

## B2: deposits, PPF and EPF (2026-12-25)

**Built:** fixed and recurring deposit maturity and current value, calendar months, maturity in
paise, PPF/EPF rate lookup, the pension-row test, the latest valuation, and Rule 9D taxable PF
interest. `dhan-domain` gains `DepositType`, `Compounding`, `Instrument` and `InterestRate`.

**Checked:** 10 tests ported from `test_fd_engine.py` and `test_ppf_epf_engine.py` with every
value taken from the Python engine to the last bit (Rule 9D had no unit test in Python; its
values come from running the Python function). The bug reviewer ran 17,000 random cases through
both: no difference in any bit.

**Bug review:** where Python raises (a complex power, `OverflowError`, `ZeroDivisionError`),
the deposit maths now returns `None` instead of NaN or infinity, as CAGR does; the rate lookup
returns the whole rate row (the API shows its `fy_label`); `years_between` is public for callers
that measure tenure themselves.

**Security review:** EPF contributions are a fixed array of 12 months, so a month number out of
range can no longer give negative interest. For phase F, the API must refuse what Python lets
through: a negative or absurd rate (allow 0 to 50%), a maturity before the start, a principal
of zero or less, and dates outside 1900 to 2999 (`check_date`), which also bounds the RD loop.

## B3: tax maths (2026-12-25)

**Built:** slab tax and marginal rate, basic exemption, Section 87A rebate, surcharge with
the capital-gains cap, cess, the tax on capital gains, holding periods, the 112A exemption,
advance-tax dates; gains by rate bucket, whole-rupee rounding and the ITR's order of loss
set-off; tax-harvesting suggestions (gains the exemption covers, losses worth booking). The tax
estimate moves to B5, because it is built on the ITR's tax computation.

**Checked:** 15 unit tests (ported from `test_tax_engine.py` and new ones), and a parity test
against `tools/parity/reference/tax_engine.json`, which `record.sh` now records from the Python
engine on seeded inputs: 896 income-tax and capital-gains-tax cases over every year and both
regimes, 418 values for whole-rupee rounding, 400 set-offs and 150 harvesting cases. All match
to the last bit, sign of zero included. The bug reviewer also compared 400,000 rounding values,
100,000 set-offs and 3,000 harvesting cases: all identical once the sort below was fixed.

**Found on the way:** `serde_json` reads some decimal numbers one bit off unless its
`float_roundtrip` feature is on. It is now on for the whole workspace, so amounts the API reads
are exact; it was also why 8 of the 129 recorded XIRR cases differed in the last bit in B1.
All 129 are now identical to the bit, and the test requires that on Linux.

**Bug review:** loss suggestions sorted -0.0 below 0.0 where Python treats them as equal
(a tax saving rounded from float noise is often -0.0): fixed. For the serialiser in phase F:
the ITR draft nests the set-off as `class_income` and `cross`, in Python's key order, where
the Rust types have flat fields.

**Security review:** lots with no units or figures that are not numbers are left out of the
suggestions (Python divides by zero on them); an exemption that is not a number gives no
suggestion; the advance-tax date cannot panic in year 9999. For phase F: brought-forward
losses must be refused when negative or not finite.

**Deliberate differences from Python:** where Python divides by zero in the harvesting
suggestions, the Rust gives the row the earlier lots make; whole-rupee rounding passes values
of 1e28 and above, and infinities, through where Python raises. Figures that Python returns as
integers from the rules files (a marginal rate of 30, an 87A rebate of 12500, a short-term
loss of 0) come out of the Rust as floats; JSON shows `30.0` where Python shows `30`, the same
number to any reader.

## B4: portfolio maths (2026-12-25)

**Built:** allocation by asset class and against the owner's targets (drift, the band, how much
to move or to add with new money), the target checks, top gainers and losers, goal projections
(projected value, on track or behind, the extra monthly saving needed), net money put in by a
day and since when the history is complete, and which family cards are missing for the
holdings. A small `pytext` module copies Python's text rules where results depend on them:
whitespace (`split`, `strip`, `\s`, which in Python include the separators 0x1C to 0x1F),
word characters (`\w`), and the letters `re.IGNORECASE` treats as one (so "İndia" and
"ındia" still read as "india").

**Checked:** 23 unit tests, and the bug reviewer's comparison with the Python engine on 108,000
random cases (allocation, targets, movers, goals, history and card matching, Unicode included):
all identical apart from the integer zero below.

**Bug review:** card matching treated an empty bank name or identifier as present (Python reads
an empty string as none), counted vowel signs and other marks as word characters, split names
on fewer kinds of whitespace, and missed Python's case equivalences: all fixed. Two notes for
phase F: duplicate class targets keep the last one, as a Python dict does; a target outside 0 to
100 gives Python's "between 0 and 100" message.

**Security review:** a figure that is not a finite number could crash the sort of top movers
(Rust's sort panics on an inconsistent comparison): such returns now count as none, and a total
or goal that is not finite gives no result. Card matching recompiled a pattern for every card
and word and could take quadratic time on long near-matches; it now prepares each card once and
searches in linear time (100,000 characters against a 5,000-character word in well under a
second). Phase F should still cap the length of card text and names.

**Deliberate differences from Python:** where Python's net money put in is the integer 0 (no
flows yet), the Rust gives 0.0; where Python sorts a NaN return somewhere unpredictable, the
Rust leaves the item out.

## B5: ITR core (2026-12-25)

**Built:** the return's input document (`ReturnInput`, read and written in Python's exact
JSON shape, field and key order included), whole rupees, salary for each regime, Chapter
VI-A claims and limits (80CCE, 80D, 80TTA, the employer's NPS) with Schedules 80C and 80D,
the whole-return tax for both regimes (special rates, the unused free slab, the 87A rebate
and its marginal relief, surcharge relief, the 15% cap on gains and dividends, cess, the
foreign tax credit), the comparison of regimes, the tax estimate (moved here from B3), the
choice of ITR-1 or ITR-2, the filing type and its dates, and the identity checks and cells.
Also Python's `date.fromisoformat` and `int()` (digits of any script) for the dates and
codes the input keeps as text. The pre-filled file and the comparison with the department's
figures move to B6, because they need the taxes-paid and carry-forward schedules.

**Checked:** 50 unit tests (ported from the Python tests of the tax computation, deductions,
form choice, identity, HUF returns and filing type, and new ones), and a parity test against
`tools/parity/reference/itr_core.json`, which `record.sh` now records from the Python app:
1,200 tax computations over every year and both regimes, 300 comparisons, 700 generated
returns through salary, deductions, identity and filing, 400 estimates and 400 form choices.
All identical to the bit and word for word. The bug reviewer also compared 3,000 random
returns, 46,000 tax computations (40,000 of them around every surcharge and rebate
threshold), 1,500 estimates and 60,000 date strings: identical apart from what is below.

**Bug review:** `problems()` missed the zero-or-more checks on the pre-filled file's TDS,
challans and basic pay; ten-rupee rounding of figures above 9e15 rounded twice; state codes
and the assessment year written in other scripts' digits read differently from Python. All
fixed. Python returns some figures as integers (an 87A rebate at its maximum, the slab rate
of the estimate); Rust returns the same values as floats.

**Security review:** amounts far beyond any income (1e19) could overflow the whole-rupee sums
and panic: `rupees` now holds figures at ±1e15, and `problems()` refuses any figure that is
not finite or beyond ±1e15, with year labels that are malformed or do not follow each other;
`ReturnInput::parse_validated` reads and checks in one step and never repeats the document's
values. Debug output of the input no longer shows PAN, Aadhaar, account and policy numbers,
address, phone or email. The dates in filing notes cannot panic. `serde_json::Map::remove`
is barred, as it reorders keys. For phase F: run `parse_validated` on every write and every
read, limit body and list sizes, refuse negative claims (a negative 80C claim lets 80CCC pass
the shared cap, in Python too), check PAN, Aadhaar, IFSC and receipt numbers in ASCII digits
(Python accepts other scripts, which the department refuses), whitelist section names, never
log documents or raw errors, and catch panics as a clean error.

**Deliberate differences from Python:** where Python raises (a superscript digit as a state
code, a figure that is not a number, an assessment year that is not a number), Rust answers:
not a state, 0, year 0. The API reads JSON strictly where pydantic is lax (numbers as text,
duplicate keys, NaN); documents written by Python read back unchanged. Validation messages
are Rust's own wording.

## B6, part 1: taxes paid, losses, 112A and gain periods (2026-12-25)

B6 is done in three parts, each reviewed and pushed on its own: this one; foreign assets
and income with Schedule AL; and the pre-filled file with the comparison of figures.

**Built:** tax already paid (the checks, the rows of both forms and the TaxesPaid cells),
filling it in from Form 26AS, the AIS and challan receipts (the statements' data types are
in `dhan_domain::statements`, so the importers in phase C can produce them), Schedules CFL,
BFLA and 112A, the advance-tax periods of dividends and gains, holdings at cost, and
Python's `Decimal.quantize` for the 112A columns.

**Checked:** 11 tests ported from the Python tests of CFL, BFLA, 112A and the gain periods,
4 new ones, and a parity test against `tools/parity/reference/itr_schedules.json`, recorded
from the Python app: 450 returns through every taxes-paid function and merge (237 of them
built into both forms), 400 CFL and 300 BFLA schedules, 500 Schedules 112A and 500 period
splits. All identical. The bug reviewer compared about 6 million more cases (600,000 decimal
roundings, 4.75 million integer readings, 300,000 schedules and splits, 43,000 returns
through taxes paid, 40,000 holdings at cost).

**Bug review:** figures below 1e-12 (left over from float arithmetic on units) rounded to
themselves instead of to zero in Schedule 112A; `int()` accepted the separators 0x1C to 0x1F;
a challan serial of 39 digits or more could match a serial that is not a number. All fixed.

**Security review:** totals of long lists could overflow and panic: totals now hold at the
largest figure, and `problems()` refuses lists of more than 1,000 rows. Period splits cannot
overflow on figures out of range. Merging Form 26AS is no longer quadratic. Debug output of
the statements leaves out names, warnings and the PAN. For phase C: the importers must refuse
figures that are not finite or beyond ±1e15, normalise TANs, sections, BSR codes and dates,
group 26AS credits by TAN and section and AIS payers by kind as Python's dicts do, and scrub
PAN-shaped text from names and warnings. For phase F: check TAN, BSR and serial digits in
ASCII (Python accepts other scripts, which the department refuses).

**Deliberate differences from Python:** where Python raises (an assessment year that is not a
number in CFL, a superscript digit as a challan serial), Rust answers: no blocks, not a
number.

## B6, part 2: foreign assets and income, Schedule AL, the Family page (2026-12-25)

**Built:** Schedules FA, FSI and TR1 with the country codes read from the bundled schema;
which foreign shares were held in the calendar year and their initial value; their peak,
closing and dividend values in rupees from daily prices and SBI's TT buying rates, and the
reading of SBI's rates file; Schedule AL (when it is required, its checks and notes, the
schedule itself and the figures of a filed return); and the year-end figures from the
Family page: amounts as people write them (`1.5 crore`, `₹25,00,000`), homes at the
owner's share, loans worked back to 31 March, vehicles and life insurance premiums.
`dhan_engine::pytext` gains tables generated from Python 3.13 by
`tools/gen_pytext_tables.py`, because Rust follows Unicode 16 and Python 15.1.

**Checked:** 11 tests ported from the Python tests of Schedules FA, FSI and TR1, foreign
holdings and their values, and the Family page, 3 new ones for what the reviews found, and
parity against the Python app on 400 sets of foreign rows, 400 returns through every
Schedule AL function, 515 Family-page cases and 100 rates files. All identical. The bug
reviewer compared about 230,000 more cases across every function; after the fixes, the
only differences left are the deliberate ones below.

**Bug review:** characters added in Unicode 16 counted as digits, letters or cased in Rust
but not in Python (amounts, ZIP codes, owners, addresses, matching homes by name);
Python's `repr` escapes private-use and some format characters; a rates file starting with a
blank line was read; Family fields that are numbers beyond i64, lists or objects were read
differently from Python's `str()`; years before 1000 were written with leading zeros. All
fixed.

**Security review:** the country-code cache was keyed by the label as typed and could grow
without limit (1 GB from 20,000 labels): it is now keyed by the year, one entry per bundled
schema, and shared instead of copied. Error messages repeat at most 32 characters of what
was typed. Matching Family homes to tracked ones was quadratic (16 s for 20,000 of each):
now linear. Rates files over 4 MB are refused. Debug output of foreign rows, homes and Family
cards leaves out TINs, addresses, PINs and the cards' fields. For phase F: limit the length of
entity names, addresses and ZIP codes, and check acquisition dates (the schema check in B7
catches what slips through).

**Deliberate differences from Python:** a Family-page amount beyond ±1e15 (a lakh crore)
or one that is not finite is read as no amount, and a loan or premium total beyond it gets a
note on the card instead of a figure; Python files the figure as typed or fails. A value or
rate of `inf` or `nan` refuses the holding's valuation, where Python fails later on. A Family
field holding a whole number beyond 2^64 reads as a float. Messages quote at most 32
characters of what was typed.

## B6, part 3: the pre-filled file and the comparison of figures (2026-12-25)

**Built:** reading the department's pre-filled JSON file (identity, bank accounts, salary,
tax deducted and paid, interest, dividends, losses brought forward, an earlier filing),
filling a return's blanks from it, the losses still usable, the check for a file of another
year, and the comparison of the return's figures with the department's, with the decision
recorded on each difference. Python's `float` text now breaks ties as Python does
(`1000000000000000.2`, not `.3`), and upper case follows Python's Unicode for the few
letters Unicode 16 maps to new capitals.

**Checked:** 8 tests ported from the Python tests of the pre-filled file (the parts that need
the API come with phase F) and 2 new ones, and parity on 450 made-up files changed at
random (odd types, missing parts, UTF-8 with and without a byte-order mark, UTF-16, UTF-32):
each read, merged into a random return, compared and settled. All identical. The bug
reviewer ran about 115,000 more cases.

**Bug review:** a year label at the edge of `i128` panicked; a PIN with a separator Python's
`int()` refuses was read; superscript digits in a year label gave the wrong message; eight
letters were capitalised by Unicode 16; float text broke ties the other way. All fixed.

**Security review:** a list or object nested deep where text belongs took 8 seconds and
332 MB: now small ones are written as Python writes them and large ones make the file
malformed. Files over 2 MB, and files with more than 1,000 rows of any kind, are refused. A
typed amount beyond ±1e15 is refused. Debug output of challans and the filing leaves out
the BSR code, serial and receipt number. For phase F: check that the file's PAN is the
return's before merging (Python does this in the service); show the user when the file
switches the return to a revision or sets a refund account; rebuild comparison rows on the
server from the key, never take one from the client; run `problems()` before saving, since
two employers' figures can add up beyond ±1e15; send figures in compare rows as numbers
(Python writes an empty sum as the integer 0).

**Deliberate differences from Python:** a figure kept from the file beyond ±1e15 or not
finite, a large list or object where text belongs, a file over 2 MB or with more than 1,000
rows, and a pre-filled file nested deeper than 127 levels are refused; JSON number literals
beyond f64, `NaN`/`Infinity` literals and lone surrogates are not valid JSON here; integers
beyond 64 bits and `-0` where text belongs read as floats; year labels beyond `i128` are not
year labels; settling with no file, or a typed amount that is not a finite figure within
±1e15, is refused where Python fails or keeps it.

## B7, part 1: the return draft (2026-12-25)

B7 is done in two parts: this one, which puts a return together, and the ITR-1 and ITR-2
files with the schema checks and filed returns.

**Built:** `dhan_itr::draft::assemble_draft`, the port of Python's `itr_assembler.py`: salary,
interest, dividends by period, gains and losses by rate bucket with their sale values,
losses brought forward (the department's where its file states them), the comparison of
figures, Schedule 112A tied to the gains, the set-off, the tax with the foreign tax credit,
both regimes, Schedule FA rows from the typed details of foreign holdings, the assets for
Schedule AL, the form, and every warning and blocker in Python's order. Its inputs are
typed: `TaxSummary`, `ForeignHolding`, `PortfolioFacts`, and the exchange-rate table is
passed in. Year labels moved to `dhan_itr::labels`.

**Checked:** 4 tests ported from the Python tests of foreign holdings in a draft, and parity
on 500 made-up returns with their summaries, holdings and portfolios (96 of them ITR-1). All
identical. The bug reviewer compared 23,000 more cases with no difference left beyond those
below.

**Bug review:** a foreign holding's peak typed as `nan` cleared its blocker (Python's `> 0`
keeps it); a sale dated after the year gave a draft where Python refuses it. Both fixed.

**Security review:** typed Schedule FA figures written as text could be infinite or absurd
and still clear the blocker: a figure that is not finite or beyond ±1e15, before or after
conversion, is now refused. The warning about a missing address quotes at most 32
characters of the company's name. Debug output of the draft, the summary's assets, the
portfolio's facts and foreign holdings shows figures only. For phase E and F: check the
tax summary, the portfolio's facts and the holdings as `problems()` checks a return
(finite figures within ±1e15, no negative losses, capped lists); cap the length, keys and
nesting of foreign-asset details; strip the currency text; cap the request body. Noted:
one detail can clear several holdings' blockers when its asset, entity and name each match
one, as in Python; only US shares, not RSUs, are warned about when they have no details, as
in Python.

**Deliberate differences from Python:** an `fx_rate` of 0, below 0 or above 10,000 is refused,
as everywhere else in Dhanboard; a carried loss whose `amount_inr` is null counts its
remaining amount, where Python shows null; `portfolio_assets` lists its figures, then the
homes, then the sources, whatever order they came in (the tracker sends that order);
integers beyond 64 bits in typed text read as floats, and year labels beyond `i128` are
refused, as in part 3.

## B7, part 2: the ITR-1 and ITR-2 files, their checks, and filed returns (2026-12-26)

**Built:** `dhan_itr::forms`, the port of Python's `builders/`: one builder per form, with
each assessment year a row of dates and versions (ITR-1 for AY 2026-27, ITR-2 for AY 2025-26
and 2026-27; AY 2025-26 has no bundled schema and refuses to build, as in Python). Both start
from a skeleton read from the bundled schema and overlay the figures, in Python's key order.
`dhan_itr::validation`, the port of `schema_validation.py`: a draft-04 schema check written
to give Python `jsonschema` 4.26's messages and order word for word (fractions read as the
decimals they print as, as Python reads them), Python's `\d`, `\s`, `\w` and `$` in the
schema's patterns, and the tie-outs (taxes paid, totals, dividend and gain periods, rule 134,
rules 234/235, rule 746). `dhan_itr::filed`, the port of `filed_return.py`: identity, bank
accounts, employers, Schedule AL and the losses left after a filed return.

**Checked:** 93 tests ported from `test_itr1_builder.py`, `test_itr2_builder_ay2026.py`,
`test_schema_validation.py`, `test_itr_acceptance.py`, `test_itr_utility_checks.py` and
`test_itr_filed_return_parity.py` with its helper; one skipped (it points Python at an empty
schema folder, and the Rust schemas are bundled). Parity: 160 made-up returns built as both
forms and checked (113 ITR-2 files, 38 ITR-1 files, the rest refused with Python's message),
220 of those files changed in odd ways and checked again, and 400 filed files read, some in
UTF-16 or with a byte-order mark, some broken. All identical but for the differences below.
The bug reviewer varied 78 more builds, compared Python's and Rust's `\d`, `\s` and `\w` on
every code point, and fuzzed the readers 30,000 times without a panic.

**Bug review:** a filed Schedule AL of the wrong shape was read where Python refuses the file;
a state code of more than 4,300 digits built a file where Python refuses it. Both fixed.

**Security review:** a large upload could make the schema check list millions of problems
(13 GB for 8 MB): at most 200 are listed now, with a count of the rest. Filed files are
capped at 2 MiB and read without a copy. Names of unexpected keys in a message are cut like
any other echo, and a value's echo stops being built once it is long enough. Debug output of
a problem shows its place only, as the message can quote the file's values. The regex cache
holds only the schema's own patterns and no longer waits while one matches. For phase E and
F: refuse to build a file while `identity::missing_facts` finds something, in the one
service entry that builds for filing, since the builders write placeholders (PAN AAAAA0000A,
mobile 9999999999, email a@b.co) as Python does; for an uploaded file, show only the places
that differ from the schema, as Python's `_schema_notes` does; never log a problem's message
or an `ItrError` built from typed text.

**Deliberate differences from Python:** a filed file whose dates or PAN are not text, or whose
year is beyond 10^12, is refused as malformed (Python stores a number as a date); filed files
over 2 MiB are refused; JSON that Python reads but the JSON standard does not (`NaN`,
`Infinity`, `1e400`, a lone surrogate, nesting deeper than 128) is refused as not valid JSON;
integers beyond 64 bits read as fractions, and `-0` as -0.0; the missing-schema message names
no folder; at most 200 schema problems are listed; echoes in messages are cut at 256
characters; where Python's check fails on an odd value in an uploaded file (a missing
`PartB-TI`, text where a figure belongs, a multiple of 0.0001 beyond 1e24), Rust reads the
figure as Python's `float()` would, or 0, and goes on.

## C1: text from PDFs (2026-12-26)

**Built:** `dhan-pdf`, a port of the parts of pdfminer.six (20251230) and pdfplumber 0.11.9
that the importers use: opening a file with its password, each page's `extract_text()`, and
the creation date. lopdf 0.48 (no default features) loads and decrypts the file; the rest is
ported: the content-stream syntax, `ToUnicode` maps, simple, Type 3 and CID fonts with the 14
standard fonts' metrics, the page interpreter, and pdfplumber's character boxes, words, line
clusters and text. Font metrics, encodings and the Adobe glyph list are generated from
pdfminer's own data by `tools/gen_pdf_tables.py`; their licences are in
`crates/dhan-pdf/THIRD_PARTY.md` and at the top of `fontdata.rs`. pdfminer quirks kept on
purpose: page text after a form `XObject` is drawn with the form's matrix until the next `cm`
or `Q`; `"` does not move to the next line; a character mapped to no text is a word of its own.

**Checked:** every PDF the Python suite opened (125 files and 18 locked ones), 9 made-up files
that reach other font kinds, operators, rotations, forms, inline images and split streams
(`tools/parity/python/record_pdf_cases.py`, one with an embedded DejaVu Sans subset), and 21
reproducers from the bug review: 173 files, every page's text, creation date and error
identical. The bug reviewer also compared every character's box with Python's on all of them
and on 20 more files, bit for bit. Broken files: 600 mangled copies and hostile files
(`tests/hostile.rs`) end quickly without a panic; the hostile tests peak at about 200 MB.

**Bug review:** a `/Rotate` near the largest integer, a `Differences` code there, and a range
ending at the largest code overflowed; a reversed `ToUnicode` range mapped one code; `c` was
missing from the operand counts and `sc`/`scn` took none, where pdfminer takes as many as the
colour space has components; a close that does not match what is open closed it anyway; a
Type 1 font header's `put` inside a procedure was skipped; a five-number `MediaBox` and a
number past 64 bits differed; a file whose `%PDF-` header is late or missing was refused. All
fixed and kept as reproducers.

**Security review:** a font mapping one code to a long text could fill memory; every page took
its own copy of shared resources; fonts and maps were rebuilt for every form drawn; the limits
reset on each page; `q` could nest without end; a long `Widths` array was read whole; resource
lookups were linear. Now: mapped text is capped (512 bytes a code, 4 MiB a map), resources are
read in place, fonts and `ToUnicode` maps are built when first used and once per document, and
one budget covers the whole document (30 million operators, 512 MiB decoded, 2 million
characters and 64 MiB of text, 20,000 forms drawn, 2,000 fonts); a stream that fails to
decode counts as 16 MiB. Files over 16 MiB are refused, and lopdf decodes at most 4 MiB per
object stream while loading. lopdf still takes many times a file's size in memory to load
it, so **phase E must run PDF imports in a worker with a memory cap and a time limit**, as
the reviewer advised.

**Deliberate differences from Python:** on damaged files Rust reads what lopdf can recover: a
stream whose `/Length` is wrong is read to its `endstream` (pdfminer cuts it at `/Length`, or
reads nothing when it runs past), and a few malformed pages that make pdfplumber raise (an
unknown glyph name in a `ToUnicode` array, an odd-length dictionary in content, an octal
escape over 255, a Type 0 font with no descendant) give text. Adobe's bundled CJK `CMap`s and
a TrueType program's own cmap are not read; no statement the app imports uses them. Listed as
item 6 below.

## C2: tables from PDFs (2026-12-26)

**Built:** `Pdf::pages()` gives each page's text and `extract_tables()`, pdfplumber's default
table finder: the interpreter now keeps painted paths as pdfminer's lines, rectangles and
curves (`paint_path`), and `table.rs` ports pdfplumber's edges, snapping, joining, crossings,
cells, tables and cell text. The pdfplumber text layer moved to `plumber.rs`; the generated
font data is now `fontdata.rs`.

**Checked:** the 81 recorded pages with tables (132 tables, 4,138 rows), a made-up file of
ruled grids drawn as lines, rectangles and curves (jittered to snap and join, merged cells,
two tables on a page, a rotated page), and reproducers: identical. The bug reviewer also
compared 3,000 fuzzed pages (grids at the tolerances, every paint operator, `-0`, forms,
offset and rotated pages): identical after the fixes below.

**Bug review:** pdfplumber averages snapped edges with Python's `sum()`, which since 3.12
adds with compensation; the plain sum could put a rule one unit in the last place off and move
a character to the next row. Ported. Running out of the shape budget stopped the rest of the
document's text: now shapes are simply no longer kept (that page and later ones give no
tables) and `texts()` keeps none at all. A failure finding tables no longer loses the page's
text.

**Security review:** cells that overlap copied the same characters into each (1 GB from a
64 KB file), and a staircase of cells made a table of 1,660 by 1,660 (7.8 GB over 121
pages). Now the document's budget also counts table cells (2 million), characters read into
cells (4 million, 64 MiB of text), and a row finds its characters by search rather than a
scan of the page. Past the budget, the tables found so far are kept. A page with more than
5,000 crossings (or 20 million pairs of edges to test) is not searched for tables; real
statements have a few hundred.

## C3: importer core, Form 16 and the tax statements (2026-12-26)

**Built:** `dhan-importers` gets the importer trait, the registry (an explicit list of
entries in place of Python's decorator), the pipeline (parse, check, deduplicate, with
Python's error joining and month hints), the deduplicators (a known set of IDs, and one that
asks the store, former IDs included), the exchange-rate check, the Indian trade helpers,
`pdf_text`, and `statements.rs`, which reads Form 26AS, the AIS and challan receipts. Form 16
is read in `dhan-itr::form16`, since it makes the ITR's own `Form16SummaryIn`; the services
pass it the PDF's text. Python's text rules moved out of `dhan-engine` into a small crate of
their own, `dhan-pytext`, now used by the engine, the ITR and the importers: whitespace,
`splitlines`, case, `int()`, `float()` with Python's error message, `repr`, number formats,
`strptime("%d-%b-%Y")` with Python's messages, and the translation of Python regexes
(`\d`, `\s`, `\w` and their opposites, `$`).

**Checked:** 1,206 recorded texts (the Python suite's made-up samples and variations of them:
lines dropped, doubled, swapped, joined and split, figures, words and line breaks changed):
Form 16, the statement parser and `basic_pay` give the same results and the same `ValueError`
messages. The bug reviewer compared about 170,000 more (mutations, grammar-built 26AS and AIS
texts, Form 16 layouts and annexures, and the text helpers on their own): no difference
beyond the accepted ones below.

**Accepted differences:** Rust's regex has no lookaround, so Python's two lookaround patterns
in the Form 16 reader are done by hand. Python's `\b` and `IGNORECASE` differ from Rust's
for a few non-ASCII characters (a combining mark after `80D`, a dotted capital I in a PAN);
real statements do not have them. Where Python crashed (an AIS entry line with too few
figures), Rust reports "Could not read this AIS". JSON that Python reads and serde does not
(`NaN`, numbers past a float's range, lone surrogates) is "not valid JSON" in the rate check.

**Bug review:** a rate list of `null` now gives Python's "must be valid JSON". Years before
1000 print unpadded in month keys and trade IDs, as Python's `strftime` does on Linux. An
empty former ID is not looked up, as in Python.

**Security review:** a Form 16 label repeated with no figures made the plain-layout reader
quadratic (12.8 s for 400 KB); a line break and a figure-free stretch are now found once.
A long deductor name copied into many rows, and AIS warnings repeating a long payer, could
use gigabytes: names stop at 1,000 characters, a Form 26AS with more than 10,000 rows of
deductor and section is refused, and a statement keeps at most 1 MiB of warnings. Python had
no such limits; no real statement comes near them. `splitlines` is lazy and `float()` no
longer copies its text into a list of characters. Debug output of results, errors and
import options leaves out PANs, account numbers, file names and messages quoting the file.

## C4: the CSV importers (2026-12-26)

**Built:** Zerodha tradebooks, SBI PPF statements, NPS statements (Tier I and II), Fidelity
open and closed lots, and IBKR Flex trades, all registered as `csv`. Python's `csv` module
(reader and `DictReader`, field limit and error messages), UTF-8 with a byte order mark and
Python's decode messages, a general `strptime`, `datetime.fromisoformat` (3.13's C rules),
`round()` to a whole number, and `sum()` as a running total moved into `dhan-pytext` and
`dhan-domain`. `py_float_str` now lives in `dhan-pytext`; the domain re-exports it.

**Checked:** 1,820 recorded files (the Python suite's made-up samples, lines and cells
changed, quotes, line breaks, bad bytes, and many kinds of user_inputs) give the same
transactions, errors, warnings, notices, closing figures and check result as Python. The
Python suite's tests of these importers are ported to `tests/csv_importers.rs`. The bug
reviewer compared about 340,000 more cases (the CSV reader, dates, numbers, rounding, decoding
and whole files).

**Accepted differences:** where Python crashed (a file that is not UTF-8 or not CSV in the
Fidelity and IBKR readers, an infinite amount in a PPF row), Rust reports an error. JSON that
serde reads differently from Python in user_inputs: integers past 64 bits are read as floats
(a ticker typed as a 23-digit number), and `-0` is read as `-0.0`; nobody types these.

**Bug review:** Python's case-insensitive patterns let `i` and `I` match the dotless `ı` and
the dotted `İ`, and Rust's did not; the pattern translator now adds them (an NPS row reading
"Closıng Balance"). `strptime` applies `%I` and `%H` in the order the format gives them. A NUL
after the `Z` of an ISO date is accepted, as Python's C code does.

**Security review:** a wide header over many short lines took time and memory in proportion
to both (a 61 KB Fidelity file used all memory); a short line now costs only its own length.
Errors were de-duplicated by a quadratic search (hours for a 10 MB file of bad rows); now by
a set. NPS added up every scheme again for each block; now one running total a scheme. New
limits Python did not have: a file of at most 32 MB and typed inputs of at most 64 KB, a
ticker or share source of at most 32 characters (each lot copies them), messages cut at 2,000
characters, and at most 1 MiB of errors, warnings or notices, with a last line counting the
rest. No real statement comes near them. Left as Python has it: an IBKR row with no TradeID
gets an ID from a hash of its fields, which a crafted TradeID in the same file could match,
dropping one row as a repeat; changing it would break matching with trades imported earlier.

## C5: the mutual fund statements (2026-12-26)

**Built:** CAMS and KFintech CAS PDFs (`cas.rs`, with `parse_cas_text` for statement text),
CDSL consolidated statements (`cdsl.rs`) and MF Central statements (`mfcentral.rs`), sharing
the CAS rules in `mf.rs`: a row's kind from its printed signs, reinvested dividends,
segregated units, face-value changes and row IDs. Python's patterns with lookaround (the
figure pattern, the scheme-code prefix, the distributor code, the accepted-row patterns) are
done by hand. `dhan-pytext` gains `py_word_view`, which lets a translated pattern's `\b` fall
where Python's does: Rust counts a Hindi vowel sign as part of a word and Python does not,
and CDSL statements mix Hindi and English letter by letter.

**Owner's fix:** a locked CAS PDF now gives "CAS PDF is password-protected – remove password
(PAN+DOB) before import" (item 1 below). A file that is not a PDF gives Python's "Failed to
parse CAS PDF: No /Root object! - Is this really a PDF?"; for other damaged files pdfminer's
wording varied, and Rust reads more of them anyway (item 6).

**Checked:** 2,871 recorded cases: CAS texts and the pages (text and tables) of CDSL and MF
Central statements, built from the Python suite's made-up statements and varied (rows dropped,
doubled, joined and edited, cells and figures changed, Hindi letters and superscripts put
in), plus the made-up PDFs read whole. The Python suite's tests of these importers are ported
to `tests/mf_importers.rs`. The bug reviewer compared about 47,000 more.

**Bug review:** superscript digits counted as digits in figures and distributor codes (now
decimal digits only, as Python's `\d`); `\b` followed Rust's idea of a word (fixed as
above); an unreadable bracketed figure gave -0.0 where Python gives 0.0; a NaN unit count
wrote `NaN` into the row ID where Python writes `nan`.

**Security review:** a long scheme name was upper-cased for every row (22 s for 280 KB of
text); it is now checked once. Names, folios and row descriptions are kept to 300 characters
(each row copies them, and a crafted statement used 1 GB), and after 1,000 rows of an unusual
kind the rest are counted in one line; Python kept all of it. Matching holdings to sections
was quadratic; it now looks only at holdings of the same ISIN. Left as Python has it: a row's
ID leaves out its direction and scheme, so a purchase and its reversal of the same amount on
one day, or two schemes in one folio, are told apart only by their order; changing it would
break matching with rows imported earlier.

## C6, part 1: NPS statement PDFs, fixed deposit advices, contract notes (2026-12-26)

**Built:** NPS statement PDFs in both table layouts, turned into the CSV statement's rows
and read by the CSV reader (`nps_pdf.rs`); SBI, ICICI and HDFC fixed deposit advices, with
the maturity check (`fd.rs`); and contract notes behind a `NoteLayout` trait, with Zerodha's
layout (`contract_note.rs`), giving trades the tradebook's IDs. `dhan-pytext` gains
`thousands_2` (`f"{v:,.2f}"`) and `py_sub_words_expand` (a `\b` substitution with groups).

**Checked:** 1,717 recorded cases (the Python suite's made-up statements, advices and notes,
their pages varied, and the PDFs read whole). The Python suite's tests of these importers are
ported to `tests/c6_importers.rs`. The bug reviewer compared about 50,000 more.

**Bug review:** a maturity figure that overflows only in the last multiplication is `inf` in
Python, which reads the advice on; Rust stopped there. The check now stops only where
Python's power raised.

**Security review:** a side-by-side NPS table with hundreds of scheme columns copied each row
once per column (3 GB): more than 16 schemes side by side is refused. Scheme names and NPS
cells are kept to 300 characters, in the CSV reader too, as each transaction copies them.
Python had neither limit. Left as Python has it: a contract note's trade ID holds no ISIN or
exchange, so two trades with one number and side on one note would be taken as one, and an
NPS row's ID holds no row count, so two identical rows on one day are one.

## C6, part 2: EPF passbooks and Paasa (2026-12-26)

**Built:** EPFO member passbooks in both layouts, with the check of the rows against the
printed totals and the shortfall recorded as TDS on interest (`epf.rs`); Paasa's "order
executed" emails, dated in New York and priced at the month's rate through the IBKR
importer's rates and check, and its weekly snapshot of holdings (`paasa.rs`). The registry
now holds the same 17 importers as Python. `dhan-pdf` can read the first page alone
(`Pdf::first_text`). `clip` moved to `text.rs`, and the parity tests share
`tests/common/mod.rs` instead of five copies of the same helpers.

**Checked:** 2,577 recorded cases (the Python suite's made-up passbooks, order emails and
snapshots, their lines varied, and the PDFs read whole). The Python suite's EPF layout tests
and the importer half of the Paasa tests are in `tests/c6b_importers.rs`. The bug reviewer
compared about 67,000 more, including every fill time from year 1 to 9999 around New York's
clock changes and IST midnight.

**Bug review:** a snapshot quantity of commas alone dropped that holding silently, where Python
stopped: it is now an error. `PaasaOrderImporter::required_months` returns an error where
Python's raised (a fill day before year 1 in New York), as IBKR's does. Left as is: a fill
time after 03:30 IST on 31 December 9999 is refused, as the date library ends there.

**Security review:** a 168 KB passbook could make 100,000 rows and 400 MB, more with four-byte
characters in the member ID and employer name, which every row copies. A passbook of more than
10,000 rows is now refused, and `clip` cuts to 600 bytes as well as 300 characters. The Paasa
security name and snapshot names are clipped, and a fill time too long to be one is not split.
Python had none of these limits. Left as Python has it: a figure of hundreds of digits reads as
infinite in a Paasa order or an EPF closing balance; phase D must store such values safely or
refuse them.

**Accepted differences:** a lower-case trade side (`buy VOO`) is refused; Python's case-blind
pattern let it through as a trade kind that cannot be stored, booked with the sale's sign.
A member ID or employer name past the clip has a different ID than in Python (none is real).

## D1: the schema and `dhan migrate` (2026-12-26)

**Built:** `dhan-store` with a 19-table schema where the Python app had 25 (STRICT tables,
foreign keys that delete a holding's rows with it, JSON checked where it is stored), opened
through `Database`, which applies migrations by `PRAGMA user_version` and refuses a Python,
foreign or newer database. Folded together: members' email addresses into `members`, cached
prices into `assets`, FD terms into `deposits` keyed by their holding, typed totals and income
by kind into `tax_years`, and the allocation plan, job runs, put-off reminders and interest
rates into `settings`. `dhan migrate <python-db> <new-db>` copies a Python database at its last
migration (a7c1e5d3b9f2) into a new one in one transaction, checks counts, foreign keys and
integrity, and only then names the file.

**Checked:** the Python app's own migrations and demo seed, plus made-up rows in every table
the seed leaves empty (`tools/parity/python/record_store.py`): every row of all 25 tables
reads back as Python wrote it (`tests/migrate.rs`), including a write-ahead log the Python app
had not checkpointed. The bug reviewer compared every column of every table.

**Bug review:** a leftover `-wal` beside the target would have been read into the new file, so
`dhan migrate` now refuses one. The error and README told the owner to start the Python app to
update its database, which it does not do; they now give `uv run alembic upgrade head`.
`Database::open` set another program's file to WAL before refusing it; it now changes nothing
until the file is known. Flags in the copied undo log are now 0 or 1, as the columns hold them.
Noted for D2: the job run times in `settings` are the computer's local clock, as the Python
scheduler wrote them, and the undo entries of holdings copied from Python have no price
columns, so the undo check must compare only the columns an entry has.

**Security review:** the copy could delete a source file named like its scratch file, and two
runs could remove each other's. The scratch file is now this run's own, made with
`create_new`, and the result is linked into place so that nothing that appeared meanwhile is
replaced. New databases are readable by their owner only (0600), and links at their path are
not followed. Views in the source are refused and `trusted_schema` is off, so a crafted file
cannot run its own queries; a migration name that is not one is not printed.

## D2: repositories, units of work and the undo log (2026-12-26)

**Built:** `dhan-ports` holds one trait per group of tables (members, assets, transactions,
valuations, deposits, statement snapshots, goals, net worth snapshots, family information, tax
years, tax payments, losses, ITR returns, imports, inbox, settings), joined as `Repos`, and a
`Store` that runs each piece of work in one transaction: kept on `Ok`, undone on `Err`, never
written by `read`. `dhan-store` implements them on SQLite (`SqliteStore`). The undo log uses
temporary triggers on the five holdings tables, so every write is recorded whichever
repository makes it; looked-up prices are left out, as they were in Python, where they lived
in another table. Changed in D1's schema, before any database was made with it: a tax year's
typed total is now nullable, since Python told "no total typed" from a total of nought.

**Checked:** the Python suite's repository tests (members, unit of work, ITR returns, loss
carry-forwards, statement snapshots), list orders tie for tie with Python's (the bug reviewer
ran the Python repositories on equal dates), an import that touches every tracked table in
every way undone back to the same rows, and every row of the migrated demo database read
through the repositories. `test_price_cache_schema` is an API schema test, for F3.

**Bug review:** losses of one year now list long-term before short-term, as Python's index
gave them. Only unique and foreign-key breaches are a conflict; other broken rules are faults.
For phase E: `Store` has generic methods, so services take it as a type parameter; the clock
gives UTC only, and the scheduler will need the local day.

**Security review:** a database file edited elsewhere could have named a column so that the
undo log's SQL ran statements of its own. Column names in SQL are now checked, and a database
whose tables, indexes, triggers or views differ from this build's schema is refused on
opening. Tracking ends with the unit of work that started it, a stored date that does not
parse gives a fixed message rather than quoting the cell, and a huge page number no longer
overflows.

## D3: the portfolio view, the trial copy and the query counter (2026-12-26)

**Built:** `Portfolio`, read once per answer through `PortfolioReads`: every holding with its
transactions, valuations, deposit terms and price, the goals and their shares, and the stored
interest rates, in seven queries however many holdings there are. It is plain data, so it
cannot write and a caller cannot change what the next one gets. `TrialCopy` copies the
database into memory with SQLite's backup, as Python's workspace did, for trying an import
before it is saved. `SqliteStore::reads` counts the queries the connection starts, for the
page budgets of Python's `test_query_counts`.

**Checked:** the Python suite's `test_portfolio_reader` (rows in the repositories' order, tie
for tie; open and closed holdings; an unknown asset; the stored rate of each day), the same
number of queries for 2 holdings as for 20, a trial copy of a database on disk in WAL mode
that starts the same and changes only itself, and stored rates kept apart by instrument. The
page budgets themselves are checked when the services and routes exist (phases E and F).

**Bug review:** rows, column positions and the choice of rate matched Python. The interest
rate setting is now read once, not once per instrument; the counter now also counts queries
that start with a comment, `WITH` or `VALUES`, and a test fails if it never counts; the copy
is made in one step, so another program writing cannot make it start over and over.

**Security review:** the undo log's triggers could have outlived a unit of work whose start
failed partway and whose error was ignored. The unit now ends tracking whenever it began,
even partly, and clears it only once the changes are taken. The counter reads statement text
as bytes, so text it cannot split no longer stops it, and it never keeps or logs the text. The
copy keeps the database's protections and its schema is checked again after copying.

## E1: returns of each holding and the portfolio pages (2026-12-26)

**Built:** `dhan-services` now has a returns strategy for each of the 12 asset types (units at
a price for shares, funds, NPS, gold, SGBs and RSUs, with each fund and gold lot's term from
the year's tax rules; passbook or valuation for PPF and property; contributions plus interest
for EPF, with the pension share apart; the deposit formulas for fixed and recurring deposits),
the portfolio pages built from one list of holdings (Holdings with its groups and totals, the
breakdown by type, the allocation against the targets, top gainers and losers, the overview,
and the history of money put in), and `ReturnsService`, which reads the portfolio once per
answer. `Clock::today` gives the computer's local date, as Python's `date.today()`.

**Checked:** a new recorder runs the Python strategies and pages on 480 made-up holdings of
every type (random purchases, sales, bonuses, lot IDs, splits, interest, valuations,
deposits matured or not, prices missing, zero or stale, debt and overseas fund ISINs) and on
the demo database, with today fixed; every figure, lot, matched sale, payment and page
matches Python's exactly for five member filters (moving today by one day gives 2,356
differences, so the check is live). The demo database is read through `dhan migrate` and the
store, and the Holdings page takes at most seven queries.

**Bug review:** 31 hand-made edge cases (sold more than bought, lots of zero units, deposits
that mature before they start, an RD from 31 January, overflowing growth rates) give
Python's figures. The NPS scheme letter is now read with Python's idea of spaces and word
boundaries, not the regex crate's. Lots page 0 is empty, as Python's slice is. Known
differences, on figures no real holding has: where a deposit or growth formula gives an
infinite number Rust leaves the holding out, while Python keeps it with an infinite value.

**Security review:** a recurring deposit with a mistyped date thousands of years away made
every page add up hundreds of thousands of instalments (48 seconds for ten); one of over 100
years is now left out as having no answer. Errors no longer quote stored lot IDs or row
numbers. The recorder refuses any database but the made-up demo one, so a real database can
never be written into the repository.

## E2: tax (2026-12-26)

**Built:** each kind of holding's gains for a year (shares, funds and gold matched first in
first out with each lot's term and rate from the year's rules; SGB sales, the RBI redemption
exemption and the coupon; RSU perquisite and gains; NPS Tier I and Tier II withdrawals; EPF
interest above the Rule 9D limit; property sold pro rata; interest accrued on deposits), other
income from Form 16s and typed figures, the tax page (gains by rate, this year's losses and
those carried forward set off, the estimate, payments, advance tax), the unrealised gains of
open lots and the harvesting suggestions. The PPF and EPF rates the Python app seeds on every
start are built in (`dhan-rules`), and a database's own rates stand beside them.

**Checked:** a new recorder builds a made-up household in a Python database at its last
migration (three members, one an HUF; typed income and totals over several years; payments;
losses carried from earlier years; Form 16s on a draft and a filed return, and one return that
cannot be read) and asks for every tax page for five years and four member filters, then the
unrealised and harvesting pages, in that order. Rust, on a copy through `dhan migrate` and the
store, gives every figure exactly, and the losses the pages record leave the same table.
Moving today by a day gives 900 differences.

**Bug review:** a database with even one rate of its own lost the seeded rates, so EPF found
no rate; the rates are now merged as Python's seeding leaves them. Typed income and payments
are checked as Python's request schemas check them (one way of giving income, known kinds,
amounts of 0 or more, payments of one of four kinds and at least a paisa, text lengths). The
page takes a year as its rules file names it; "2025-2026" finds no rules, as in Python.

**Security review:** a stored return over 2 MiB is not read on every page. The page records
losses only for a member who exists. The recorders point the app at an empty in-memory
database before importing it, and the binary fixture is rebuilt from the next seed until its
bytes pass the personal-data check.

## E3: records typed by hand (2026-12-26)

**Built:** members (a PAN of the usual shape, one member each), holdings (partial changes; a
removed holding is closed and keeps its history; the goals an open one counts towards),
transactions (purchases stored negative and proceeds positive whatever the sign typed; the
ID Python hashes from the holding, kind, date, amount and units; a new lot ID for purchases,
SIPs, contributions and vests; pages of 10, 25 or 50; a change signs the amount by the kind),
valuations, deposit terms (the maturity amount worked out unless given, again when the terms
change; matured closes the holding and back; the daily job keeps an amount already recorded),
goals (Python's checks; progress from open holdings only; the projection, and one with other
numbers), shares of holdings set out among goals (all or none, in steps of 10, adding up to
100 or nothing; a closed holding gets none; a goal goes only once no holding is shared with
another, and takes a closed holding's other shares with it), family information cards (saved
as Python's `json.dumps` writes them; a change touches only what is sent, null empties), the
list of holdings no card mentions, the entry rules (what a statement covers is imported, by
email once the mailbox is set up; the rest needs the risk seen), interest rates as Python lists
them, and the net worth snapshot (each member's total and totals by type on India's date) with
the money put in by each day.

**Changed on purpose:** the one-goal-at-a-time share routes are gone; one call sets a
holding's shares (the plan's `PUT /goals/allocations`). The mailbox message names `dhan inbox
check`. Dates typed in must be within the years the app works with (1900 to 2999); Python
takes any date from year 1. A card whose saved fields are JSON but not an object shows no
fields, where Python fails. A new holding for an unknown member is "not found", where Python
fails on the database's check. Debug output of a card leaves out what it says.

**Checked:** 13 tests, among them the transaction IDs Python's sha256 gives for two cases,
the sign rules, the paging, the deposit maturity and the daily job, the goal checks, shares,
progress and deletion, card changes and their saved JSON, the entry rule messages, the rate
order, and snapshots on India's date (20:00 UTC on 20 December is the 21st there).

**Bug review:** an empty transaction ID is worked out, as Python's `or` does; a blank card
name is refused before the card is looked up, and a projection's monthly amount and return
are checked before the goal is, as Python's request checks are; page 0 is refused; the
not-found message for a rate names the instrument as Python prints it.

**Security review:** no panic, overflow or injection was reachable. Dates are checked on the
way in (a year of -9999 sorted wrongly as text), a holding's member must exist, and a card's
contents stay out of Debug output, so out of any log line. Three findings match Python and
wait for the owner (items 8 to 10 below).

## E4: imports (2026-12-26)

**Built:** the import of a read file: matched against what is stored (mutual fund statements
from CAMS, CDSL and MF Central, rows stored before today's IDs, face-value changes; EPF months
filled in ahead; FD advices about a deposit already there; NPS rows under an earlier scheme
name; trades stored under another number; the month-end USD rate, ticker and share source a
Fidelity or IBKR file leaves out; whether a Fidelity open lots file fits the sales on record),
the preview, the trial on a copy and what it doubts (balances against the statement, the demat
account, Paasa's holdings, sales without purchases), the commit as one import batch with what
each kind of holding needs afterwards (closing a sold share, a fund's closing balance, the PPF
balance, deposit terms), the undo, and corporate actions (bonuses, splits, dividends) from
NSE notices.

**Changed on purpose:** the notices of the shares a file touches are read before the write,
so no network call holds up other writes; only names that can be NSE symbols are asked about,
at most 200 a file. A notice with a figure that cannot be used (a zero, a ratio past 1000 or
below 1/1000, a dividend past ₹10 lakh a share) is refused before anything is written; Python
failed part way, or wrote it. A preview is taken out when it is committed, so two requests
cannot save it twice, and put back when the risks are not accepted or the backup fails. At most
32 previews are kept. An unknown member is "not found" before the file is read. Files and typed
text past the size limits are refused before anything reads them. The event bus, which nothing
listened to, is gone; the unused `import_service.py` and `ppf_epf_import_service.py` are not
ported. Debug output of previews and reads gives counts only.

**Checked:** a new recorder imports 21 made-up statements in Python one after another
(tradebooks, contract notes, CAS, CDSL, MF Central, NPS, PPF, EPF, three banks' FD advices,
Fidelity, IBKR, Paasa; a second member; a statement of another PAN; an unknown importer),
each through the preview with its trial and a commit, with made-up NSE notices and USD rates,
then four undos. Rust gives the same preview, warnings, risks, notes and commit of every step,
the same undo answers, and the same holdings, transactions, valuations, deposits, fund balances
and batches at the end. Six more tests cover the guards.

**Bug review:** notices were read from the wrong first day when two shares share a name or
one ISIN comes under two names, so a commit would have asked NSE while holding the store; the
daily job now fails on a notice Python fails on, as there. **Security review:** see the
changes above; matching in CDSL and MF Central statements and trade checks no longer grow with
the square of a hostile file.

## E5: market data (2026-12-26)

What it covers: fund NAVs (mfapi.in), Indian and US share prices and USD to INR (Yahoo
Finance), gold ETFs, SGBs (NSE) and gold per gram (GoodReturns, Pune), NPS NAVs and scheme
codes (npsnav.in), SBI's daily USD rates, NSE corporate action notices and a US share's daily
history for Schedule FA. Ported from `price_feed.py`, `price_service.py`,
`foreign_market_data.py` and the NSE fetcher in `corp_actions_service.py`.

Checked against Python:
- `SequenceMatcher(None, a, b).ratio()` (NPS name matching) on 600 recorded cases, bit for bit.
- `BeautifulSoup(page, "html.parser").get_text()` (the gold page) on 1,500 made-up pages,
  exactly: tags, comments, CDATA, scripts, styles, templates, raw text elements, bs4's entity
  table and numeric references, and whitespace-only strings.
- Fetchers and the price service with canned answers (tests/market.rs).

Intended differences:
- Yahoo is read through its chart endpoint, not the yfinance package: a quote is the market
  price, or the last close; a history has no street address, so a few known US fund houses'
  addresses are filled in and others are left blank.
- Prices are looked up outside the database's lock and saved together afterwards. A holding
  deleted meanwhile gets no price.
- Only the listed sites are read, over HTTPS, and every redirect is checked against the list.
  Only NSE keeps cookies. Answers are read up to 8 MiB.
- NPS scheme codes from npsnav.in are taken only in PFRDA's shape (SM and six digits), names up
  to 200 characters and the first 5,000 schemes. NSE notices are kept within the days asked
  for, at most 1,000, with subjects cut at 500 characters.
- A lookup thread that fails counts its holdings as failed, and marks their prices stale.

Reviews: the bug review found page reading differences (a `</style>` inside a script, template
text, entities), Python's `or` fallbacks in NSE notices, SGB parsing, the message for an unknown
US ticker and the scheme list not being read again after a failure. The security review found
redirects to other hosts, cookies shared between sites and a slow pattern on a hostile page.
All are fixed and tested.

## E6, part 1: reading the statements mailbox (2026-12-26)

What it covers: which emails are trusted (the sender's domain signed it, as Gmail reports in
its own Authentication-Results header), the PDFs and CSVs in them (also in attached emails),
Paasa's order emails, opening locked PDFs with passwords made from members' details, what kind
of statement a file is and whose it is. Ported from `app/services/inbox/message.py`,
`identify.py` and the header reading of `mailbox.py`, into `dhan-importers`' `inbox` module.

Checked against Python: 300 made-up emails (senders, subjects, dates, signatures, recipients,
attached files and their SHA-256), file kinds for made-up statement texts, whose each of 102
made-up texts is, and three PDFs locked with RC4, AES-128 and AES-256 (whose password worked,
and the text). People in the cases have example.com addresses, since the personal-data check
takes no others; Gmail's rule (dots and anything after a plus ignored, googlemail.com is
gmail.com) was compared with Python by hand on four addresses, outside the repository.

Intended differences:
- Emails are read with the mail-parser crate in place of Python's `email` package.
- An empty group of recipients (`undisclosed-recipients:;`) gives no address; Python gives an
  empty one, which matches no member either.
- A locked PDF is opened and saved without its password by lopdf in place of pdfium. The file
  is read once to find which password opens it, not once per password. A kind of encryption
  lopdf cannot read counts as a damaged file, as pdfium's failures do in Python.
- At most 1,000 different holder lines of one file are matched against members, and an
  Authentication-Results header longer than 8 KB is not read (Gmail's are under 2 KB).

Reviews: the bug review found the last From, Subject and Date read where Python reads the
first, a From with several addresses or junk taken where Python takes none, dates with no zone,
`-0000` or an unknown zone name read as UTC where Python reads local time, impossible dates
kept, a real file skipped when another header held an encoded word, a text part with no type
not read as plain text, names with combining marks never matching, and quoted-printable
bodies losing spaces at line ends. The security review found holder names matched with
patterns built per line (minutes on a crafted file), nested comments stripped in quadratic
time, and every password reading the whole PDF again. All are fixed, with the cases added to
the recording.

## E6, part 2: the statement check, the schedule and their adapters (2026-12-26)

What it covers: the inbox settings (address, app password, CAMS password, birth dates and
members' addresses, the secrets kept in the macOS Keychain under the Python app's service
name `fintrack-inbox`, so they carry over), the statement check (each file tried on a copy,
saved only without doubts, after one backup; dry runs on a copy; approve, dismiss, remind
later, missing monthly statements), the schedule (prices, statements, backup, from stored
runs), Gmail over IMAP, macOS notifications, and the local copy before the inbox writes. Ported
from `inbox_service.py`, `check_service.py`, `expected.py`, `scheduler.py`, `mailbox.py`,
`secret_store.py`, `notifier.py` and `local_backup.py`.

Checked: made-up emails through a fake mailbox (trusted, ignored, duplicate, unrecognised,
saved, dismissed, dry run), settings checks, reminders, the schedule's rules and a scripted
IMAP conversation.

Intended differences:
- Gmail is read with a small IMAP client over rustls; the inbox is opened with EXAMINE (read
  only), as Python's `select(readonly=True)` does. Messages over 64 MB are refused.
- A file whose import reports errors is saved not at all, in one transaction, where Python
  saved it and then undid it (leaving an undone batch in the history).
- At most 50 files are read from one email.
- The command named in "not set up" messages is `dhan inbox setup`.
- The Google Drive backup job is not ported yet; the schedule runs it when one is given.
- Emails are fetched ten at a time and dropped once read, and one IMAP conversation may take
  at most 15 minutes, with caps on the lines and bytes of one answer.
- A scheduled job that stops unexpectedly is recorded as failed instead of ending the schedule.

Reviews: the bug review found emails taken in text order of their numbers (10 before 9) where
Gmail lists them oldest first, and the times of inbox emails copied from the Python database
read as UTC though Python kept local time (`dhan migrate` now converts them). The security
review found the backup's unfinished file could follow a link planted in the folder and was
left behind on failure, every trusted email held in memory at once, a job's panic ending the
schedule, and no cap on what one IMAP answer may hold. All are fixed. Still to do when the
server is wired (phase F): a lock file so that the CLI and the server never run a check at the
same time.

## E6, part 3: the monthly summary email and the EPF monthly fill (2026-12-26)

Ported `app/services/inbox/summary.py`, `summary_view.py` and
`app/services/epf_auto_contrib_service.py`.

- `dhan_services::inbox::summary`: `compose` builds the subject, text and HTML from `Facts`
  (read from the tracker by `SummaryService::facts`); `SummaryService::send` sends to the
  default member's first address, and `report` tells the user when it cannot go, as
  `check_and_report` does. Parity: 200 made-up months recorded from Python
  (`tools/parity/python/record_summary.py`) matched character for character until the email got its own look (2026-12-30, below), with amounts and
  masking checked on their own.
- `dhan_services::epf::EpfFillService` fills each open EPF holding up to last month and makes
  estimates again after a passbook confirms other amounts, as Python's tests check.
- `dhan_adapters::GmailSender` sends over SMTP with TLS (port 465), shared with IMAP in
  `tls.rs`. It builds the email itself: both parts in base64 (Python sends 8bit and
  quoted-printable; a reader sees the same), no `Date` or `Message-ID` (Gmail adds them).
- Differences, on purpose: an address that is not plain ASCII, or holds characters an
  unquoted address may not, is refused rather than sent; one SMTP conversation may take at
  most 5 minutes. An amount that is not a number stops the email, as Python's `round` does.
- Wiring (phase F): Python runs the EPF fill only when `EPF_AUTOFILL_ON_STARTUP=1`, at start,
  in the daily prices job and after a check saves files.

Reviews: the bug review found that on a day with two employee shares Rust took the first saved
where Python, reading SQLite's index backwards, takes the last; fixed, with a test. It also
found a NaN XIRR written `NaN%` where Python writes `nan%`; fixed. The security review found no
injection or leak in the sender, and the gaps in masking listed below (items 18 and 19).

## E7: income tax returns (2026-12-26)

Ported `app/services/itr_service.py`, `itr_json_service.py`, `itr_portfolio.py` and
`itr_archive.py` as `dhan_services::itr`: `ItrService` (prepare and seed from last year, import
a filed return, revise, attach a Form 16, a Form 26AS, AIS or challan, the pre-filled file,
settle a difference, assemble, readiness, Schedule FA values, carry-forwards, edits),
`ItrJsonService` (build, validate, generate) and `ItrArchive`. Parity: the made-up household's
returns are prepared, filled, assembled, generated, imported as filed and revised in Python
(`tools/parity/python/record_itr_service.py`) and in Rust; all 45 steps that succeed in Python
give the same returns, drafts, files and losses, and the generated file text is byte for byte
Python's (`json.dumps(indent=2)`, now `dhan_pytext::py_json_dumps_indent`).

Differences, on purpose:
- Generate builds the draft again and refuses when its figures differ from the draft kept at
  assemble (warnings, which depend on the day, aside; numbers by value). Python built the file
  from the kept draft with the newer input, which could mix the two.
- An edit cannot change which return it is (member, years); a PAN other than the member's is
  refused, since the PAN decides whose documents a return takes. Python allowed both.
- Input that cannot be used is refused naming the field, never its value (Python's pydantic
  message quoted the value). A stored input that cannot be read names only line and column.
- A decision on a difference other than ours, theirs or typed is refused (the API refused it in
  Python too).
- Saving after work done outside the write checks again that the return was not filed
  meanwhile. A filed return for a year the app does not know is refused before anything is
  saved. Schedule FA values for a year with no peak price fail, as Python's note did, but
  without its programming error.
- Archive files and folders are private to the user and made new; `~` and an empty setting
  are read as Python reads them.
- The message for a year with no bundled schema leaves out Python's folder path.

Reviews: the bug review found Python-kept drafts refused at generate (0 against 0.0), RD
deposits rounded once more than Python, and the no-peak case; the security review found the
PAN and identity fields editable by a patch, values in error messages, the Form 16 read inside
the write, a filed return changed if filed between read and save, absurd years, the whole
document in `GenerateResult`'s Debug, and archive file modes. All fixed, except as listed
below (items 20 and 21).

## F1: the server (2026-12-26)

Ported `app/main.py`, `app/api/auth.py`, `app/middleware/error_handler.py` and the
wiring of `app/api/dependencies.py` as `dhan-api` (axum) and `dhanboard-server`:
- `dhan_api::App` puts the services together from the store and the outside world (`Ports`:
  clock, web, Keychain, mailbox, mail sender, notifications, backup), as Python's dependency
  functions do; `dhan_api::router` serves `/health`, `/api/...` behind the token, `/docs` and
  `/openapi.json`, and the web app built into the binary for every other path.
- The token: `Authorization: Bearer` or `X-API-Token`, compared in constant time; empty or
  `changeme` lets every request in with one warning, as in Python. Refusals answer
  `{"detail": "Unauthorized"}` with 401.
- Errors answer `{"error": {"code", "message"}}` with Python's codes and statuses; a failure of
  the database answers a fixed message and goes to the log only.
- Start-up marks matured deposits and fills the EPF months when `EPF_AUTOFILL_ON_STARTUP=1`.
  `INBOX_SYNC_ENABLED=1` runs the hourly schedule (prices, then the snapshot; the statement
  check, then the summary email) and shows macOS notifications, as in Python.
- `dhan_adapters::SystemClock` is the computer's clock; `dhan_testkit::fakes` holds the
  stand-ins the API tests use.

Differences, on purpose:
- Interest rates are not seeded at start-up: Rust bundles them in `dhan-rules`, and the rates
  copied from a Python database are read from its settings.
- The server listens on `127.0.0.1:8000` unless `HOST` and `PORT` say otherwise, and takes
  `DHANBOARD_DB` (or Python's `DATABASE_URL=sqlite:///...`).
- Requests over 64 MB are refused before they are read.
- The Google Drive backup job is not ported (it needs Google sign-in; noted for G).
- A server on this computer answers only to `localhost`, `127.0.0.1` and `[::1]` (421
  otherwise), so a web page cannot point its own name at it. With no token, a request a web
  page sent must come from the server's own pages or from `CORS_ORIGINS` (403 otherwise),
  and the server refuses to start on an address other computers reach, or with
  `CORS_ORIGINS=*`. Python let any page on this computer's browser read and change the data.
- The token is compared as SHA-256 digests; `API_TOKEN`, the flags and the `X-API-Token`
  value are read without surrounding spaces. A token under 32 characters is warned about.
- Requests that cannot be read answer 422 `VALIDATION_ERROR` naming the part (body, path,
  query) in fixed words; Python's message quoted the value sent, which can be a PAN.
- A unique key that would repeat answers 409 `DUPLICATE` with a fixed message (Python: 500).
  The secret store failing answers 503 `SECRET_STORE_UNAVAILABLE` as in Python; the mailbox
  failing answers 502 `MAILBOX_UNAVAILABLE`, figures that cannot be worked out 422 `UNWORKABLE`.
- `GET /api/meta` gives the version and the years with tax rules in one place (Python had
  `/tax/fiscal-years` and `/itr/fiscal-years`; the route list of the plan merges them).
- The log names the method and the route of a request, never its address or query.
- The server stops cleanly on TERM as well as Ctrl-C, and binds its port before the schedule
  starts, so a second copy runs no job.

## F2: the records routes (2026-12-26)

Ported `app/api/members.py`, `assets.py`, `transactions.py`, `valuations.py`, `fd_detail.py`,
`goals.py`, `important_data.py`, `snapshots.py`, `interest_rates.py` and `entry_rules.py` as 26
routes under `/api` (`dhan_api::routes`), with request bodies read by `extract::Body`, which
names a wrong field as Python's `loc` does but never quotes the value. Parity: the made-up
household's records are entered, changed and deleted through Python's API
(`tools/parity/python/record_records_api.py`, 80 calls with manual entry on, 9 with the entry
rules on) and through the Rust API; every answer has Python's status, error code and JSON
(times aside, since Python's clock is not fixed).

The routes, merged as the plan's list of 55 has them:
- A deposit's terms go with its holding: `POST /assets` and `PUT /assets/{id}` take a
  `deposit` object, saved with the holding or not at all, and `GET /assets/{id}` answers the
  holding with its `deposit` and `valuations` (Python: `/assets/{id}/fd-detail` and
  `GET /assets/{id}/valuations`). The terms have no ID of their own: one per holding.
- `/important-data` is `/family-info`, and its list comes with the holdings no card mentions
  (`gaps`, Python's `/important-data/gaps`). `GET /important-data/{id}` is not kept: the
  list has every card.
- A goal's what-if projection is `GET /goals/{id}?monthly=&return_pct=` (`what_if` in the
  answer); a holding's shares of goals are set with `PUT /goals/allocations` alone (Python
  also had a route per share).
- `POST /snapshots/take` is `POST /snapshots`; it answers each member's total as saved, to the
  paisa (Python: the unrounded sum).
- The interest rates and the entry rule of each kind of holding are in `GET /api/meta`
  (Python: `/interest-rates/all`, `/interest-rates?instrument=&date=` and `/entry-rules`). A
  deposit at a bank whose advice is read, or a gold ETF, is still refused when it is saved.
- The list of holdings is `GET /holdings` of step F3.
- A member whose PAN is there already answers 409 `DUPLICATE` without the PAN (Python
  answered `{"detail": "Member with PAN ... already exists"}`), and a duplicate transaction
  without its hash.
- `POST /snapshots` with no members answers `{"date", "total_value_inr"}` as Python did; a
  failure is an error answer, where Python answered `{}`.
- Errors name the field of the body that is wrong, as Python's `loc` did, but never a key the
  client chose (an unknown field, a card's own fields) and never a value: a body that is not
  JSON is only "not valid JSON". A date out of range and a page size not offered no longer
  repeat the value. A body with no content type is read as JSON, as FastAPI did; one of
  another type is refused. `member_ids` takes at most 100 IDs.
- A what-if with only one of its two numbers is refused (Python's route needed both).
- `GET /family-info?member_ids=` lists only those members' gaps.
- With `ALLOW_MANUAL_ENTRY=1` the Keychain is not read for the entry rules.

Reviews: the bug review found new deposit terms checked against the holding's old type when
`PUT /assets/{id}` changes both (an HDFC deposit could be typed in), Python's 200 for the
transactions of an unknown holding, the what-if checks, times without microseconds, the
no-member snapshot answer and the content type; the security review found client keys and
values in error messages, gaps of every member under a member filter, an unbounded member
filter and a PAN in a body's Debug. All fixed, except as listed below (item 22).

## F3: the portfolio routes (2026-12-26)

Ported `app/api/returns.py`, `prices.py` and `corp_actions.py` as `GET /api/portfolio`,
`GET /api/holdings`, `GET /api/assets/{id}/lots`, `PUT /api/portfolio/targets`,
`POST /api/prices/refresh`, `POST /api/corp-actions/fetch`, and the live updates of
`GET /api/events`. Parity: `tools/parity/python/record_portfolio_api.py` calls Python's API
on the made-up demo database (197 calls: the overview, breakdown, allocation and gainers for
three member filters and two type filters, the holdings, each of the 56 holdings' returns,
price and lots, and the targets); the Rust API, on the same database copied with
`dhan migrate`, gives the same statuses, error codes and JSON.

The routes, merged as the plan's list of 55 has them:
- `GET /portfolio?member_ids=&types=&n=` answers the overview, breakdown, allocation and
  gainers together, from one read of the store (Python: four routes, each reading it all).
- `GET /assets/{id}` answers the holding's `returns` and `price` too (Python:
  `/assets/{id}/returns` and `/assets/{id}/price`); returns that cannot be worked out are
  null with `returns_message`, a holding with no price has `price` null. `/returns/bulk` is
  not kept: `/holdings` has every holding's figures.
- `/returns/holdings` is `/holdings`, `/assets/{id}/returns/lots` is `/assets/{id}/lots`,
  `/overview/allocation/targets` is `/portfolio/targets`.
- `POST /prices/refresh` refreshes one holding with `?asset_id=`, or all of them and takes
  today's snapshot (Python: `/assets/{id}/price/refresh` and `/prices/refresh-all`);
  `POST /corp-actions/fetch` likewise (Python: `/fetch-asset/{id}` and `/fetch-all`).
- A holding's row in `/holdings` leaves out the figures it has none of, where Python wrote
  null.
- New: `GET /events` sends `{"area": ...}` each time a change is saved (the first part of
  its route, `assets` after corporate actions, `prices` after the schedule's refresh,
  `inbox` after its check), so screens load again without asking every few seconds. At most
  16 streams are open at once (503 after that); they end when the server stops, and the
  server waits at most 10 seconds for requests under way. A browser's `EventSource` cannot
  send the token, so the web app reads the stream with `fetch`.
- One price refresh and one corporate actions fetch run at a time; a second answers 409
  `CONFLICT` (Python ran them side by side).
- `?types=` with a type the app does not know answers 422 (Python matched nothing); targets
  take whole numbers, `60` or `60.0`, but not text.
- A holding's answer after it is saved, or looked up, never fails because its returns or
  price cannot be read: they are null, with `returns_message`.
- A class that cannot have a target is named only if it is one of the app's classes.
- A request a page on another site sends with no Origin (an image or script loading the
  URL), which the browser marks `Sec-Fetch-Site: cross-site`, is refused when no token is
  set.

Reviews: the bug review found the server unable to stop while a screen listened, a saved
holding answered as an error when its returns failed, the EPF months added by the refresh
route (only the schedule adds them, as in Python), events sent twice or under the wrong
name, and floats refused as targets; the security review found unlimited event streams,
cross-site loads without an Origin, overlapping refreshes and the class name echoed back.
All fixed.

## F4: the tax routes (2026-12-26)

**Done:** `GET /api/tax/{member}/{fy}` (a member's ID, or `all` for the household) answers
`{summary, unrealised, harvest, harvest_message}`: Python's `/tax/summary`,
`/tax/unrealised` and `/tax/harvest-opportunities` in one answer. Unrealised gains and
harvesting are about today, so they come only with the year under way (null for other
years; `harvest_message` says why when harvesting cannot be worked out).
`PUT /api/tax/{member}/{fy}/income`, `POST /api/tax/{member}/{fy}/payments` and
`DELETE /api/tax/payments/{id}` take the member and year from the route.
`/tax/fiscal-years` is in `GET /api/meta`.

**Checked:** `tools/parity/python/record_tax_api.py` calls Python's API on the made-up
household of the tax service's parity test (61 calls: every member and year, income by kind
and as one total, payments added and deleted, and every check on them); the Rust API answers
the same statuses, error codes and JSON. Steps that differ on purpose carry `rust_status`,
`rust_code` and `why`, and the replay checks both.

**Differences:**
- A year without tax rules answers 422 `UNWORKABLE` (Python: 500 from a missing rules file).
- A year written another way (`2024-025`) answers 422 asking for `2024-25` on the tax page
  (Python: 500); income and payments take it and save it as `2024-25`, as Python does.
- Member 0 or below answers 422 (Python answered an empty page, though its gains counted
  the whole household for 0 and its losses treated 0 as a member).
- Income and payment bodies are limited to 16 KiB.
- Reading the tax page saves the year's carried losses, as in Python; it sends no change
  event (only writes do), so a screen showing losses loads them when it opens.
- If the year ends while the page is made, harvesting for the new year is left out.

Reviews: the bug review found the error for a year written another way blamed missing rules,
today read twice on the page, the replay's kept differences checked by status only, and the
route docs naming the member a number; the security review found a large income body able
to use much memory, the bodies' Debug output showing amounts and challan numbers, and a
panic's message reaching the log. All fixed.

## F5, part 1: PDFs read in worker processes (2026-12-27)

**Done:** as C1's security review asked, the server reads every PDF (uploads and mail
attachments) in a worker process: the program runs itself with `pdf-worker`, the worker caps
its heap at 1 GiB through the program's allocator (on every system, macOS included), its
address space at 2 GiB on Linux and its processor time at 60 seconds, writes no core file,
and is stopped after 60 seconds. At most two run at once; a request that waits two minutes
for a place gives up. A file the worker cannot finish is read as a file that cannot be
opened, and the reason is logged (never the file or its password). Opening a file reads its
text in the same run, or its text and tables for the importers that use tables, so most
files take one run. Without workers (tests, tools) files are read in the process, as before.
The `dhan` command must set up the same workers in phase G.

**Checked:** answers in a worker equal those in the process on the PDF cases and a locked
file (open, open with any of several passwords, text, tables, the file unlocked); a file
that takes gigabytes once loaded stops only its worker; a worker that hangs is stopped and
one that fails gives no answer; a request of another version is refused.

Review: on macOS nothing capped memory (now the allocator does); a stopped worker could
write a core file holding a statement; worker failures were not logged; each question took
its own run; the queue had no deadline; files over 16 MiB were sent before being refused;
the worker's page count was trusted; a failed thread left a worker running. All fixed.

## F5, part 2: the import and inbox routes (2026-12-27)

**Done:** `POST /api/imports/preview?source&format&member_id` (a form with `file` and, for
Fidelity lots, `user_inputs`), `POST /api/imports/{preview_id}/commit?accept_risks`,
`GET /api/imports/batches?member_ids`, `POST /api/imports/batches/{id}/undo` (Python's
`/import/preview-file`, `/import/commit-file/{id}`, `/import/batches`). `GET /api/inbox?status`
answers `{settings, status, files, missing}` (Python's four GET routes);
`PUT /api/inbox/settings`, `POST /api/inbox/test`, `POST /api/inbox/check?dry_run`,
`POST /api/inbox/files/{id}` with `{"action": "approve" | "dismiss", "member_id"}` (Python's
two routes, the member in the query), `POST /api/inbox/missing/later`. A real check counts as
the statement job's run and sends the summary email, as Python's route did. Python's
`/inbox/messages` and `/inbox/identify` are not offered: a dry run says what each waiting
file is and what would become of it.

**Checked:** `tools/parity/python/record_imports_api.py` calls Python's API from an empty
database (47 calls: made-up PPF, NPS, EPF, SBI deposit and CAS files previewed and saved, a
preview with risks saved without and with accepting them, unknown sources, formats and
previews, imports listed, undone and undone twice, the inbox page before and after settings
and a check, every settings check, put-off reminders, unknown files); the Rust API gives the
same statuses, error codes and JSON.

**Differences:**
- An unknown source or format answers 400 `UNKNOWN_IMPORTER` with a fixed message (Python
  named what was sent); a kind that is not monthly is refused without naming it.
- Previews are kept from one request to the next and taken out while they are saved, so a
  double click on Save saves once; one that was not saved (risks not accepted, a failed
  backup) is put back with its old expiry.
- Mailed files' times and the jobs' times are written as Python wrote them: local time, no
  zone, six digits of microseconds.
- Size limits: the form 33 MiB (the file 32 MiB, read piece by piece), JSON bodies of the
  inbox 16 KiB, the CAMS password 128 characters, 100 members and 20 addresses each.
- A write tells the screens about the holdings too when it can change them (a commit, an
  undo, a check, a mailed file saved); the POSTs that only read tell nothing.
- The check lock is per process, as in Python; the `dhan` command must share it with the
  server in phase G.

Reviews: the bug review found one preview could be saved twice at once (and the put-back
time reset), times in another format, a form part without a file name taken as a file, the
read-only POSTs announcing changes and holdings changes announced under other names, and a
panicking check left unrecorded; the security review found a kind echoed back, inbox bodies
and passwords without limits, form fields read whole before their limits were checked, and
the same double save. All fixed.

## F6: the ITR routes (2026-12-27)

**Done:** `GET /api/itr/returns?member_id`; `POST /api/itr/returns` prepares a return from
JSON `{member_id, fy}` (201), or imports a filed return sent as a form with `file`
(`?member_id=`, 200 with `warnings`; Python's `/itr/filed`); `GET /api/itr/returns/{id}` gives
the return with its `input` and stored `draft`, and with `?checks=true` its `readiness` and
the `validation` of its file (Python's `/readiness` and `/validation`); a part that cannot be
made is null with `{part}_message` beside it, so the return can always be shown.
`PUT .../input` and `POST .../differences/{key}` answer the return as GET does;
`POST .../documents?kind=form16|tax-statement|prefill` takes the three papers (Python's three
routes); `POST .../foreign-values`, `.../revise`, `.../assemble`, `.../generate?confirm`,
`GET .../json` as Python's. `/itr/fiscal-years` is in `GET /api/meta`. Schedule FA's values are
fetched from Yahoo and SBI's rates, as in Python.

**Checked:** `tools/parity/python/record_itr_api.py` calls Python's API on the made-up
household (85 calls: every member's returns prepared, filled, checked, assembled, generated,
downloaded, imported as filed and revised, and the refusals); the Rust API gives the same
statuses, error codes and JSON, and the downloaded file is the same bytes.

**Differences:**
- An assembled draft also gives the PF and bond interest it splits out (Python's answer model
  dropped them).
- A stored return that cannot be read answers 422 `UNWORKABLE` (Python: 500); its page still
  shows, with `input_message`.
- Only a ticker-shaped identifier is sent to the price feed; a holding without one is left
  for the user to fill (Python sent the holding's name).
- Messages do not quote what was sent: the figure's key, the file's year, a figure of a
  Form 16 or tax statement that cannot be read. At most 20 problems of an input are listed,
  and keys the user typed are not named.
- An input change is at most 1 MiB and 8 levels deep.
- A write here tells the screens about the tax page too, since a generated or filed return
  keeps the year's losses.

Python behaviour copied and worth a look: preparing a return that exists answers the existing
one with 201, as does revising one that has an open revision.

Reviews: the bug review found the page failing for a year without rules (and a save then
answered as an error), the draft built twice on every page load, a stray query breaking the
JSON prepare, and the replayer taking any Python error as "absent"; the security review found
a small input could make an error of many megabytes, several messages quoting what was sent,
and a holding's name sent to Yahoo. All fixed.

## W1: the web app's shell (2026-12-27)

**Done:** `web/`, a Vite, React, TypeScript, Tailwind, TanStack Query and Router app that the
server builds in from `web/dist`. The header (tabs, whose holdings, the status of prices and
statements, private mode, dark colours), the formatters (copied unchanged from the old
`lib/formatters.ts`), financial-year helpers, and the old addresses of single asset types,
which open Holdings with that type. Screens not moved yet say so. The API's request types are
generated from the server's OpenAPI document (`web/src/api/openapi.json`, kept equal to the
server's by a test); answers the server describes only in words are typed by hand. Screens
load again when `/api/events` says their data changed; the stream is read with `fetch`, so the
token goes in a header and never in an address.

**Checked:** 55 Vitest tests: the formatters (rupees, lakhs, crores, signs, percentages,
dates in India's time zone), the year helpers, private mode, the API client, the event stream,
and the shell rendered against a made-up server (tabs, whose holdings, private and dark
modes, the status panel, the token field, the redirects, an unknown address). A browser could
not be downloaded here, so the screens were not opened in one; the owner can see them locally
(README, "Run the app").

**Differences:**
- With `API_TOKEN` set, the page asks for the token once per tab and keeps it for that tab
  (the old app had it built into its JavaScript).
- `GET /api/inbox` answers without the Keychain (any machine but a Mac): `settings` is null
  with `settings_message`, and the rest of the page shows. Before, the whole page failed.
- Web pages carry a Content-Security-Policy that refuses inline script; every answer carries
  `X-Frame-Options: DENY`, `nosniff` and `Referrer-Policy: no-referrer`.
- Private mode also hides a negative amount, an amount's sign, and its unit (L, Cr).
- The status button says "Inbox off" with the server's reason when the server refuses the
  inbox, rather than "No connection".

Reviews: the bug review found the status not refreshed after a price update, a silent event
stream never reopened (a laptop that slept), a broken stream keeping its connection, a CRLF
split between two pieces losing an event, a token that cannot go in a header locking the tab
out, the guards' own refusals missing the new headers, and a reconnect storm against a server
that closes at once. The security review found the fonts inlined as `data:` addresses (which
the policy refused), headers missing on the docs page and the API, private mode missing
negative amounts and units, and CI running install scripts. All fixed.

## W2: the overview and holdings (2026-12-27)

**Done:** the Overview (net worth and its figures, the chart of net worth against money put in,
goals together, what needs attention, the allocation against its targets with the targets
form, each type's share and result, the best and worst holdings) and Holdings (current and
closed, grouped by type, class or owner, sorted, searched, filtered by type from the address
or the list). The old screens' components were moved over with only their imports changed;
their data now comes from the Rust routes: `/api/holdings`, `/api/portfolio?n=3` (in place of
three Python routes), `PUT /api/portfolio/targets`, `/api/snapshots`, `/api/goals`, the tax
page's `harvest` for the gains that can still be booked tax-free, and `/api/inbox`. The chart
is drawn with ECharts in place of Recharts, and loads after the figures.

**Checked:** 17 tests render the screens on the Rust server's own answers for the made-up demo
database (`web/src/test/fixtures`, captured with curl): the figures as the server worked them
out (net worth ₹2.11 Cr, gain on what is held +₹23.4 L, +12.4%, XIRR +4.0%), what needs
attention, the order of the types, the best and worst, the targets saved and the figures
loaded again, one member's figures alone, the holdings' groups, totals, closed holdings,
search, sorting and type filter, and private mode hiding every amount.

**Differences:**
- Private mode also hides an amount written in a holding's or goal's name ("Monthly ₹5k") and
  in a holding's warning.
- A screen reloads by itself when the server says its data changed; a reload that fails
  leaves no figures behind, as a first load did.
- One member's tax page failing no longer hides the other members' tax-free gains.
- Changing the type list keeps the page where it is.

Reviews: the bug review found the chart redrawn from nothing on every reload, old figures
kept beside a failed reload, one member's failing tax page hiding everyone's item, the type
list scrolling to the top, and two tests that could pass for the wrong reason; the security
review found amounts in holding and goal names shown in private mode, server sentences not
masked, and links that could point at another site. All fixed.

## W3: a holding's page (2026-12-27)

**Done:** one holding's page (`/assets/detail?id=`): its value, cost, gain, XIRR, units and
prices, the goals it counts towards, its warning, the sum of what went in and came out, a
deposit's term, the EPF pension share, its transactions page by page, its tax lots (still
held and sold), and a new value for real estate with the risk shown before it is saved. The
old app's pages of single asset types (`/stocks`, `/deposits`...) were already Holdings with
one type, and still are (W1). Its data now comes from `GET /api/assets/{id}`, which carries
the deposit terms and returns that took three Python calls, with the row of `/api/holdings`.

**Checked:** 9 tests on the Rust server's answers for the made-up demo database: a US share
(value, units, prices, five transactions), its five tax lots, a deposit's term and maturity
amount, real estate's goals and a new value saved after the risk is accepted, the EPF
pension note and paging through its 138 entries, a missing or wrong ID, and private mode.

**Differences:**
- Private mode also hides amounts in the holding's name, its goals' names, its warning,
  transaction notes and the server's messages, as on the other screens.
- A deposit whose returns cannot be worked out still shows its maturity amount, and the
  reason its returns are missing.
- Opening another holding starts its page afresh (the old page kept an open form).
- Renaming a goal reloads the holding pages that name it.

Review: found amounts left visible in private mode, a goal change not reloading the holding
page, the maturity amount lost with the returns, and tests that could pass for the wrong
reason. All fixed.

## W4: goals and family info (2026-12-27)

**Done:** Goals (progress of each goal and of all together, a new goal, the holdings in no
goal, and sharing holdings out between goals), a goal's page (its figures, its holdings, the
monthly amount and growth tried before they are saved, editing and deleting), and Family info
(cards by section, search, the holdings no card mentions, numbers hidden until asked, print,
adding, editing and deleting cards). A goal's what-if is `GET /api/goals/{id}?monthly&return_pct`
(Python: `/projection`); the cards and the gaps come together from `GET /api/family-info`
(Python: `/important-data` and `/important-data/gaps`).

**Checked:** 11 tests on the demo database's answers: the goals and their states, a new goal
sent with 12% growth, a holding shared out, a goal's figures, a what-if asked while typing and
saved only on Save, a goal deleted after a second press and the list reloaded, the family
cards and gaps, numbers shown only when asked, private mode on a card (closed and open), and
a new card.

**Differences:**
- In private mode a family card hides every digit (amounts, dates, policy numbers), in its
  name, details and notes, on screen and on paper, and is not searched by them; the old app
  hid only account-like numbers. Copy buttons are hidden then too.
- Amounts typed into a field show as dots in private mode.
- Any change made here reloads what it touched at once (a deleted goal leaves the list),
  besides the server's own event.
- Deleting a goal cannot be pressed twice.

Review: found amounts and numbers on family cards shown in private mode, the goals list
showing a deleted goal until the server's event, typed amounts visible, and a double delete.
All fixed.

## W5: tax (2026-12-27)

**Done:** the tax page for one person at a time (`?member=`): this year's tax still to pay or
an ended year's estimate, what is taxed and by which holdings, total income and the income
typed in, payments made and taken, and the Save tax tab (losses that can be used, gains that
can still be taken tax-free). One read of `GET /api/tax/{member}/{fy}` gives the year's
figures and, for the year under way, the chances to save (Python: `/tax/summary` and
`/tax/harvest-opportunities`); the years come from `GET /api/meta`.

**Checked:** 10 tests on the demo database's answers: this year's ₹28,098 still to pay and its
next advance-tax date, the interest by holding, an ended year with its link to the return,
another person chosen through the address, a payment added and a payment removed, income
changed, the losses that can be used, the reason given when there is nothing to sell, and
private mode on both tabs.

**Differences:**
- The Save tax tab says why there is nothing to sell (the server's reason) instead of
  showing nothing.
- A payment sends only the field the form shows for its kind (a challan number typed and then
  hidden by changing the kind is left out).
- A reload asked for while one is under way joins it.

Kept as the old app has it, worth a look: the income form writes 0 for a box left empty.
The page for the year under way also fails as a whole if the gains not yet booked cannot be
read (only a store error does that).

Review: found the Save tax tab blank with no reason, hidden fields sent with a payment, two
reloads after each change, and gaps in the private-mode test. All fixed.

## W6: imports (2026-12-27)

**Done:** the Imports page: the mailbox's last check and the next, a check now, the
statements waiting for a decision (save anyway for a chosen member, or dismiss), the
statements not received (remind me next month), the recent imports with undo, and the files
saved with a note. One `GET /api/inbox` gives what Python's three inbox routes gave; a file's
decision is `POST /api/inbox/files/{id}` with its action.

**Checked:** 8 tests on the demo database's answers: the waiting file and the imports made, a
file saved for the member chosen after asking (and the page and header loaded again), a file
of no known kind offered only for dismissal, a file that changed since it was shown, a
dismissal, an undo after asking, and a failed mailbox check.

**Differences:**
- A file of no kind the app reads is offered only for dismissal (the server refuses to save
  it).
- When a file changed since it was shown, the page shows it as it is now and closes the
  question; the message hides amounts in private mode.
- A failed mailbox check reloads the header's status too.
- When the imports cannot be read, the page does not say "no imports yet".

Review: found the header not reloaded after a failed check, the stale question and visible
amounts after a file changed, "Save anyway" offered for files that cannot be saved, and the
misleading "no imports yet". All fixed.

## W7: income tax return (2026-12-27)

**Done:** the ITR page: the year's return in five steps (documents, income, deductions,
review, download), Form 16, tax statement and prefill uploads, the comparison of the
uploaded figures with Dhanboard's, revising a filed return, reading a filed return in for
the next year, and the return file itself. Every screen except the overview and holdings now
loads when first opened, which takes the first download from 490 kB to 384 kB.

**Changed from the old pages:**
- Files are fetched with the token in a header and saved by the browser, since a plain link
  cannot send the token (`components/ui/Download.tsx`). The file name comes from the
  server's Content-Disposition, made safe, and a broken header falls back to a plain name.
- A stored return the server cannot read shows the server's reason, not empty steps.
- The steps open on the return as the server has it now. The cached copy is never shown
  again after leaving, because the steps copy it into a form, and an old copy would save
  over the edits made before leaving (found in review). A later reload does not reach or
  close open steps.
- Private mode now hides amounts typed into the steps and the amounts in server notes,
  warnings, checks and the comparison table (the old pages showed them).
- The Aadhaar box tells the browser not to offer to save it as a password.

**Known:** each save still reloads the return's checks, which also build the draft; this is
how the old page behaved (readiness after each save) and is quick on the demo data.

**Checked:** 113 web tests (7 for the return: the steps, working the return out before
Review and holding the file back, a Form 16 upload, starting a return, a return that cannot
be read, a download with the token in a header, and coming back after leaving).

## G1: the dhan command line (2026-12-27)

**Done:** `dhan` has the `fintrack` commands and flags: imports (PPF, EPF, CAS, NPS, Zerodha,
Fidelity lots, IBKR), `add` (deposits, property, gold, SGB, RSU, US shares, a month of EPF, a
goal with its shares, a valuation, a transaction), `add-member`, `list assets`, goal shares
(`update`, `remove`, `delete goal`), `refresh-prices`, `snapshot`, `fetch-corp-actions`,
`inbox` (`setup`, `test`, `identify`, `check`, `waiting`, `approve`, `dismiss`) and `itr`
(`prepare`, `list`, `form16`, `import-filed`, `prefill`, `revise`, `check`, `assemble`,
`generate`, `download`), plus `migrate`. `quick-start` and `backup` come in G2. Like
`fintrack`, it calls the running server, with the same lines, questions and messages; holdings
and goals are found by the closest name with Python's own `difflib` ratio.

**Changed on purpose:**
- It calls the server rather than opening the database, as `fintrack` did, so the server alone
  reads PDFs (in its memory-capped workers) and checks the mailbox (one check at a time). The
  phase F notes about giving `dhan` its own PDF workers and a lock shared with the server no
  longer apply.
- `GET /api/assets` is back (one more route): every holding as stored, for finding one by name.
  `/holdings` leaves out a holding whose figures cannot be worked out and shows an SGB as gold,
  as Python's holdings page does; Python's command line read `/assets` too.
- The address is `DHANBOARD_API` (Python: `PORTFOLIO_API`). `API_TOKEN` is sent when set, but
  only to this computer or over https; an address with a user name or password is refused, and
  a proxy from the environment is never used (it would carry the token and passwords).
- `fintrack` asked the entry rules before sending; `dhan` sends, and when the server holds a
  change back (409 `CONFIRMATION_NEEDED`) shows its reason and asks for `YES`, once per
  reason within a command. A kind that may not be typed in at all is refused with the server's
  reason. `itr generate` without `--confirm` asks at a terminal, and elsewhere says to repeat
  it with `--confirm`, as Python did.
- A holding's shares of goals add up to 100% or to nothing (the one share route, F2), so
  `add goal --asset X:50` is refused for a holding with no other goal, with the server's
  reason, where Python saved 50%. `update` and `remove` already had this rule in Python.
- `inbox list` (unread messages and who signed them) is gone with its route; `inbox test` gives
  the count, and `inbox identify` is `inbox check --dry-run`.
- New: `itr tax-statement` reads Form 26AS or the AIS, as the web app can.
- Output: errors are the server's own message (Python: `API error {status}: {detail}`);
  previews also show the importer's warnings; `snapshot` prints each member's total (Python
  printed `None — ₹0.00` once there were members); text from the server or an email is printed
  without control characters.
- The return file is written to a new file and moved into place, readable by its owner alone
  (it holds the PAN, Aadhaar and bank details); a link at `--out` is replaced, not followed.
- Flags must be written in full (`--principal`, not `--princ`), as clap reads them. Negative
  numbers are taken by every number flag, as argparse took them.

**Review (bugs and security), all fixed:** Fidelity closed lots alone were stopped before the
importer saw them; holdings left out of `/holdings` could not be found and could be made
twice; number flags refused negative values; SGB listed as gold; a proxy, an address with
`user@` or plain http could carry the token or the mailbox passwords off this computer; an
existing return file kept looser permissions; a second, different risk in one command went
through on the first `YES`; server text could carry terminal control codes. The EPF IDs match
Python's command line but not the importer's: item 24 below.

**Checked:** 12 tests run the commands against a real server on an empty database (members,
an import with and without its questions, closed Fidelity lots alone, deposits and purchases,
the risk question and a refusal, an EPF month twice, goal shares, a return to its checks,
prices and the mailbox, the token, and passwords over plain http), and 16 unit tests for the
flags, names, EPF IDs (against `hashlib.sha256`), rates, addresses and the form.

## G2 part 1: quick-start and the demo database (2026-12-27)

**Done:** `dhan quick-start`, the first-time wizard, asks as `fintrack quick-start` did: the
member (made when there is none), then each kind of file (PPF, EPF, CAS, NPS, Zerodha,
Fidelity lots, IBKR) and each kind typed in (FD, RD, gold, real estate), with the same
questions, three tries at a wrong answer, and the same closing lines. With holdings already
saved it only lists the commands. `dhan demo NEW-DB` writes a new database holding the
made-up demo household (the one `tools/parity/reference/store/demo.sqlite` holds, which the
Python app's demo seed wrote), built into the program.

**Changed on purpose:** the end of input stops the wizard with a message (Python stopped with
an error); `~/` in a path is read as the home folder, as Python's `expanduser` did. The
compounding answer is checked like the other answers (Python sent whatever was typed and the
server refused a wrong one), and a date typed without leading zeros is sent with them. The demo
database is written into a new private folder, removed afterwards.

**Review:** three wrong answers ended the whole wizard (Python says "Add failed" and goes on),
the PAN question lost Python's own message, amounts were read more strictly than Python's
`float()`, the Fidelity and IBKR imports checked the rates before the member, and the demo's
temporary file had a guessable name in the shared temporary folder; all fixed. The
Python seed scripts and `migrate_sqlite_to_postgres.py` are not ported: the demo household is
the seed, and Dhanboard keeps SQLite only.

**Checked:** a test walks an empty household through the wizard (a wrong PAN and a wrong
amount once, a PPF file, an FD, gold), the household with data, and the end of input; another
makes the demo database and refuses to write over it.

## G2 part 2: the Google Drive backup (2026-12-27)

**Done:** copies of the database in Google Drive, as `backup.py` made them: a consistent
SQLite copy (with what is still in the -wal file), gzipped, uploaded into the folder
`GOOGLE_DRIVE_BACKUP_FOLDER` (default `financial-tracker-backup`, Python's), which is made
when missing. `dhan backup [--folder]` asks the server for a copy; the first time, it signs in
to Google in a browser on this computer. The schedule's backup job (after a statement check
or an import, a day later after a failure) runs once a sign-in is kept, as Python's did. New
routes: `GET`/`POST /api/backup`, `POST /api/backup/sign-in`, and `/oauth/google`, where
Google sends the browser back (61 under `/api` in all).

**Changed on purpose:**
- The server signs in and keeps the sign-in, not the command line: `dhan` only calls the
  server. Google sends the browser back to the server's own address on this computer
  (`localhost` or `127.0.0.1` only), with PKCE and a one-time `state` that expires after ten
  minutes; that `state` is what lets the return page in without the API token. A sign-in is
  started and finished only from this computer (the connection's own address, not the `Host`
  it names), so another machine on the network cannot sign the server in to its account.
- The Google account signed in is shown (`dhan backup`, the return page, `GET /api/backup`),
  so copies going to the wrong account are noticed. A kept sign-in is replaced only on
  `dhan backup --sign-in-again`; Python's way was deleting `token.json` by hand.
- A sign-in Google has withdrawn is forgotten, as Python removed `token.json` then, so the
  next `dhan backup` asks for a new one. Google refusing the app's client ID or secret is
  reported as a setting to fix, not as a sign-in to redo. An access token Google ends early
  is renewed once before the copy is given up.
- A copy made by hand counts as the schedule's backup run, so the schedule does not make
  another straight after; a scheduled copy waits for one made by hand rather than failing.
- `dhan` opens the sign-in address only when it is Google's own (`https://accounts.google.com/`),
  and does not wait for the browser to close.
- The `drive.file` scope only sees what this Google client made: Python's existing folder is
  found only when `GOOGLE_CLIENT_ID` is the client Python used; with a new client a new folder
  of the same name is made.
- Drive's size for the upload is checked against the copy sent; a copy cut short counts as
  failed. Copies left behind by a run stopped halfway are removed after an hour.
- The lasting sign-in (Google's refresh token) is kept in the Keychain, never in a file;
  Python wrote `~/.financial-tracker/token.json`. Where there is no Keychain (Linux, Docker),
  the backup says so, as the inbox does. A sign-in kept by the Python app is not read: sign in
  once more with `dhan backup`.
- `GOOGLE_CLIENT_SECRET` stays in `.env`, as in Python: Google treats a desktop app's client
  secret as not confidential. It is kept out of logs and debug output all the same.
- Copies are named `dhanboard_backup_<local time>.db.gz` (Python: `portfolio_backup_...`), so
  the two apps' copies in one folder are told apart; a Dhanboard copy is a Dhanboard database.
- One copy at a time; a second request while one runs is refused.

**Checked:** the sign-in, the kept sign-in, a withdrawn one, the folder found or made, and the
upload (decompressed back to the database's bytes) against a stand-in Google on this
computer; the routes and the return page with a stand-in Drive (no token needed there, a
wrong `state` refused, the page escaping what it shows, the API still behind its token and
cross-site requests still refused); `dhan backup` signing in the first time and not the
second; the snapshot leaving no file behind; the settings.

## G3: Docker image, login agent and docs (2026-12-27)

**Done:** a `Dockerfile` for one container (the web app built into the server, plus `dhan`, on
distroless as a user without rights, the database in the `/data` volume) and a CI job that
builds it and checks it starts, refuses to start without a token, serves the app and runs
`dhan`. `tools/login_agent.sh` starts the server at login on a Mac, as Python's
`scripts/login_agent.sh`. New docs: `docs/architecture.md`, `docs/glossary.md` (from Python's
`CONTEXT.md`) and `docs/tax-rules.md` (from `docs/taxation_rules.md`, with the Rust paths). The
README covers Docker and the agent, and the old Next.js app (`legacy-frontend/`) and its CI
job are gone.

**Changed on purpose:**
- Python's image ran as root on Cloud Run with any token; this one runs without rights, sends
  only the source it needs to Docker (an allowlist, so no database, `.env` or statement in a
  checkout reaches the image or its cache), and keeps the port to this computer in the README.
- With `HOST` other than this computer (as in Docker), the server now refuses an `API_TOKEN`
  shorter than 32 characters; Python took any token. On this computer a short one still only
  gets a warning.
- The login agent runs the release binary rather than `uv run uvicorn`, and logs to
  `~/Library/Logs/dhanboard.log`. As in Python, its `INBOX_SYNC_ENABLED=1` and
  `EPF_AUTOFILL_ON_STARTUP=1` win over `.env`.
- Log lines have colours only on a terminal.

**Checked:** the image built here and run as CI runs it (refused without a token and with a
short one; health, the token, the web app, `dhan list assets` in the container, the demo
database in a new volume); the agent with `shellcheck`; the docs' claims against the code and
the tax-rate files. One security review; its points (the ignore list, the token file kept out
of the repository, the example command, short tokens, the CI check, a glossary line) are fixed.

## G4: parity and performance report (2026-12-27)

**Done:** `docs/parity-and-performance.md`: what was checked against the Python app and how,
the timings of both apps on the same made-up demo database, and the switch-over checklist for
the owner's own data. `tools/bench/run.sh` starts both apps side by side and
`tools/bench/compare.py` times the reads the parity recordings pair up and the previews of the
made-up statements; `--reads-only` changes nothing, for timing both apps on real data at home.

**Measured:** all 233 read steps 2.7 times faster, the overview 29 times (one call in place of
five), statement previews 3 to 8 times, start 40 times, memory a sixth. The numbers are in the
report; the run's step-by-step file stays in `target/`, outside the repository.

**Checked:** the bench run twice with the same results; the report's figures against the run and
the code (routes, tables, test counts, the Keychain entries both apps share, the settings
names). The review agents could not run for this step (a usage limit); the report changes no
code the app runs.

## H1: the 18 Python behaviours the owner asked to fix (2026-12-28)

The owner asked to fix items 7 to 24 under "Python behaviour to confirm with the owner"; what
each fix does is listed there. The parity tests replay the Python recordings as before; where a
fix makes Dhanboard differ, the test names the case and expects the fixed answer (`DECIDED` in
`dhan-api/tests/common`, `parity_summary.rs` and `parity_inbox.rs`), and the recordings stay
untouched.

Reviews: the bug review found that the first fixes missed some places (a file for nobody still
reached members' holdings in three matchers and the trial import; the same filed return imported
again rewrote its losses; the web app read the API's stored times as local); the security review
found that the email mask hid too little (masked and grouped numbers, spaced PANs, UPI IDs,
named account and folio numbers) and too much (year pairs), that a decoded file name could carry
direction-changing characters or a path, and that a deposit's terms were not checked when its
holding's type changed. All are fixed, each with a test.

Checks: `cargo test --workspace` (every test passes), clippy with warnings as errors, the layer
check, `cargo deny`, and the web app's lint, type check, 114 tests and build.

## Downloads PR 2: first run (2026-12-28)

**Done:** `dhan quick-start` ends by offering statements by email: "Import statements from email
by themselves? (y/N)". It asks only at a terminal, with no mailbox set (an address and its app
password), where this machine can keep passwords, and where they would go only to this computer
or over https. Yes runs the same steps as `dhan inbox setup`; no, or the end of input, says how
to do it later. The Imports page suggests the same while no mailbox is set, or shows why it
cannot be set up here (`settings_message`); the suggestion can be dismissed for good in that
browser, the reason until the page is left. An Overview with nothing saved for the household
offers the demo and `dhan quick-start`, each with its command.

**Changed on purpose:** `fintrack quick-start` ended with its closing lines; `dhan quick-start`
adds the mailbox offer after them, on both of its endings (after the questions, and after the
list of commands when holdings are already saved). A failed mailbox setup there says that what
was added is kept and how to try again.

## Downloads PR 3: backup to a folder (2026-12-28)

**Done:** `BACKUP_DIR`, the full path of a folder that is already there, makes `FolderBackup`
(dhan-adapters) the server's `Offsite`: each copy is the same consistent snapshot the Drive
backup uses, written under a temporary name and renamed, `dhanboard_backup_<UTC time>Z.db` (UTC
so that name order stays time order across time zones and clock changes), and the newest 6 are
kept, never the copy just made; only files with that exact name are deleted, and an old copy
that cannot be removed is logged without failing the backup. It needs no sign-in, so the
schedule runs it once `INBOX_SYNC_ENABLED=1`; a missing folder fails with a message naming
`BACKUP_DIR` and is tried again a day later. With Google set too, the folder wins and the log
says so. A request cannot choose the folder: `POST /api/backup?folder=` is refused for it.
`GET /api/backup` and `POST /api/backup` answer `place` (`folder` or `google_drive`).

**Changed on purpose:** the copy is the database file itself, not gzipped as in Drive, so that
restoring is copying it over `dhanboard.db`. The job's name in notifications, the messages and
the Imports page say "backup", not "Google Drive backup".

## Downloads PR 4: Windows (2026-12-28)

**Done:** CI builds and tests the workspace on `windows-latest` too (762 of the 770 tests; the rest
check Unix file modes, links and the macOS login agent). A release adds
`dhanboard-windows-x64.zip`, tried like the others by `smoke.sh` in Git's bash; then, on the same
runner, `follow-guide-windows.ps1` follows `START-HERE-windows.txt` in Windows PowerShell:
checksum, start, demo, own data, update. Fixed for Windows: the PDF workers' Unix-only limits
(no core files, processor time) are skipped there, and the wait stops a worker as before; `~` in
`ITR_ARCHIVE_DIR` and in quick-start paths is the user's profile folder; `dhan` opens a sign-in
page with the system's URL handler; `.gitattributes` keeps every file's line endings as stored,
so the recorded answers and CRLF data files read the same on every system. `/api/meta` answers
`system`, and the empty overview gives PowerShell commands when the server runs on Windows.

**Limit:** Windows has no Unix file modes, so the database, backups and ITR archive are as private
as the folder they are in; the guide says to keep the folder inside the user folder.

## First-run bugs (2026-12-29)

**Deliberate differences**, found by trying the v0.1.0 download:

- With no token, a link followed from another site opens the app: a GET that the browser
  marks as a page opened in a tab (`Sec-Fetch-Mode: navigate`, `Sec-Fetch-Dest: document`).
  The API, frames and files loaded by another site are still refused.
- `dhan add goal` ends with an error when a holding could not be given its share (Python
  printed it and reported success). The goal is still made.
- `dhan add sgb` warns when the name is not an NSE symbol, by which a bond's price is found.
- The overview names each current holding with no value, which net worth leaves out.
- `dhan demo` gives its copy a net worth history that ends on the day it is made, and leaves out
  the recorded placeholder tax returns. The recorded database itself is unchanged.

## Past statements in the browser (2026-12-29)

**Deliberate differences**, asked for by the owner for the first-time setup:

- Files can be uploaded with a statements mailbox set up. Python refused the kinds the mailbox
  reads. A file that also came by email adds nothing: its rows have the same IDs.
- `POST /api/imports/files` tells a file by its content, as the mailbox does, and opens a locked
  PDF with a member's PAN or a password sent with it, which is not kept. It refuses a file that
  names another member. `POST /api/imports/preview` reads files as before.

## Started by a double-click (2026-12-29)

**Done:** `--open` (what the double-clicked files run) opens the browser, joins a Dhanboard already on the port, and turns the
schedule on unless `INBOX_SYNC_ENABLED` says otherwise. With no `DHANBOARD_DB`, a new database goes in the system's usual folder;
one in the folder started in, or beside the program, is still used first.

**Different from Python:** with no mailbox set up, the schedule skips the statement check. Python's failed, and notified, every hour.

## Schedule FA by lot, and Table A2 (2026-12-30)

- "Work out values" makes one Table A3 row for each vesting or purchase, where Python made one for each company. The
  initial value is the price in dollars at SBI's rate of that day, where the portfolio knows the price; Python added up the
  recorded rupee costs. A row the person gave their own figures stays as it is.
- Table A2 is new: `foreign_accounts` in a return's input and draft, left out when there is none, so inputs and drafts
  without one read as Python's. A filed return's accounts are read too. The recorded answers are unchanged.

## Loans in the summary email (2026-12-30)

- Net worth in the email is the holdings less what is owed on the Family page's open loans, as on the Overview,
  and a Loans section follows the holdings. The change since a month ago is of the holdings, and says so, because
  the loans' past balances are not kept. With no loans the email is as before. Python left loans out.

## The summary email's look (2026-12-30)

- Asked for by the owner: Dhanboard's name in the subject and as the sender, the logo (carried in the email), a
  preview line with no amounts, and a sentence where goals or last month's figure are missing. Python left both
  parts out. What the email says otherwise is unchanged: `parity_summary.rs` compares its words, not its HTML, with
  the 200 recorded emails.

## Who gets the summary email (2026-12-30)

- With no default member, the summary goes to the first member who has an address. Python sent nothing and
  said nothing, and members added in the app are never the default, so a new household never got the email.
  With a default member nothing changes: they get it, or no one does.

## No other web page by default (2026-12-30)

- `CORS_ORIGINS` left out lists no pages. Python's default was `http://localhost:3000`, its old frontend's
  development server; with no token, whatever ran on that port could read and change the data. `.env.example`
  no longer sets it. A page that needs access is listed by its address, as before.

## Python behaviour to confirm with the owner

Possible bugs in the Python app, found while porting. Rust matched Python until the owner decided.

**Decided 2026-12-28: the owner asked to fix all 18 of items 7 to 24.** All are fixed in H1;
each has a test, mostly in the `owner_fixes.rs` files of `dhan-services` and `dhan-importers`.
- Item 7: a loss with a filing date, or a remainder set by hand, is kept when the tax page is
  opened. A return generated here also dates its losses, so its figure stands until it is
  generated again.
- Item 8: changing a transaction's kind re-signs the stored amount; a transaction typed by hand
  is renamed to the ID of its new values, refused as a duplicate if that ID is taken.
- Item 9: deposit terms are checked when made, changed, and when the holding's type changes:
  FD or RD matching the holding, principal above 0, a rate above 0 and at most 100%, maturity
  after start, a maturity amount above 0 when given.
- Items 10 and 22: the rules look at the deposit's stored bank when none is sent, and a change
  is checked again as the holding is after it.
- Item 11: NSE's notices reach Indian shares only.
- Item 12: a file with no member matches only holdings with no member, in every matcher.
- Item 13: a price or NAV of 0 or below is not saved.
- Item 14: an encoded file name is decoded; control, formatting and path characters are
  dropped, and the name is cut to its last 255 characters.
- Item 15: mail with an `X-Gmail-Fetch-Info` header is not trusted by its signatures.
- Item 16: a file that prints a labelled PAN of nobody in the tracker is refused, whatever
  password opens it.
- Item 17: a member's own address needs a signature of exactly its domain.
- Item 18: the email masks file names, emails and UPI IDs, PANs in any case and spacing,
  masked numbers (`XX-1234`, `XXXX XXXX 1234`, `*7777`), numbers after `Account`, `A/c`,
  `Folio`, `Card`, and grouped numbers; years and dates stay. The FD's bank is masked too.
- Item 19: months filled are counted as months; a holding with no account is named by its own
  ID, so two such holdings are both filled.
- Item 20: a filed return is never written over: a revised file is added beside it, a second
  original is refused, and the same file again changes nothing.
- Item 21: a Form 16 of another PAN or year is refused.
- Item 23: the web app shows a plain day as written. The first fix also read every time without a
  zone as UTC, which showed the schedule's and the mailbox's times 5½ hours ahead: those are the
  computer's own time, as in Python, and are now shown as they are. UTC times are sent with a Z.
  **Cause found later the same day:** jiff was built without its `tz-system` feature, so
  `TimeZone::system()` was UTC and the "local" times were UTC. The feature is on now, with a test.
  A database migrated before this has its emails' `received_at` in local time, marked as UTC.
- Item 24: `dhan add epf-contribution` names a month by the EPF account, as the importer does.

**Decided 2026-12-26: the owner asked to fix all five.** Where each fix stands:
- Item 1 (locked CAS PDF message): fixed in C5 (`CAS_LOCKED`).
- Item 2 (year labels): already stored in the normal form since A3.
- Item 3 (grandfathering): the rule is s.55(2)(ac), checked on incometaxindia.gov.in (Finance
  Act 2018): cost is the higher of the actual cost and the lower of the fair market value on
  31 January 2018 and the sale price; that value is the day's highest price on a recognised
  exchange (the last earlier trading day's if none), or a fund unit's NAV on that day. The
  engine's `tax_cost_basis`, the draft and Schedule 112A already apply it when the price is
  given; phase E fills the price when porting the tax-gains strategies, and lets it be typed
  where no price is stored.
- Item 4 (employer NPS): fixed in `deductions::employer_nps`; test `owner_fixes.rs`.
- Item 5 (challan dates): a date not written YYYY-MM-DD is refused before a file is made, and
  dates are compared as dates; test `owner_fixes.rs`.
- Item 6 (damaged PDFs): the owner chose on 2026-12-26 to keep reading them; nothing changes.

1. `app/importers/cas_importer.py:103`: the "CAS PDF is password-protected" message looks for
   "encrypt" or "password" in the error text, but pdfplumber's error for a locked PDF has empty
   text, so the message never shows and the raw error is raised instead. (Found in A2.)
2. `app/api/tax.py:33-38` (`set_income`, `add_payment`): the year label is checked with
   `parse_fy` but stored as typed, so `2024-025` and `2024-25` become two different years. Rust
   stores the normal form `2024-25`. (Found in A3.)
3. Grandfathering (s.112A) is never applied: `services/tax/strategies/fifo_base.py:117` passes no
   31 January 2018 price, so equity bought before 1 February 2018 is taxed on its actual cost,
   and the ITR shows a warning for each such lot. Rust keeps this until decided. (Found in B1.)
4. `app/engine/itr/deductions.py:94-99` (`employer_nps`): each Form 16's share of the
   employer's NPS is capped at the whole claim, not at what is left of it. With two employers
   reporting 60,000 and 40,000 and a typed claim of 30,000, the salaries carry 30,000 each,
   60,000 in all, and Schedule S shows twice the deduction. Rust keeps this until decided.
   (Found in B5.)
5. `app/engine/itr/schedule_taxes_paid.py` (`problems` and `build`): a challan date typed as
   `20260315` or `2026-W11-7` passes the check, since `date.fromisoformat` reads it, but is
   written into the file as typed, which the form's YYYY-MM-DD pattern refuses, and a payment
   made in March counts as self-assessment tax instead of advance tax, because the dates are
   compared as text. Rust keeps this until decided. (Found in B6.)
6. Damaged PDFs (found in C1): pdfminer reads nothing, or stops with an error, on some broken
   files (a wrong stream `/Length`, a few malformed font or content details) where Rust,
   through lopdf, reads the text. Rust keeps the more forgiving reading unless the owner
   would rather match Python's failures.
7. `app/services/tax_service.py` (`_record_carryforward`): opening the tax page writes the
   year's unused loss over any loss row of that year and kind, unless an imported filed return
   covers the year. A loss typed from a filed return (with its filing date), or one whose
   remainder was adjusted, is replaced on each visit. Rust keeps this until decided. (Found in
   E2.)
8. `app/services/transaction_service.py` (`update`): changing a transaction's kind without
   sending the amount keeps the old sign, so a purchase changed to a sale stays stored as money
   paid in, and returns and tax read it the wrong way round. The ID stays the old one too. Rust
   keeps this until decided. (Found in E3.)
9. `app/schemas/fd_detail.py`: deposit terms are not checked. A maturity date before the start
   date gives a maturity amount of 0, and a principal of 0 or less, any rate, terms on a
   holding that is not a deposit, or a deposit kind other than the holding's are all saved. Rust
   keeps this until decided. (Found in E3.)
10. `app/api/fd_detail.py` (update) and `app/services/entry_rules.py` (`allow_change`): the
    rule for a deposit only looks at the bank sent with the change, so changing an HDFC, ICICI
    or SBI deposit without sending its bank needs only a confirmation, though its advice is
    imported. Rust keeps this until decided. (Found in E3.)
11. `app/services/imports/post_processors/stock.py`: NSE's notices are applied to US shares and
    RSUs too, by their ticker. A US ticker that is also an NSE symbol (an ADR such as INFY) would
    get the Indian company's bonuses, splits and dividends. Rust keeps this until decided. (Found
    in E4.)
12. `app/services/imports/orchestrator.py` (`_find_or_create_asset`): a file imported with no
    member is matched against every member's holdings, so its rows can land in another member's
    holding. Rust keeps this until decided. (Found in E4.)
13. `app/services/price_feed.py`: a NAV or price of zero or below from mfapi.in, npsnav.in or a
    last close is saved as the holding's price, so the holding shows no value until the next
    refresh. Rust keeps this until decided. (Found in E5.)
14. `app/services/inbox/message.py` (`attachments`): a file whose name is written as an encoded
    word (`=?utf-8?b?...?=`, which some mailers use for names that are not plain ASCII) is
    skipped, because the name is not decoded and so does not end in `.pdf` or `.csv`. Rust
    keeps this until decided. (Found in E6.)
15. `app/services/inbox/message.py` (`distrust_reason`) with `mailbox.py` (`dkim_domains`): the
    first Authentication-Results header is taken as Gmail's. For mail Gmail receives itself that
    holds, but mail brought in by Gmail's "Check mail from other accounts" (POP) or copied in
    over IMAP can carry a header the sender wrote first, which would then be trusted. Such mail
    has an `X-Gmail-Fetch-Info` header and could be refused. Rust keeps Python's behaviour until
    decided. (Found in E6's security review.)
16. `app/services/inbox/identify.py` (`find_member`): a password made from a member's details
    that opens a file decides whose it is, even when the file prints a PAN that is no member's.
    The passwords (four letters of the name and a date) can be shared by people outside the
    household. Rust keeps this until decided. (Found in E6's security review.)
17. `app/services/inbox/message.py` (`distrust_reason`): an email from a member's own address is
    trusted when any subdomain of that address's domain signed it, where an exact match would
    be stricter. Rust keeps this until decided. (Found in E6's security review.)
18. `app/services/inbox/summary.py` (`_safe`): the monthly email is meant never to show an
    account or folio number, but the mask needs a digit followed by four more digits or Xs.
    So `XXXXXX7777`, `****5678`, `1234 5678 9012`, `SB12345678`, `Folio 1234567/89` (shown as
    `…/89`), a PAN inside a file name (`CAS_ABCDE1234F_2026.pdf`) or in lower case, and file
    names themselves get through. The FD's bank, typed by hand, is not masked at all. Rust
    matches Python until decided. (Found in E6's security review.)
19. `app/services/epf_auto_contrib_service.py`: the count of months filled is rows over three,
    so months without a pension share are undercounted (two months of two rows count as one).
    Two EPF holdings with no identifier and the same amounts get the same row IDs, so only the
    first is filled. Rust matches Python until decided. (Found in E6's bug review.)
20. `app/services/itr_service.py` (`import_filed`): importing a filed return again overwrites the
    filed one on record (the first return, or the latest revision), where adding it as a new
    revision or refusing would keep the earlier file. Rust matches Python until decided.
    (Found in E7's security review.)
21. `app/services/itr_service.py` (`attach_form16`): a Form 16 of another PAN or year is only
    warned about and still added; the other documents are refused. Rust matches Python until
    decided. (Found in E7's security review.)
22. `app/services/entry_rules.py` (`allow_change`): a change is checked against the holding as
    stored, so some changes are typed in where the rules would have the statement used: a gold
    holding given a gold ETF's ISIN as its identifier, a deposit's bank changed to one whose
    advice is read once it has terms, and transactions, valuations or closing of a deposit
    at such a bank (its bank is not looked at). Rust matches Python until decided; checking
    the holding as it will be after the change would close these. (Found in F2's security
    review.)
23. The old frontend's `formatDate` (`lib/formatters.ts`) reads a day from the API as midnight
    where the browser is, then writes it in India's time zone; in a browser east of India (say
    Singapore) every day shows as the day before. Dhanboard's web app matches until decided.
    (Found while moving the formatters in W1.)
24. `cli.py` (`add epf-contribution`): a month typed in is named by the household member and
    the month (`epf_` + SHA-256 of member, kind, MMYYYY, paise), while the passbook importer
    and the monthly auto-fill name the same line by the EPF account number. A month typed in
    and later imported or auto-filled is therefore saved twice. `dhan` names it as Python
    did until decided; the fix would be to name it by the account, as the importer does.
    (Found in the G1 review.)

## The demo household's holdings invented afresh (2026-12-30)

The Python app's demo seed was modelled on its author's own holdings: some dates, units and names were
the same. `tools/parity/python/invent.py` now gives the seeded database other companies, funds, banks,
dates, units and amounts before anything is recorded from it. The ids and the number of rows stay.
The demo's digital gold was bought by the ten grams and priced by the gram; it now uses grams for both.

**Recorded again** with the Python app at the same commit: `store/demo.sqlite`, `store/rows.json`,
`returns/demo.json` and `api/portfolio.json`; and from the Rust server, the web tests' answers.
No code that works out a figure changed.
