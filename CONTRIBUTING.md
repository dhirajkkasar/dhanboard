# Contributing

Bug reports, statement formats and ideas are welcome as [issues](https://github.com/dhirajkkasar/dhanboard/issues/new/choose).
For a larger change, open an issue first so we can agree on it.

## Never share real data

Do not commit or attach a real statement, PAN, Aadhaar, account number, phone number or address, not even with parts blacked out:
a PDF often still holds the text underneath. Test data is made up, and CI checks every commit.

Turn on the check before your first commit:

```bash
git config core.hooksPath .githooks
```

A made-up statement goes in a `fixtures/` folder and is listed with its SHA-256 in `tools/allowed-fixtures.txt`. A made-up PAN is
listed in `tools/allowed-pans.txt`.

## Build and try it

You need [rustup](https://rustup.rs), Node.js, `jq` and `cargo-deny`. Use a made-up household, never your own database:

```bash
(cd web && npm ci && npm run build)
cargo run -p dhan -- demo /tmp/demo.db
DHANBOARD_DB=/tmp/demo.db PORT=8010 API_TOKEN= INBOX_SYNC_ENABLED=0 cargo run -p dhanboard-server
```

Then open http://localhost:8010.

## Before a pull request

[CLAUDE.md](CLAUDE.md) has the rules of the code and every check that CI runs, and
[docs/architecture.md](docs/architecture.md) how it fits together. In short:

- Write the failing test first, then the code
- Look at the screens you changed in a browser
- Keep the README in step with what a user sees
- The answers under `tools/parity/reference` pin how the app behaves. If your change makes one fail, ask before changing it
- A tax or financial rule needs a link to the official source
