# Dhanboard

A personal, local-first investment portfolio tracker for an Indian household, written in Rust.
It tracks Indian and US stocks, mutual funds, fixed and recurring deposits, PPF, EPF, NPS, gold, SGBs,
real estate and RSUs, with XIRR, FIFO tax lots, goals, tax estimates and offline ITR preparation.

Dhanboard is the Rust rewrite of [financial-tracker](https://github.com/dhirajkkasar/financial-tracker)
(Python), ported from its commit `3732ab2`. The migration is done in small steps, each recorded in
[docs/migration-log.md](docs/migration-log.md).

## Status

Everything the Python app does is here: the importers, the tax and ITR rules, the store and
`dhan migrate`, the API, which answers as the Python app's does (491 recorded calls match), every
screen of the web app, the `dhan` command line, the Google Drive backup, Docker and the login
agent. [docs/parity-and-performance.md](docs/parity-and-performance.md) compares the two apps
and their speed, and ends with the checklist for switching your own data over; until you have
been through it, keep using the Python app.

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
3. Node.js 22 or newer (for the web app):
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
(cd web && npm ci && npm run lint && npm test && npm run build)   # the web app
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

The server keeps everything in one SQLite file and listens on this computer only. It serves the
web app too, built into it from `web/dist`, so build the web app first:

```bash
(cd web && npm ci && npm run build)        # writes web/dist
cp .env.example .env                       # then set API_TOKEN: openssl rand -hex 32
cargo run --release -p dhanboard-server    # serves http://127.0.0.1:8000
```

Open http://127.0.0.1:8000. With `API_TOKEN` set, the page asks for the token once per tab.

To work on the screens, run the server as above and, in another terminal,
`cd web && npm run dev`: http://localhost:5173 then shows each change as you save it. Its
checks are `npm run lint`, `npm test` and `npm run build`. After changing an API route, run
`UPDATE_OPENAPI=1 cargo test -p dhan-api --test openapi` and then `npm run api:types` in `web/`,
so the web app's types follow.

With the server running:

- `curl http://127.0.0.1:8000/health` answers `{"status":"ok"}`.
- http://127.0.0.1:8000/docs lists every API route and lets you try them; press Authorize and
  give the token from `.env`.
- `curl -H "Authorization: Bearer $API_TOKEN" http://127.0.0.1:8000/api/meta` shows the version,
  the financial years the tax rules cover, which holdings may be typed in, and the PPF and EPF
  rates.
- `curl -H "Authorization: Bearer $API_TOKEN" http://127.0.0.1:8000/api/members` lists the
  members; holdings, transactions, goals and family information are under `/api` too (see
  `/docs`).

To use your own data, point `DHANBOARD_DB` in `.env` at the database `dhan migrate` wrote. The
settings, all optional:

| Setting | What it does | Default |
| --- | --- | --- |
| `DHANBOARD_DB` | the database file (`DATABASE_URL=sqlite:///path` from the Python app works too) | `dhanboard.db` |
| `HOST`, `PORT` | where the server listens; an address other computers can reach needs `API_TOKEN` | `127.0.0.1`, `8000` |
| `API_TOKEN` | asked for on every `/api` route. Empty (or `changeme`) lets in requests from this computer's own pages and from `CORS_ORIGINS` only | empty |
| `CORS_ORIGINS` | web pages from other addresses that may call the API, comma separated; `*` needs `API_TOKEN` | `http://localhost:3000` |
| `INBOX_SYNC_ENABLED` | `1` runs the hourly schedule (prices daily, statements from the 20th) and shows macOS notifications | off |
| `EPF_AUTOFILL_ON_STARTUP` | `1` adds the monthly EPF contribution by itself | off |
| `ITR_ARCHIVE_DIR` | where filed returns and their papers are kept | off |
| `ALLOW_MANUAL_ENTRY` | `1` lets you type entries the inbox would otherwise bring | off |
| `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET` | a Google OAuth client of the "Desktop app" kind, for copies of the database in Google Drive (`dhan backup`) | off |
| `GOOGLE_DRIVE_BACKUP_FOLDER` | the Drive folder for those copies | `financial-tracker-backup` |
| `RUST_LOG` | how much the server logs | `info` |

The mailbox password and statement passwords are never in `.env`: they stay in the macOS
Keychain, as in the Python app. So does the Google Drive sign-in: run `dhan backup` once,
sign in to Google in the browser it opens, and the server (with `INBOX_SYNC_ENABLED=1`) then
copies the database to Drive by itself after each statement check or import. In Google Cloud, publish the OAuth app ("In production"): while it is "Testing", Google ends the
sign-in after 7 days. The `drive.file` scope needs no review by Google. `dhan backup` says which Google account the copies go to; `dhan backup --sign-in-again`
moves them to another.

### Start it when you log in (macOS)

As the Python app's `scripts/login_agent.sh`, so the schedule runs without a terminal open:

```bash
cargo build --release -p dhanboard-server
tools/login_agent.sh install    # runs now and at each login; log in ~/Library/Logs/dhanboard.log
tools/login_agent.sh stop       # before running another server on the same port
tools/login_agent.sh start
tools/login_agent.sh remove
```

The agent turns on the schedule and the EPF months (`INBOX_SYNC_ENABLED=1`,
`EPF_AUTOFILL_ON_STARTUP=1`) and reads the rest from `.env`. After `git pull`, build again and
run `tools/login_agent.sh stop` then `start`.

### Docker

One container holds the server, with the web app built in, and `dhan`. Docker builds everything,
so no Rust or Node is needed on the machine:

```bash
docker build -t dhanboard .
docker volume create dhanboard-data
mkdir -p ~/.config/dhanboard     # outside the repository, readable by you only
(umask 077 && echo "API_TOKEN=$(openssl rand -hex 32)" > ~/.config/dhanboard/docker.env)
docker run -d --name dhanboard -p 127.0.0.1:8080:8080 -v dhanboard-data:/data \
  --env-file ~/.config/dhanboard/docker.env dhanboard
docker logs dhanboard            # "Dhanboard is at http://0.0.0.0:8080"
```

Open http://127.0.0.1:8080 and give the token from that file. The container listens on all its
addresses, so it refuses to start without an `API_TOKEN` of 32 characters or more; the
`127.0.0.1:` in `-p` keeps it to this computer. The database is `/data/dhanboard.db` in the
volume, never in the image. Other settings go in the same file. `dhan` works inside:

```bash
docker exec -it dhanboard dhan list assets
docker run --rm -v dhanboard-data:/data -v /path/to/python:/in --entrypoint dhan dhanboard \
  migrate /in/portfolio.db /data/dhanboard.db    # once, before the first start
```

The macOS Keychain and notifications are not in a container, so the statements inbox and the
Google Drive backup say they are not available there; everything else works. On Linux the
container's user (65532) must be able to read the Python database for `migrate`. A folder on the
machine (`-v "$PWD/data:/data"`) works too if the container's user can write it: add
`--user "$(id -u):$(id -g)"`.

### The command line

`dhan` has every command of the Python app's `fintrack`, with the same flags. Like it, it asks
the running server, so imports and changes show in the web app at once. Build it once with
`cargo build --release -p dhan`, then:

```sh
export DHANBOARD_API=http://127.0.0.1:8000   # the default
export API_TOKEN=...                         # the server's, when it has one
./target/release/dhan add-member --pan ABCDE1234F --member-name "Asha"
./target/release/dhan import cas cas.pdf --pan ABCDE1234F
./target/release/dhan list assets
./target/release/dhan itr check --pan ABCDE1234F --fy 2025-26
./target/release/dhan --help                  # every command; --help after any for its flags
```

`dhan quick-start` walks a new household through every kind of investment, one question at a
time. `dhan demo /tmp/demo.db` writes a database holding a made-up household, to try the app
on without your own data (point `DHANBOARD_DB` at it).

An import shows what it would add and asks before saving (`--yes` answers that question, but
never a risk). Typing in a kind of holding that statements bring shows the risk and asks for
`YES`. Passwords for `dhan inbox setup` are typed hidden and sent only to this computer or over
https. A return file written by `dhan itr generate --out` or `dhan itr download` can be read by
you alone.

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
web/               the web app (React, TypeScript, Vite), built into the server
tools/             repository checks and the login agent; .githooks/ runs the personal-data check
docs/              architecture, glossary, tax rules, the parity and speed report, the migration log
Dockerfile         one container: the server and dhan
```

How the pieces fit is in [docs/architecture.md](docs/architecture.md); the rules behind them
are in [CLAUDE.md](CLAUDE.md); the words are in [docs/glossary.md](docs/glossary.md) and the tax
rates in [docs/tax-rules.md](docs/tax-rules.md).

## Licence

Apache-2.0
