# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.
It holds for anyone else changing it, too.

## What this is

Dhanboard is a local-first investment portfolio tracker for an Indian household: a Rust server with a
React web app built in, and the `dhan` command line. The recorded answers under `tools/parity/reference`
pin its behaviour: a change that makes one of those tests fail is raised with the owner first.
Financial and tax rules are checked against official sources when unclear.

## Commands

The Rust version is pinned in `rust-toolchain.toml` (needs rustup; if `cargo` is not found, add
`~/.cargo/bin` to `PATH`). The checks also need `jq` and `cargo-deny`.

```bash
# One crate, one test file, one test
cargo test -p dhan-engine
cargo test -p dhan-engine --test lots
cargo test -p dhan-engine --test lots tax_cost_basis_grandfathering
(cd web && npx vitest run src/lib/fy.test.ts)     # add -t "name" for one test

# Every check, as CI runs them
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
tools/check-layers.sh
python3 -I tools/check_no_personal_data.py        # --history also checks every commit
cargo deny check
(cd web && npm ci && npm run lint && npm test && npm run build)

# After changing an API route or its types (CI fails if these files are out of date)
UPDATE_OPENAPI=1 cargo test -p dhan-api --test openapi && (cd web && npm run api:types)
```

To try a change, use a made-up household, not the owner's data: `.env` and `dhanboard.db` in the
repository root, and the one in the system's data folder, may be the real ones, and the server finds
them by itself. Variables set on the
command line win over it:

```bash
cargo run -p dhan -- demo <scratch folder>/demo.db
DHANBOARD_DB=<scratch folder>/demo.db PORT=8010 API_TOKEN= INBOX_SYNC_ENABLED=0 ITR_ARCHIVE_DIR= \
  cargo run -p dhanboard-server
(cd web && DHANBOARD_API=http://127.0.0.1:8010 npm run dev)   # screens at http://localhost:5173
```

Even then the Keychain is the owner's: do not run the statement check, the summary email or the Drive
backup from it.

The server serves the web app from `web/dist` (not in git), so run `npm run build` in `web/` before
building a release or looking at the screens on the server's own port.

## How it fits together

[docs/architecture.md](docs/architecture.md) has the full picture, [docs/glossary.md](docs/glossary.md)
the words, and [docs/tax-rules.md](docs/tax-rules.md) the tax rules. In short:

- **One writer:** only the server writes the database. The `dhan` CLI is an HTTP client of the running
  server, except `dhan demo`, which makes a database file.
- **A request:** guards and route (`dhan-api`), then `App` (`crates/dhan-api/src/app.rs`, which builds
  the services from the ports), then a service, then `Store::read` or `Store::write`. Each `write` is
  one transaction, undone if the closure returns `Err`. The store blocks, so routes run services
  through `spawn_blocking`.
- **Imports:** an importer in `dhan-importers` turns a file into an `ImportResult`; the pipeline finds
  the importer in the registry, checks the result and drops what is already stored. The service keeps
  a preview in memory, then commits it in one transaction. Triggers in `dhan-store/src/changes.rs`
  record the changed rows, which is what undo puts back.
- **Live screens:** a change sends an event naming its area on `/api/events`, and open pages reload it.
- **Schema changes:** add a numbered file in `crates/dhan-store/src/migrations/` and list it in
  `MIGRATIONS` in `db.rs`; opening a database applies what it lacks.
- **Parity:** the app is a port of a Python app, and the `parity*` tests compare it with answers
  recorded from that app ([tools/parity/README.md](tools/parity/README.md)). That is why code follows
  Python's text, float and rounding rules. Deliberate differences are in `docs/migration-log.md`.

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
| dhan-adapters | domain, ports, pdf |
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
- **Every change keeps green:** every check listed under [Commands](#commands).
- **Releases:** `.github/workflows/release.yml` builds the downloads (`tools/release/pack.sh`) and tries
  each one unpacked in an empty folder (`tools/release/smoke.sh <archive>`). A `v*` tag must equal the
  workspace version in `Cargo.toml`, and makes a draft release that the owner publishes.
- **Windows:** CI builds and tests on `windows-latest` too, and it must pass. Unix-only code goes
  behind `#[cfg(unix)]` with a Windows path beside it. There, files are as private as their
  folder: Windows has no Unix modes.
- **Keep the docs in step:** README for what a user sees and does (including "Run it locally"),
  this file for rules a developer cannot read from the code.

## Workflow

For each change: write the tests, write the code, run every check, check the screens it touches in a
browser, and have it reviewed for bugs and for security problems before it is committed.
