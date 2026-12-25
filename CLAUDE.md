# CLAUDE.md

Guidance for anyone, human or agent, changing this repository.

## What this is

Dhanboard is the Rust rewrite of the Python financial-tracker (commit `3732ab2`). Until the migration
ends, the Python app is the reference for behaviour: Rust matches what Python does. Where Python
looks wrong, the difference is raised with the owner before Rust changes it, and recorded in
`docs/migration-log.md`. Financial and tax rules are checked against official sources when unclear.

## Layers

Crates depend inward only. `tools/check-layers.sh` enforces it in CI.

| Crate | May use |
| --- | --- |
| dhan-domain | nothing |
| dhan-rules | domain |
| dhan-engine | domain, rules |
| dhan-itr | domain, rules, engine |
| dhan-ports | domain |
| dhan-pdf | nothing |
| dhan-importers | domain, rules, pdf |
| dhan-store | domain, ports |
| dhan-services | domain, rules, engine, itr, ports, importers |
| dhan-adapters | domain, ports |
| dhan-api | domain, ports, services |
| dhanboard-server | everything (it is the composition root) |
| dhan (CLI) | domain, api |

- domain, rules, engine and itr are pure: no database, network, clock or file access.
- Services see only traits from dhan-ports. Only `apps/dhanboard-server` names concrete types.
- The API layer has no business logic and no SQL.
- dhan-testkit is a dev-dependency only, and only of integration tests in `tests/`. A crate's own
  unit tests never use it: testkit depends on that crate, so the unit tests would see two copies
  of its types.

## Rules

- **Unsafe code:** forbidden in every crate. If a binding ever needs it, the exception is agreed
  first and the workspace lint is relaxed for that one crate only.

- **Money:** paise as `i64` everywhere inside; decimal rupees only at the API edge. Floats only for
  rates and XIRR.
- **No duplicated helpers:** number, date, financial-year, hashing and masking helpers live in one
  place each. Look before adding one.
- **Tests first:** port or write the failing test, then the code.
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

## Migration workflow

Each step of the plan: port the tests, write the code, run every check, compare with the Python
app, check the screens in a browser (once there are screens), have one reviewer look for bugs and
another for security problems, fix what they find, then commit one commit and record it in
`docs/migration-log.md`.
