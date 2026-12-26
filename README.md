# Dhanboard

A personal, local-first investment portfolio tracker for an Indian household, written in Rust.
It tracks Indian and US stocks, mutual funds, fixed and recurring deposits, PPF, EPF, NPS, gold, SGBs,
real estate and RSUs, with XIRR, FIFO tax lots, goals, tax estimates and offline ITR preparation.

Dhanboard is the Rust rewrite of [financial-tracker](https://github.com/dhirajkkasar/financial-tracker)
(Python), ported from its commit `3732ab2`. The migration is done in small steps, each recorded in
[docs/migration-log.md](docs/migration-log.md).

## Status

Step A1 of the migration: the workspace, CI and checks are in place. There is no app to run yet.
The server arrives in step F1 and the web app's screens in phase W. Until then, the Python app is
the one to use.

## Run it locally

### Prerequisites (macOS)

1. Xcode command line tools: `xcode-select --install`
2. Rust, through rustup (not Homebrew's `rust`, which ignores the pinned version; run
   `brew uninstall rust` first if you have it):
   ```bash
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   source "$HOME/.cargo/env"
   ```
   The exact Rust version is pinned in `rust-toolchain.toml` and installed by itself on the first
   build. Inside the repo, `rustc --version` should print `1.100.1`.
3. Node.js 22 or newer (for the legacy frontend check, and for the web app from phase W):
   `brew install node`
4. `jq` and `cargo-deny`, used by the checks: `brew install jq cargo-deny`

### Get the code

```bash
git clone https://github.com/dhirajkkasar/dhanboard.git
cd dhanboard
git config core.hooksPath .githooks   # stops any commit that would publish personal data
```

To follow the migration, run `git pull` and repeat the commands below after each step.

### Run the checks

The same checks CI runs on every commit:

```bash
cargo fmt --all --check
RUSTFLAGS="-D warnings" cargo clippy --workspace --all-targets --locked -- -D warnings
RUSTFLAGS="-D warnings" cargo test --workspace --locked
tools/check-layers.sh                       # crates only use the layers below them
python3 -I tools/check_no_personal_data.py             # no PAN, Aadhaar, phone, personal email or secret in the files
python3 -I tools/check_no_personal_data.py --history   # ... nor in any earlier commit
cargo deny check                            # licences and known vulnerabilities
(cd legacy-frontend && npm ci && npm run build)   # the old frontend still builds
```

### Copy your Python app database (once)

`dhan migrate` reads the Python app's SQLite file (it never changes its data) and writes a new
Dhanboard database that only you can read. First bring the Python database to its last
migration, which `dhan migrate` expects: in the Python app's `backend` folder, at its latest
version, run `uv run alembic upgrade head`.

```bash
cargo run --release -p dhan -- migrate /path/to/portfolio.db ~/dhanboard.db
```

It prints each table with the rows read and where they went, and stops without writing anything
if a row cannot be copied as it is. Try it first on the made-up demo database:
`cargo run -p dhan -- migrate tools/parity/reference/store/demo.sqlite /tmp/demo-dhanboard.db`.

### Run the app

Not yet. This section will give the commands to seed a demo database, start the server and open
the app in the browser once step F1 lands.

## Repository layout

```text
crates/
  dhan-domain      core types: assets, transactions, money in paise, PAN, financial years
  dhan-pytext      Python's text rules (whitespace, case, int/float, regex, dates, decoding) for parity
  dhan-rules       bundled tax rates, ITR schemas, SBI TT rates, mutual fund scheme list
  dhan-engine      pure maths: lots, XIRR, capital gains, slab tax, deposits, goals
  dhan-itr         pure ITR preparation: schedules, tax, ITR-1 and ITR-2 builders, Form 16
  dhan-ports       traits for everything outside the core: the store and its repositories, the clock
  dhan-pdf         PDF text and tables
  dhan-importers   statement importers (all 17 of the Python app's), Form 26AS, AIS, challans
  dhan-store       SQLite storage: the 19-table schema, repositories, undo log, `dhan migrate`
  dhan-services    use cases
  dhan-adapters    price feeds, mail, Keychain, Google Drive
  dhan-api         HTTP API
  dhan-testkit     test builders and fakes
apps/
  dhanboard-server the server
  dhan             the command line
legacy-frontend/   the old Next.js app, read-only, for side-by-side checks until step G3
tools/             repository checks; .githooks/ runs the personal-data check before each commit
docs/              the migration log (architecture rules are in CLAUDE.md)
```

The rules behind this layout are in [CLAUDE.md](CLAUDE.md).

## Licence

Apache-2.0
