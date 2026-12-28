# Parity and performance

Where Dhanboard stands against the Python app it replaces (financial-tracker at `3732ab2`):
whether it does the same, how fast it does it, and what to do to switch over. Measured on
2026-12-27.

## In short

- **Same answers.** Every importer, the tax and ITR rules, the store and the API were checked
  against recordings of the Python app; 716 Rust tests and 113 web tests pass in CI. Where Dhanboard
  differs on purpose, `docs/migration-log.md` says why, step by step.
- **Faster.** On the same made-up household, the screens' data comes back 2.7 times faster in
  total, the overview 29 times faster, statement previews 3 to 8 times faster, and the server
  is ready about 40 times sooner, in a sixth of the memory.
- **Smaller.** 61 API routes (Python: 93) and 19 tables (25). One 33 MB server binary with the
  web app built in, or a 98 MB Docker image, in place of a Python environment of 441 MB and a
  separate Next.js app.
- **Fixed on purpose.** 24 behaviours of the Python app that looked like bugs were put to the
  owner (migration log, "Python behaviour to confirm with the owner"); Dhanboard now does what
  the owner decided for each, so it differs from Python there. The switch-over checklist below is for the
  owner to run on the real data, which never leaves the owner's computer.

## How it was checked

### Same answers

| What | Checked against | Where |
| --- | --- | --- |
| PDF text and tables | pdfplumber's output for 134 PDFs and 9 locked ones | `dhan-pdf` |
| Importers (all 17) | the Python importers' results on the test suite's made-up statements | `dhan-importers` |
| XIRR | 129 pyxirr calls | `dhan-engine` |
| Tax maths, regimes, 87A, surcharge | the Python engine's results, and the tax-rate files themselves | `dhan-engine`, `dhan-rules` |
| ITR-1 and ITR-2 files | 134 builder calls with their drafts and documents | `dhan-itr` |
| `dhan migrate` | the demo database copied row for row | `dhan-store` |
| API | 485 Python calls (491 steps with the error cases) on the same demo database, answer for answer | `dhan-api` tests |
| Screens | the API's recorded answers, through each screen, with Vitest | `web/` |
| `dhan` command line | `fintrack`'s output and flags, against a running server | `apps/dhan` |

All of it uses made-up data: the recordings are in `tools/parity/reference` and pass the
personal-data check on every commit. The screens were checked as components with recorded
answers, not in a real browser (a browser download is not allowed where the work was done).

### Speed

`tools/bench/run.sh` starts both apps side by side on copies of the made-up demo database (56
holdings, two members) on one machine (4 cores, Linux), and times each read the parity
recordings pair up: the Python calls a screen made and the one Dhanboard call that answers the
same. Each step is the median of 7 rounds, timed at the client, warm. Statement previews send
the same made-up files to both. Python runs as it does at home (uvicorn, one process);
Dhanboard is the release build.

| | Python | Dhanboard | |
| --- | --- | --- | --- |
| All 233 read steps | 2,339 ms | 856 ms | 2.7× |
| One read, median | 6.0 ms | 3.3 ms | 1.8× |
| Overview (5 calls in Python, 1 in Dhanboard) | 167 ms | 5.7 ms | 29× |
| Tax page (3 calls in Python, 1 in Dhanboard) | 77 ms | 3.5 to 7.5 ms | about 10× |
| Preview of a PPF statement (CSV) | 39 ms | 12 ms | 3.2× |
| Preview of an NPS statement (CSV) | 67 ms | 19 ms | 3.5× |
| Preview of an EPF passbook (PDF) | 208 ms | 25 ms | 8.4× |
| Preview of an SBI deposit advice (PDF) | 54 ms | 17 ms | 3.3× |
| Preview of a mutual fund CAS (PDF) | 53 ms | 19 ms | 2.8× |
| Start until it answers | 3.8 s | 0.09 s | 40× |
| First overview after start | 190 ms | 8 ms | 24× |
| Memory after the run | 242 MB | 41 MB | 6× less |

What this does not cover: the browser's own work (the Next.js app against the Vite one), prices
fetched from the internet (the same sites either way), and a household's real size: a real
portfolio has more holdings and longer histories. Step 6 of the checklist measures that on the
real data.

## Switch-over checklist

For the owner, on the owner's Mac. Nothing here sends data anywhere; the Python app and its database
stay as they are until the last step, so going back is always possible.

1. **Know the deliberate differences.** Items 1 to 24 under "Python behaviour to confirm with the
   owner" in `docs/migration-log.md` are where Dhanboard does not match Python on purpose; a
   difference found below that one of them explains is expected.
2. **Get Dhanboard.** Follow README "Run it locally": prerequisites, `git clone`, the web app,
   then `cargo build --release -p dhanboard-server -p dhan`.
3. **Copy the database.** In the Python app's `backend`, run `uv run alembic upgrade head`; then
   `./target/release/dhan migrate /path/to/portfolio.db ~/dhanboard.db`. It prints each table's
   rows read and written and stops without writing if any row cannot be copied.
4. **Run both side by side.** Stop Python's login agent (`backend/scripts/login_agent.sh stop`),
   start Python on port 8000 as usual, and Dhanboard with `DHANBOARD_DB=~/dhanboard.db PORT=8001`
   and no schedule (`INBOX_SYNC_ENABLED=0`), so only one app reads the mailbox.
5. **Compare.** On both: the overview's totals and XIRR for everyone and for each member; the
   holdings count, open and closed; each goal's progress; the tax page for this year and last;
   the ITR summary for a return already prepared. A difference is worth reporting with the
   screen and the figure, never the data itself.
6. **Time it on the real data.** With both running, `python3 -I tools/bench/compare.py
   --reads-only http://127.0.0.1:8000 http://127.0.0.1:8001 /tmp/real.json` reads the same
   screens from each and changes nothing (give the tokens as `PYTHON_API_TOKEN` and
   `DHANBOARD_API_TOKEN` in the environment if the servers have them). Steps that name a demo holding by its number may
   answer "not found" on real data; the overview, tax and allocation steps are the ones to
   compare. The file holds timings and step names only.
7. **Mailbox and passwords.** Dhanboard reads the same Keychain entries (`fintrack-inbox`), so
   the mailbox and statement passwords carry over. On Dhanboard's Imports page, test the
   connection; leave Check now until after the switch, so one app reads the mailbox.
8. **Backups and returns.** Set `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET` in `.env` (the same
   client as Python's keeps the same Drive folder) and run `dhan backup` once to sign in. Set
   `ITR_ARCHIVE_DIR` to the folder Python used.
9. **Switch.** `backend/scripts/login_agent.sh remove`, then in Dhanboard
   `tools/login_agent.sh install`. From here new statements go to Dhanboard only.
10. **Keep the old one a while.** Leave the Python app and `portfolio.db` untouched for a month.
    If anything goes wrong, `tools/login_agent.sh remove` and Python's `login_agent.sh install`
    go back; entries made in Dhanboard meanwhile would then be typed in again.
