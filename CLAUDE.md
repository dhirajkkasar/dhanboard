# CLAUDE.md

Guidance for anyone, human or agent, changing this repository.

## What this is

Dhanboard is a local-first investment portfolio tracker for an Indian household: a Rust server with a
React web app built in, and the `dhan` command line. The recorded answers under `tools/parity/reference`
pin its behaviour: a change that makes one of those tests fail is raised with the owner first.
Financial and tax rules are checked against official sources when unclear.

## Layers

Crates depend inward only. `tools/check-layers.sh` enforces it in CI.

| Crate | May use |
| --- | --- |
| dhan-pytext | nothing |
| dhan-domain | pytext |
| dhan-rules | domain |
| dhan-engine | domain, pytext, rules |
| dhan-itr | domain, pytext, rules, engine |
| dhan-ports | domain |
| dhan-pdf | nothing |
| dhan-importers | domain, pytext, rules, pdf |
| dhan-store | domain, ports |
| dhan-services | domain, pytext, rules, engine, itr, ports, importers |
| dhan-adapters | domain, ports |
| dhan-api | domain, ports, services |
| dhanboard-server | everything (it is the composition root) |
| dhan (CLI) | domain, pytext, store; api and ports in its tests (it calls the server over HTTP) |

- domain, pytext, rules, engine and itr are pure: no database, network, clock or file access.
- Services see only traits from dhan-ports. Only `apps/dhanboard-server` names concrete types.
- The API layer has no business logic and no SQL.
- dhan-testkit is a dev-dependency only, and only of integration tests in `tests/`. A crate's own
  unit tests never use it: testkit depends on that crate, so the unit tests would see two copies
  of its types.

## Rules

- **Unsafe code:** forbidden in every crate. If a binding ever needs it, the exception is agreed
  first and the workspace lint is relaxed for that one crate only.

- **Money:** `Paise` (signed `i64`) everywhere inside; `Inr` (decimal rupees) only at the API edge.
  Amounts from outside are limited to ±₹10^13 (`Paise::new`, `Paise::from_rupees_f64`), and
  release builds stop on overflow. Rupees become paise through `Paise::from_rupees_f64` (halves to even).
  Floats only for units, rates and XIRR.
- **Dates:** `jiff` (chrono is flagged unmaintained). Dates from outside go through
  `dhan_domain::check_date`; financial years are `Fy`/`Ay` within 1900..=2998.
- **PAN:** `Pan` has no `Display` and a masked `Debug`, so it cannot slip into a log line. Use
  `as_str()` only where the whole PAN is needed (API, ITR file).
- **Bundled rules:** tax rates, ITR schemas, the AMFI scheme list and the empty TT Buy table live
  in `crates/dhan-rules/data/` and are compiled in. Readers refuse unknown keys, repeated keys
  and impossible values; `tools/parity/reference/rules.json` pins what is read from them.
- **Stored IDs must not change:** `stable_hash` for SHA-256 IDs and `py_float_str` for floats
  inside them. A changed ID makes a statement import twice.
- **Float results must stay the same:** keep each sum as it is, either `dhan_domain::py_sum`
  (compensated) or `+=` in a loop, and round with `py_round` (halves to even on the exact value).
  Keep the operation order, and the `min`/`max` argument order where NaN could reach them.
- **No duplicated helpers:** number, date, financial-year, hashing and masking helpers live in one
  place each. Look before adding one.
- **Tests first:** write the failing test, then the code.
- **No personal data:** test data is made up. A PAN used in tests goes in `tools/allowed-pans.txt`,
  must start with AAA, ABC, BBB, XYZ or ZZZ, and needs the owner's review. A made-up statement file
  lives under a `fixtures/` folder and is listed with its SHA-256 in `tools/allowed-fixtures.txt`.
  Never commit a real statement, PAN, Aadhaar, account number, phone number or address. The
  pre-commit hook in `.githooks/` and CI (over every commit) enforce this.
- **Secrets:** never in the database, `.env`, logs, errors or API responses.
- **Every change keeps green:** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test`, `tools/check-layers.sh`, `python3 -I tools/check_no_personal_data.py`, `cargo deny check`.
- **Keep the docs in step:** README for what a user sees and does (including "Run it locally"),
  this file for rules a developer cannot read from the code.

## Workflow

For each change: write the tests, write the code, run every check, check the screens it touches in a
browser, and have it reviewed for bugs and for security problems before it is committed.
