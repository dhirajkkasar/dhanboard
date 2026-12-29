# Architecture

How Dhanboard is put together, for someone about to change it. The rules that keep it this way
(which crate may use which, money in paise, no personal data) are in [CLAUDE.md](../CLAUDE.md);
the words are in [glossary.md](glossary.md) and the tax rates in [tax-rules.md](tax-rules.md).

## Two programs, one database

- **`dhanboard-server`** (`apps/dhanboard-server`) is the app. It holds the SQLite database,
  serves the API under `/api`, the API's description at `/docs`, and the web app, which is
  built into the binary from `web/dist`. It also runs the schedule.
- **`dhan`** (`apps/dhan`) is the command line. Apart from `dhan demo`, which
  makes a database file, it is a client of the running server, so what it imports shows in the
  web app at once.

The server is the only program that writes the database. Everything is one file plus its
SQLite side files; there is no other store.

## Layers

```text
            apps/dhanboard-server  (wires the concrete pieces together)
                      │
    dhan-api ── HTTP, no business logic, no SQL
                      │
    dhan-services ── use cases: imports, records, returns, tax, ITR, inbox, schedule
         │                         │
   pure core                    dhan-ports ── traits for everything outside
   dhan-domain                     │                │
   dhan-pytext               dhan-store       dhan-adapters
   dhan-rules                (SQLite)         (prices, mail, secrets, 
   dhan-engine                                 notifications, Google Drive)
   dhan-itr
   dhan-importers, dhan-pdf
```

- The **pure core** has no database, network, clock or file access, so it is tested with plain
  values. `dhan-domain` holds the types (assets, transactions, `Paise`, `Pan`, `Fy`);
  `dhan-pytext` holds the text and number rules the stored IDs and the recorded answers
  depend on; `dhan-rules` compiles in the tax rates, ITR schemas, SBI TT rates and the AMFI scheme
  list; `dhan-engine` is the maths (FIFO lots, XIRR, capital gains, slab tax, deposits, goals,
  retirement);
  `dhan-itr` builds the ITR-1 and ITR-2 files; `dhan-importers` reads the statements, with
  `dhan-pdf` for PDF text and tables.
- **`dhan-ports`** names what the services need from outside as traits: the store and its
  repositories, the clock, the web, the mailbox, the secret store, notifications, backups, Drive.
- **`dhan-services`** does the work through those traits only, so its tests use fakes from
  `dhan-testkit`.
- **`dhan-store`** keeps the 19 tables in SQLite (`rusqlite`), with an undo log for imports
  and local backups before risky changes.
- **`dhan-adapters`** are the real outside pieces: price feeds over HTTPS (`ureq`, rustls),
  IMAP and SMTP for the statements mailbox, the system secret stores (macOS Keychain, Windows
  Credential Manager, the Linux Secret Service), notifications (macOS, Windows toasts, Linux
  `notify-send`), and the
  Google Drive backup.
- **`dhan-api`** turns HTTP into service calls (`axum`). Each request's work runs off the async
  threads (`spawn_blocking`).

## A request

1. `/health` answers at once. Everything else passes the guards in `dhan-api`: the `Host` must be
   one the server listens as (against DNS rebinding), a page from another site is refused unless
   `CORS_ORIGINS` lists it, and with `API_TOKEN` set every `/api` route asks for it.
2. The route reads and checks its input (`extract.rs`), then calls the `App` in `app.rs`, which
   holds the store, the ports and the locks that keep one price refresh or backup at a time.
3. The service works through the ports and answers; the route shapes the JSON. Errors become
   `{"error": {"code", "message"}}`, never echoing a value the user sent.
4. A change sends an event on `/api/events`, so open pages refresh what it touched.

Imports go in two steps: a preview kept for a while in memory, then a commit that saves it in one
transaction and can be undone.

## The schedule

With `INBOX_SYNC_ENABLED=1` the server checks every hour what is due: prices and a snapshot daily, the statement inbox monthly from the 20th, and the
Google Drive backup once signed in. Each run is recorded. A failure is shown in a macOS
notification and tried again at the next hourly check, or a day later for the backup. Check now, Update now (prices) and `dhan backup` count as runs of their job.

## The web app

`web/` is React with TypeScript, built by Vite and tested with Vitest and Testing Library. Its API
types come from the server's own description (`web/src/api/openapi.json`, written by
`UPDATE_OPENAPI=1 cargo test -p dhan-api --test openapi`, then `npm run api:types`). Private mode
hides amounts on screen; it changes nothing stored.

The logo is in `docs/images` (`logo.svg`, `logo-dark.svg`, `mark.svg`, and `logo-panel.svg` for
pages whose background is not known, such as the README). The same shape is in `web/public/favicon.svg` and
`web/src/components/ui/Logo.tsx`.

## The project's page

`site/` is plain HTML (the project's page and `compare.html`, the comparison with other apps), published to GitHub Pages by `.github/workflows/site.yml` when it
changes on `main`. It uses the screenshots in `docs/images`, as the README and the wiki do. Take new
ones only from a made-up household (`dhan demo`), and check that no mailbox address shows.

## Where it runs

- **On a Mac**, the usual way: the server from `cargo build --release`, started at login by
  `tools/login_agent.sh install`. On Windows and a Linux desktop the same parts work: the
  statements inbox and the Drive backup need the system's secret store.
- **In Docker**, one container with both programs and nothing else (`Dockerfile`). It listens on
  all addresses, so it asks for `API_TOKEN`; the database is in the `/data` volume. Without a
  secret store the inbox and the Drive backup say they are not available.

## Checks

`cargo fmt`, Clippy with pedantic lints as errors, the tests (unit, the API against 491 recorded
answers, the screens against recorded API answers), `tools/check-layers.sh`,
`cargo deny`, and `tools/check_no_personal_data.py` over the files and every commit. CI runs
them on each push to `main`; macOS runs nightly.
