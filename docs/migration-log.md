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
CLAUDE.md with the architecture rules, and the old Next.js app in `legacy-frontend/` (read-only).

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
