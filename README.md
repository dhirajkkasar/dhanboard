<h1>
  <img src="docs/images/logo-panel.svg" alt="Dhanboard" height="84">
</h1>

**Statements in by email. Tax return out as a file.**

Dhanboard reads your household's statements, from CAMS to EPFO, out of a Gmail account kept for them, saves what checks out and
asks you about the rest. It makes the ITR-1 or ITR-2 file that you check and submit in the department's own utility. In between,
it is a local-first investment tracker for an Indian household: equities, mutual funds, fixed deposits, PPF, EPF, NPS, US stocks,
gold, real estate and RSUs, with XIRR, first-in-first-out tax lots, goals and tax for the year. Prices and net worth update daily.
There is no Dhanboard account or cloud: it runs on your own computer.

**[Download it](#setup)** for macOS, Linux or Windows and start it in two minutes; nothing else to install.

**[Website and tour](https://dhirajkkasar.github.io/dhanboard/)** | **[Wiki](https://github.com/dhirajkkasar/dhanboard/wiki)** | **[Setup](#setup)** | **[Try it with demo data](#try-the-demo-or-add-your-data)** | **[How it compares](https://dhirajkkasar.github.io/dhanboard/compare.html)**

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/overview-dark.png">
  <img src="docs/images/overview.png" alt="The Overview: net worth, returns, progress of all goals and net worth over a year">
</picture>

## Screenshots

Every person and figure in them is made up.

| | |
|---|---|
| **Holdings**, by type, with XIRR for each<br><img src="docs/images/holdings.png" alt="Holdings grouped by type"> | **Allocation** against your targets<br><img src="docs/images/allocation.png" alt="Asset allocation with a target line on each bar"> |
| **Tax lots**, first in, first out<br><img src="docs/images/tax-lots.png" alt="One fund with its tax lots"> | **Goals**, and what closes the gap<br><img src="docs/images/goals.png" alt="Goals with progress and projection"> |
| **Tax this year**, and what is still to pay<br><img src="docs/images/tax.png" alt="Estimated tax for the year"> | **Save tax** before 31 March<br><img src="docs/images/save-tax.png" alt="Sales that use the unused exemption"> |
| **File a return**, in five steps<br><img src="docs/images/itr.png" alt="The steps of an income tax return"> | **Imports**, with what waits and why<br><img src="docs/images/imports.png" alt="A statement waiting, and recent imports"> |
| **Family info**, searchable and printable<br><img src="docs/images/family.png" alt="Cards for people, accounts and insurance"> | **On a phone-sized screen**<br><img src="docs/images/phone-overview.png" alt="The Overview on a narrow screen" width="240"> |

## Features

- **Statements by email** — CDSL, CAMS, MF Central, NPS, FD advices (HDFC, ICICI, SBI), EPF, PPF, Zerodha, Fidelity, IBKR and Paasa, read from a statements mailbox. Every file is tried on a copy first; only one that raises no doubt is saved, after a backup. See [Statements by Email](#statements-by-email)
- **Runs by itself** — prices and net worth daily, the statement check monthly, then a summary email and a backup (to a folder of your choosing, or Google Drive); a notification on your computer only when something needs you. See [Running by Itself](#running-by-itself)
- **Imports page** — what is waiting and why, statements that have not come, differences from the statements, and undo for any import
- **Household** — members identified by PAN; one selector in the top bar filters Overview and Holdings, the Net Worth chart included; tax is per PAN
- **Portfolio overview** — invested, current value, current P&L, all-time P&L, XIRR across all asset types, closed holdings included
- **Against an index fund** — what the same money, put in and taken out on the same days, would be worth in a Nifty 50 index fund, for all holdings or one
- **Asset allocation** — equity, debt, gold and real estate against your targets, and what it takes to get back to them
- **Asset types** — Indian stocks, US stocks, mutual funds, FD/RD, PPF, EPF, NPS, gold, SGBs, real estate, RSUs
- **Live price feeds** — MF NAV (mfapi.in), NPS NAV (npsnav.in), stocks and gold (Yahoo Finance), refreshed daily and on demand
- **FIFO lot engine** — per-lot unrealised and realised gains, short-term vs long-term classification
- **Tax module** — FY-aware gains with loss set-off, the ₹1.25L LTCG exemption, and a yearly estimate per person: slabs and surcharge follow from the holdings' income plus salary, rent or a Form 16. Funds are taxed by what they hold (Indian shares, overseas, gold, debt)
- **Tax harvesting** — how many units to sell to use the unused exemption, and which losses save tax this year
- **ITR preparation** — offline ITR-1/ITR-2 JSON for the official Common Offline Utility, from the department's pre-filled file, Form 16 and your portfolio; on time, late or revised, under either regime
- **Goals** — allocate assets to financial goals, with a projection from a monthly amount and expected growth
- **Retirement planner** — from everyone's holdings, EPF, NPS and PPF included: whether the money lasts to the age you plan to, and how much more to save each month. Every assumption is on screen; it is an estimate, not advice
- **Imports that never double** — statements can overlap, arrive in any order or twice; US trades are converted at SBI's published rate
- **Family info** — one place for accounts, policies, loans, utilities, contacts and where documents are kept, per person or shared; editable, searchable, and printable as a PDF for the family; each open loan says about what is owed now and when it ends. Never put passwords in it

## Supported Providers

What can be imported from a statement today. Anything not listed is entered by hand (see [Add Assets Manually](#add-assets-manually)).

| Asset | Supported | Statement | By email |
|---|---|---|---|
| Mutual funds | CAMS and KFintech (consolidated CAS) | CAS PDF, detailed | Yes, from CAMS |
| | CDSL (demat holders) | Monthly eCAS PDF; demat holdings are compared, not imported | Yes, from CDSL |
| | MF Central (members without a demat account) | Monthly and half-yearly CAS PDF | Yes, from MF Central |
| | MFU | CoTS PDF is recognised but **not imported**; MF Central covers the same funds | |
| Indian stocks | Zerodha only | Contract note PDF, for each trading day | Yes, from Zerodha |
| | | Tradebook CSV, one per financial year, for past trades | Forward it yourself |
| US stocks and RSUs | Fidelity | Open lots and closed lots CSVs, per ticker, in USD | Forward it yourself |
| | Interactive Brokers | Activity Flex Query, Trades section, CSV (USD stock trades only) | Yes, scheduled Flex email |
| | Paasa | "Order executed" emails (one trade each); the weekly snapshot PDF is compared, not imported | Yes, from Paasa |
| Fixed deposits | HDFC Bank, ICICI Bank, SBI only | Deposit advice PDF (cumulative FDs) | Forward it yourself |
| NPS | Protean CRA (NSDL), Tier 1 and Tier 2 | Transaction statement, PDF or CSV | Yes, from Protean |
| EPF | EPFO | Member passbook PDF | Forward it yourself |
| PPF | SBI only | Account statement CSV | Forward it yourself |

**Not supported from a statement:** FDs of other banks, RDs, physical and digital gold, SGBs, real estate, and stock brokers other
than Zerodha (Groww, Upstox, ICICI Direct and so on). Add property and physical gold on the Holdings page, and the rest with `dhan add`. Gold ETFs bought through Zerodha, or gold
funds in a CAS, are imported like any other stock or fund.

**Not imported from any provider:** dividends and withholding tax on US shares, options, the Paasa cash balance.

**Prices** come from mfapi.in (mutual funds), npsnav.in (NPS) and Yahoo Finance (stocks, gold, US shares, USD/INR); USD/INR for
US trades is SBI's published TT buying rate.

## Tech Stack

| Layer | Tech |
|---|---|
| Server | Rust, axum; one binary with the web app built in |
| Database | SQLite, one local file |
| Returns and tax engine | Rust: XIRR, FIFO lots, capital gains, slab tax, ITR-1 and ITR-2 |
| Price feeds | mfapi.in, npsnav.in, Yahoo Finance, NSE, GoodReturns |
| Web app | React, TypeScript, Vite, Tailwind CSS, ECharts |
| Command line | `dhan` (Rust) |
| Testing | cargo test, Vitest |

---

## Setup

The quickest way in is a download: one archive for your system, started with a double-click and used in the browser. There is
nothing else to install and no terminal to open: no Rust, Node, Docker, token or Google project. [Building from
source](#build-from-source) comes after.

The double-click start, the setup in the browser and the **Try the demo** button are in downloads after v0.1.0. The v0.1.0
download starts from a terminal instead: see [Using a terminal instead](#using-a-terminal-instead).

### 1. Download it

- **Mac with Apple silicon (M1 and later):** [dhanboard-macos-arm64.tar.gz](https://github.com/dhirajkkasar/dhanboard/releases/latest/download/dhanboard-macos-arm64.tar.gz)
- **Mac with Intel:** [dhanboard-macos-x64.tar.gz](https://github.com/dhirajkkasar/dhanboard/releases/latest/download/dhanboard-macos-x64.tar.gz)
- **Windows 10 or 11, 64-bit:** [dhanboard-windows-x64.zip](https://github.com/dhirajkkasar/dhanboard/releases/latest/download/dhanboard-windows-x64.zip)
- **Linux, 64-bit Intel or AMD:** [dhanboard-linux-x64.tar.gz](https://github.com/dhirajkkasar/dhanboard/releases/latest/download/dhanboard-linux-x64.tar.gz)

A Mac needs macOS 11 or newer, and Linux needs glibc 2.34 or newer (Ubuntu 22.04, Debian 12, Fedora 35 and later). Every
release, with its `SHA256SUMS` to [check a download](#check-a-download) against, is on the
[releases page](https://github.com/dhirajkkasar/dhanboard/releases/latest).

### 2. Unpack it and double-click to start

- **Mac:** double-click the download in Finder. It unpacks into a folder named `dhanboard`. Open it and double-click
  `Start Dhanboard.command`.
- **Windows:** right-click the download, choose **Extract All** and pick your own user folder, such as `C:\Users\you` (your
  data is only as private as the folder the programs are in: see [Who can read Dhanboard's files](#settings)). Open the
  `dhanboard` folder it makes and double-click `Start Dhanboard.cmd`.
- **Linux:** extract the download in your file manager. In the `dhanboard` folder, right-click `start-dhanboard.sh` and choose
  **Run as a Program** (the words differ between desktops).

Dhanboard opens in your browser, at http://localhost:8000, or the next free port if another program has that one. Keep the
window it opens while you use it: closing that window stops Dhanboard. Double-clicking again while it runs only opens the
browser.

<a id="the-macos-warning"></a>
### The first time: the warning about an unknown developer

The downloads are not code-signed yet, so the first time you start them your system may warn you. That means it has not
checked who made them; it does not mean anything was found. You can [check the download](#check-a-download) first.

- **Mac:** macOS says it cannot check `Start Dhanboard.command` for malicious software, and does not open it. Open
  **System Settings > Privacy & Security**, scroll down to the message about it, choose **Open Anyway** and confirm. The
  script then starts `dhanboard-server`, which asks the same once more. After an update, allow the new programs the same way.
- **Windows:** "Windows protected your PC" (SmartScreen). Choose **More info**, then **Run anyway**. On Windows 11 with Smart
  App Control turned on, programs that are not signed are blocked with no way to allow them one by one; Dhanboard runs there
  only with Smart App Control turned off (Windows Security > App & browser control).
- **Linux:** there is no warning.

<a id="try-the-demo-or-add-your-data"></a>
### 3. Try the demo, or add your data

Everything here is in the browser.

- **Try the demo:** press **Try the demo** on the empty overview. It shows a made-up household that is kept in memory, apart
  from your own data: change what you like, then press **Leave the demo**. It goes online for nothing and reads no mailbox.
- **Add your data:** press **Start the setup** on the overview, add the people in your household, tick what each one owns,
  and choose their past statement files. The page lists which statements to download. You can finish it later: a reminder
  names what is still missing. Each file is recognised, shown before it is saved, and asks for its password when it is locked.
- **Property and physical gold,** which have no statement: **Holdings**, then **Add a property** or **Add physical gold**.
- **Statements by email** (optional): **Imports**, then **Set it up**. See [Statements by Email](#statements-by-email).
- **Backup:** **Imports**, then **Backup**. Choose where the copies go and press **Back up now**. See
  [Backup to a Folder](#backup-to-a-folder).

While Dhanboard runs, prices and net worth update once a day, the statements mailbox is checked once a month if you set one up,
and a backup follows each check (see [Running by Itself](#running-by-itself)). It does this only while it is running: to start
it at every login, open **Imports** and tick **Start Dhanboard when I log in to this computer** (see [Start at login](#start-at-login)).

<a id="where-your-data-is"></a>
### Where your data is

Everything is in one file, `dhanboard.db`, and the **Backup** page shows where. A new one is made in the system's usual
folder, wherever the `dhanboard` folder itself is:

- Mac: `~/Library/Application Support/Dhanboard`
- Windows: `%LOCALAPPDATA%\Dhanboard`
- Linux: `~/.local/share/dhanboard`

A `dhanboard.db` already in the folder the server starts in, or beside the program, is used where it is, before the usual
folder; nothing is moved or replaced. (In v0.1.0 it is always in the folder the server starts in.)

### Updating

1. Make a backup: **Imports**, then **Backup**, then **Back up now**.
2. Stop Dhanboard: close its window (or `./login_agent.sh stop` if it [starts at login](#start-at-login)).
3. Unpack the new download, open its `dhanboard` folder, select all the files in it and copy them into your old `dhanboard`
   folder, replacing the old files. Copy the files, not the folder: on a Mac, dropping a folder on one of the same name replaces
   all of it. Your `dhanboard.db` and `.env` are never in a download, so they stay as they are.
4. Double-click to start it again. On a Mac, allow the new programs once, as [the first time](#the-macos-warning).

### Good to know

- <a id="check-a-download"></a>**Check a download** against `SHA256SUMS` from the same release: put both in one folder and run
  `shasum -a 256 -c SHA256SUMS --ignore-missing` on a Mac, or `sha256sum -c SHA256SUMS --ignore-missing` on Linux. It should
  print `OK` beside the file you downloaded. On Windows, `(Get-FileHash dhanboard-windows-x64.zip -Algorithm SHA256).Hash` in
  PowerShell should match the file's line in `SHA256SUMS`.
- **What is optional,** and when you need it:
  - `API_TOKEN`: only when other computers should reach the server, as in [Docker](#docker). On your own computer, leave it empty.
  - [Statements by email](#statements-by-email): only if you want statements read from a Gmail mailbox by themselves. Its
    passwords are kept in your system's secret store (see [Settings](#settings)). Without it, import files in the browser.
  - [Backup to a folder](#backup-to-a-folder) is the recommended backup. [Google Drive backup](#google-drive-backup) is an
    advanced option that needs a Google Cloud project of your own.

### Using a terminal instead

The `dhan` command line stays for those who like it, and the v0.1.0 download starts this way. In the `dhanboard` folder:

| | Mac | Linux | Windows (PowerShell) |
|---|---|---|---|
| Open a terminal there | In Terminal, type `cd ` (with a space), drag the folder onto the window, press Return | Your terminal, then `cd` to the folder | Right-click an empty space in the folder, **Open in Terminal** |
| Allow the programs once | `xattr -dr com.apple.quarantine .` | | |
| Start the server | `./dhanboard-server` | `./dhanboard-server` | `.\dhanboard-server.exe` |
| A made-up household (v0.1.0) | `./dhan demo demo.db`, then start with `DHANBOARD_DB=demo.db` | the same | `.\dhan.exe demo demo.db`, then `$env:DHANBOARD_DB = "demo.db"` |
| Add your data, one question at a time | `./dhan quick-start` in a second terminal | the same | `.\dhan.exe quick-start` |

Then open http://localhost:8000; Control-C stops the server. Started this way, the server runs no schedule unless
`INBOX_SYNC_ENABLED=1` is set (see [Running by Itself](#running-by-itself)). In v0.1.0 the database is made in the folder
the server starts in, so always start it from the same one. Every command is under [CLI Commands](#cli-commands).

<a id="start-at-login"></a>
#### Start at login

To have Dhanboard start each time you log in, with prices, statements and backups running by themselves, open **Imports** and
tick **Start Dhanboard when I log in to this computer**. It takes effect at the next login. On a Mac, keep the `dhanboard`
folder outside Downloads, Desktop and Documents; on Linux it needs a desktop with systemd. The switch is not in v0.1.0.

In a terminal, these do the same and also start the server at once. Run one in the `dhanboard` folder:

- **Mac:** `./login_agent.sh install`, from a folder outside Downloads, Desktop and Documents.
- **Linux** (a desktop with systemd): `./login_agent.sh install`, a systemd user service.
- **Windows:** `powershell -ExecutionPolicy Bypass -File .\login_task.ps1 install`, a Task Scheduler entry.

`stop`, `start` and `remove` in place of `install` do just that. See [Running by Itself](#running-by-itself).

### Build from source

For working on Dhanboard, or on a system without a download.

#### Prerequisites (macOS)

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

#### 1. Get the code

```bash
git clone https://github.com/dhirajkkasar/dhanboard.git
cd dhanboard
git config core.hooksPath .githooks   # stops any commit that would publish personal data
```

#### 2. Configure

```bash
cp .env.example .env                  # optional: every setting has a default
```

`API_TOKEN` is needed only when other computers should reach the server (see [Settings](#settings)); on your own computer
leave it empty.

#### 3. Build and start

The server has the web app built into it, so build the web app first:

```bash
(cd web && npm ci && npm run build)        # writes web/dist
cargo build --release -p dhanboard-server -p dhan
./target/release/dhanboard-server          # serves http://127.0.0.1:8000
```

Open http://127.0.0.1:8000. With `API_TOKEN` set, the page asks for the token once per tab. The interactive API docs are at
http://127.0.0.1:8000/docs, and `curl http://127.0.0.1:8000/health` answers `{"status":"ok"}`.

The database is created on the first start. To begin:

- **With your own data:** run `./target/release/dhan quick-start`. At the end it offers to set up
  [Statements by Email](#statements-by-email) (on a Mac, where the passwords can be kept). That is optional: importing files by
  hand works without it, and you can set it up later with `dhan inbox setup`.
- **With demo data:** `./target/release/dhan demo ~/dhanboard-demo.db` writes a made-up household; point `DHANBOARD_DB` in `.env` at
  it and restart the server.

Until something is saved, the Overview offers the setup and the demo in the browser, and the Imports page suggests statements by email
until a mailbox is set up (or says why it cannot be on this computer); either note can be dismissed.

To have it start at every login, see [Running by Itself](#running-by-itself).

#### Updating a source build

Stop the server, then:

```bash
git pull
(cd web && npm ci && npm run build)
cargo build --release -p dhanboard-server -p dhan
```

Start it again. With the login agent, use `tools/login_agent.sh stop` before and `tools/login_agent.sh start` after.

### Settings

All optional, in `.env`:

| Setting | What it does | Default |
| --- | --- | --- |
| `DHANBOARD_DB` | the database file | found by itself: see [Where your data is](#where-your-data-is) |
| `HOST`, `PORT` | where the server listens; an address other computers can reach needs `API_TOKEN` | `127.0.0.1`, `8000` |
| `API_TOKEN` | asked for on every `/api` route. Empty (or `changeme`) lets in requests from this computer's own pages and from `CORS_ORIGINS` only | empty |
| `CORS_ORIGINS` | web pages from other addresses that may call the API, comma separated; `*` needs `API_TOKEN` | none |
| `INBOX_SYNC_ENABLED` | `1` runs the hourly schedule (prices daily, statements from the 20th) and shows notifications on this computer | off |
| `EPF_AUTOFILL_ON_STARTUP` | `1` adds the monthly EPF contribution by itself | off |
| `ITR_ARCHIVE_DIR` | where filed returns and their papers are kept | off |
| `ALLOW_MANUAL_ENTRY` | `1` lets you type entries the inbox would otherwise bring | off |
| `BACKUP_DIR` | the full path of a folder that is already there, such as one in iCloud Drive, Dropbox or OneDrive, for copies of the database (`dhan backup`, and by the schedule); wins over Google Drive. See [Backup to a Folder](#backup-to-a-folder) | off |
| `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET` | a Google OAuth client of the "Desktop app" kind, for copies of the database in Google Drive (`dhan backup`) | off |
| `GOOGLE_DRIVE_BACKUP_FOLDER` | the Drive folder for those copies | `dhanboard-backup` |
| `RUST_LOG` | how much the server logs | `info` |

Mailbox and statement passwords, and the Google Drive sign-in, are never in `.env`: they stay in the system's own secret
store, under the name `fintrack-inbox`.

- **macOS:** the login Keychain. macOS may ask for your Mac login password the first time the server reads them, and again
  after a rebuild; choose **Always Allow**.
- **Windows:** Windows Credential Manager (Control Panel > Credential Manager > Windows Credentials), kept on this computer
  only. Start the server signed in to Windows as yourself.
- **Linux:** the desktop keyring through the Secret Service: GNOME Keyring, KWallet or KeePassXC, unlocked when you sign in to
  the desktop. A server with no desktop has none, so the statements mailbox and the Google Drive backup say they are not
  available there; Dhanboard never keeps the passwords in a file instead. Everything else works.

**Who can read Dhanboard's files.** On macOS and Linux, the database, the copies made before risky changes and the ITR archive
are made readable by you alone. Windows has no such file modes, so there each file is as private as the folder it is in. Keep
the Dhanboard folder, and any `BACKUP_DIR` or `ITR_ARCHIVE_DIR`, inside your own user folder (such as `C:\Users\you\dhanboard`),
which Windows keeps to you and the computer's administrators. A folder elsewhere, such as `C:\` or a shared drive, may be
readable by everyone who uses the computer.

### Backup to a Folder

The recommended backup. In the browser, open **Imports**, then **Backup**, choose one of the places found on this computer
(iCloud Drive, Dropbox, OneDrive or Google Drive's own app, or Documents) and press **Back up now**. Copies go in a folder
named `Dhanboard backups` there. A page can only choose from that list; it cannot name a folder.

For any other folder, set `BACKUP_DIR` in `.env` to the full path of a folder that is already there, such as one that iCloud
Drive, Dropbox or OneDrive keeps in step (for example `BACKUP_DIR=/Users/you/Library/Mobile Documents/com~apple~CloudDocs/dhanboard`),
and restart the server. `dhan backup` then makes a copy there, and with `INBOX_SYNC_ENABLED=1` the server makes one by itself
(see [Running by Itself](#running-by-itself)). No sign-in is needed. While `BACKUP_DIR` is set, the Backup page offers
no other place.

- Each copy is `dhanboard_backup_YYYY-MM-DDTHH-MM-SSZ.db` (the time in UTC), the whole database as it was. It is written under a temporary name
  and renamed once complete, so the folder never holds half a copy.
- The newest 6 are kept. Only files with that name are ever deleted (and a half-written `.dhanboard_backup_….db.part` left by
  a server that was stopped mid-copy, once it is an hour old); anything else in the folder is left alone. An old copy that cannot
  be removed is noted in the server's log and does not fail the backup.
- If the folder is not there (a drive not mounted, say), the backup fails with a message naming `BACKUP_DIR`, and it is tried
  again a day later, as a failed Drive backup is.
- With `BACKUP_DIR` and Google both set, copies go to the folder only, and the server's log says so.

**The copies are not encrypted.** They hold everything the database holds, including PANs, account numbers and balances, so
anyone who can open the folder, or the account that keeps it in step, can read them. Choose the folder with that in mind.

To restore one:

1. Stop the server (`login_agent.sh stop` if it starts at login: `tools/login_agent.sh` in the repository, `./login_agent.sh`
   in a download).
2. Copy the backup over your `dhanboard.db` ([where it is](#where-your-data-is), or the file `DHANBOARD_DB` names), keeping the
   name `dhanboard.db`. If `dhanboard.db-wal` or `dhanboard.db-shm` are beside it, move them away first: they belong to the old
   database.
3. Start the server again (`login_agent.sh start`, if it starts at login).

### Google Drive Backup

An advanced option, for those at home in Google Cloud. A [folder backup](#backup-to-a-folder) needs none of this, and wins when
both are set.

1. In Google Cloud, create an OAuth client of the "Desktop app" kind and publish the app ("In production"): while it is "Testing",
   Google ends the sign-in after 7 days. The `drive.file` scope needs no review by Google.
2. Put `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET` in `.env` and restart the server.
3. In the browser, open **Imports**, then **Backup**, choose **Google Drive, with a sign-in**, press **Sign in to Google Drive**
   and continue at Google (or run `dhan backup` once). The sign-in is kept in the system's secret store.

With `INBOX_SYNC_ENABLED=1` the server then makes the copies by itself.

---

## Statements by Email

Optional: files can always be imported by hand, in the browser. It works on a Mac, Windows and Linux; its passwords are kept in
the system's secret store. Set it up in the browser (**Imports**, then **Set it up**), or with `dhan inbox setup` in a terminal.
Files can still be imported by hand, and one that also came by email counts once.

Dhanboard reads a Gmail account that receives nothing but statements. It opens it read-only over IMAP with an app password:
nothing in the mailbox is marked, moved or deleted, and links in emails are never opened.

### Setting it up

1. Create a Gmail account for statements only, turn on 2-step verification and create an **app password**.
2. Add every household member: in the browser (**Imports**, then **Set up people and past statements**).
3. Open **Imports**, then **Set it up** (or **Statements by email settings** once it is set up). Fill in the mailbox address,
   its app password, the password you chose on the CAMS form, each member's birth date (NPS and Paasa use it in their PDF
   passwords) and the addresses each member forwards from. Passwords go to the system's secret store (see above), never to
   the database or `.env`, and the page only ever shows them as saved. `dhan inbox setup` asks the same in a terminal.
4. In each member's own Gmail, add a filter that forwards provider mail to the statements mailbox. The page **Statements by
   email** (from **Imports**) says which emails to turn on for what you own, and has the filters to paste:

| Provider | Sender | Filter |
|---|---|---|
| CDSL eCAS | `cdslstatement.com` | with attachment |
| CAMS CAS | `camsonline.com` | with attachment |
| MF Central CAS | `mfcentral.com` | with attachment |
| NPS (Protean) | `proteantech.in` | with attachment |
| Interactive Brokers (Flex query email) | `interactivebrokers.com` | with attachment |
| Zerodha contract notes | `reportsmailer.zerodha.net`, subject "Contract Note" | with attachment |
| Paasa | `paasa.co` | **without** the attachment condition: an order is in the email's text |

5. **Test the mailbox** on the same page (or `dhan inbox test`) confirms the mailbox can be read.

Mail is trusted only when Gmail's own DKIM check passed for the provider's domain, or when it comes from an address of the
household. Statements without an email of their own are sent by hand, with Gmail's Forward button (a filter keeps the bank as
the sender, which is not trusted): FD advices, the EPF passbook, the PPF statement, the
Zerodha tradebook (past trades) and Fidelity's lot files. Put the ticker in the subject of a Fidelity email if you hold more than one.

### What is read

| Statement | What it brings |
|---|---|
| CDSL eCAS (monthly) | Mutual fund transactions, plus demat holdings compared with Dhanboard |
| MF Central CAS | Mutual funds for members without a demat account; the half-yearly one has holdings only |
| CAMS CAS | Mutual funds; the authority on dates when CDSL or MF Central differ |
| NPS statement (PDF or CSV) | Contributions, billing and units per scheme |
| HDFC, ICICI, SBI FD advice | The deposit's terms; the bank wins over what was typed |
| EPF passbook, PPF statement | Contributions, interest and balance |
| Zerodha contract note | The day's share, ETF and SGB trades. It waits if it has futures or options, intraday trades, brokerage, or trades that do not add up |
| Zerodha tradebook | Indian stock trades. It can overlap contract notes: a trade in both is stored once |
| Fidelity open and closed lots | US shares by lot; a sold portion keeps its own cost |
| IBKR Flex Trades CSV | US trades. The query needs at least Symbol, DateTime, TransactionType, AssetClass, CurrencyPrimary, Quantity, TradePrice, plus TradeID, Buy/Sell, IBCommission and ISIN |
| Paasa "order executed" email | One US trade, on New York's trade date |
| Paasa weekly snapshot | Compared with the Paasa trades; a difference says which order email to forward |
| MFU CoTS | Recognised, not imported (MF Central covers the same funds) |

US trades are converted at SBI's TT buying rate last published in the month before the trade.

### What happens to each file

Each file is imported into an in-memory copy of the database first. It is saved for real only when nothing looks wrong:
no importer warning, closing balances that match, nothing sold that was never bought. Otherwise it **waits** with the reason,
and is tried again at every check, so a statement waiting for an earlier one is saved once that arrives. On the Imports page
(or `dhan inbox waiting`) you can approve a waiting file in spite of its reason, or dismiss it. Every saved file is an
import batch that can be undone, unless a later import changed the same holdings.

Uploading files by hand still works once the mailbox is set up, for past statements.

### Downloading by hand

For a file that has no email of its own, or a past period:

- **Mutual funds**: request the CAMS CAS (Detailed, with zero balance folios) or the MF Central CAS.
- **Zerodha**: the year-wise tradebook CSV for each financial year, for trades from before the contract notes were forwarded.
- **NPS**: transaction statements from [Protean CRA](https://cra.nps-proteantech.in/CRA/), Tier 1 and Tier 2.
- **EPF**: year-wise passbook PDFs from [EPFO](https://passbook.epfindia.gov.in/MemberPassBook/login).
- **PPF**: the SBI account statement as CSV.
- **Fidelity**: the open lots and closed lots CSVs of one ticker, in USD.
- **IBKR**: an Activity Flex Query with the Trades section, as CSV. Only USD stock trades are imported.
- **FDs**: the bank's advice PDF (HDFC, ICICI, SBI). For another bank, enter the FD with `dhan add fd`.

Email them to the statements mailbox, or import them in the browser. Password-protected files are opened with the passwords
saved on the **Statements by email** page.

---

## Running by Itself

Started with a double-click (unless `.env` sets `INBOX_SYNC_ENABLED=0`), or with `INBOX_SYNC_ENABLED=1`, the server checks every
hour what is due, from the runs it has stored, so a Mac that was asleep or off
catches up when it is back:

| Job | When |
|---|---|
| Prices and a net worth snapshot | Once a day; **Update now** on the Imports page does the same at any time |
| Statement check | Once a month, from the 20th (statements arrive between about the 3rd and the 20th). A missed month is caught up; **Check now** on the Imports page does the same at any time; from the 20th it also counts as the month's check |
| Summary email | Subject "Dhanboard: your portfolio for December 2026". After every statement check, scheduled or **Check now** (each press sends one), from the statements mailbox to the default member, or with none (people added in the app) the first person with an address; **Statements by email** says who, and **Imports** whether the last one went: net worth and its change, progress of all goals together, invested amount, current value and XIRR by type, what came, what waits or is missing, FDs maturing in 45 days. Amounts are in, but not in the subject or the preview line; PANs, account numbers and file names are not |
| Backup | After each statement check, and after a file saved later, such as one you approve. To the place chosen on the **Backup** page or in `BACKUP_DIR`; to Google Drive once you have signed in there |
| Notification (macOS, Windows, or Linux with `notify-send`) | Only when a file waits, a monthly statement has not come for 35 days, or a scheduled run failed. A failed run is tried again at the next hourly check, a failed backup a day later |

Saving a statement also takes a snapshot, so the Net Worth chart moves with it.

EPF has no monthly statement, so `EPF_AUTOFILL_ON_STARTUP=1` adds each month's contribution with the last month's amounts.
When the passbook is imported, its row takes the place of the estimate for the same month; nothing is doubled.

A login agent starts the server with both set, now and at every login. From a source build, build the server first (see [Build from source](#build-from-source)):

```bash
tools/login_agent.sh install   # log in ~/Library/Logs/dhanboard.log
tools/login_agent.sh stop      # before running another server on the same port; `start` to bring it back
tools/login_agent.sh remove
tools/login_agent.sh where     # the server and folder it uses
```

In a download, `login_agent.sh` sits beside the server and runs it in that folder, with the `.env`
there; use `./login_agent.sh` in place of `tools/login_agent.sh`. The other settings come from `.env`. The web app is part of the server, so there is nothing else to start.

---

## CLI Commands

`dhan` asks the running server, so what it imports or changes shows in the web app at once. Build it with
`cargo build --release -p dhan`; the examples below write `dhan` for `./target/release/dhan`.

```bash
export DHANBOARD_API=http://127.0.0.1:8000   # the default; change it with PORT in .env
export API_TOKEN=...                         # the server's, when it has one
```

### Quick Start (first-time setup)

If your database is empty, run the interactive wizard to import all your investments step by step:

```bash
dhan quick-start
```

The wizard guides you through PPF, EPF, Mutual Funds, NPS, Indian Stocks (Zerodha), US Stocks (IBKR), FD, RD, Gold, and Real Estate — one asset type at a time. It auto-detects existing members or helps you create one.

### Member Management

Each household member is identified by PAN. A member must exist before any data can be imported for them.

```bash
# Add a member (required once per PAN before importing)
dhan add-member --pan ABCDE1234F --member-name "Asha"
dhan add-member --pan XYZAB5678G --member-name "Spouse"
```

### Import Data

Once the statements mailbox is set up, email the files there instead: the commands below are then refused.

```bash
dhan inbox check [--dry-run]   # import what has arrived; --dry-run shows what would happen and saves nothing
dhan inbox waiting             # files waiting for a decision, and why
dhan inbox approve <id>        # save one in spite of its reasons
dhan inbox dismiss <id>        # finish with one without saving it
dhan inbox identify            # what each waiting file is and whose; saves nothing
```

Before the mailbox, or for a repair:

Every file is first tried on a copy of the database. You see what it would add and confirm; if something looks wrong, such as units
that do not match the statement, you see the risks and have to type `YES`. A backup is taken before saving.

All import commands require `--pan` to identify which household member the data belongs to.

```bash
dhan import ppf <ppf_csv_file> --pan ABCDE1234F        # SBI PPF account statement CSV
dhan import epf <epf_pdf_file> --pan ABCDE1234F        # EPFO member passbook PDF
dhan import cas <cas_pdf_file> --pan ABCDE1234F        # CAMS/KFintech CAS PDF (mutual funds)
dhan import nps <nps_file> --pan ABCDE1234F            # NPS statement, CSV or PDF without password
dhan import zerodha <tradebook_csv> --pan ABCDE1234F   # Zerodha tradebook CSV
dhan import fidelity-lots --open <open_lots.csv> --closed <closed_lots.csv> --ticker AMZN --pan ABCDE1234F
dhan import ibkr <flex_trades.csv> --pan ABCDE1234F    # Interactive Brokers trades
```

Optionally pass `--member-name "Name"` to create the member if they do not exist yet. `--yes` answers the first question, but never a risk.

US trades are converted at SBI's TT buying rate of the end of the month before, which is fetched for you. To use another rate, pass
`--exchange-rates '{"2025-03": 86.5}'`.

All imports are idempotent — re-importing the same file creates 0 new records. CAS statements can also overlap or arrive in any order.

### Add Assets Manually

Add property and physical gold in the browser: **Holdings**, then **Add a property** or **Add physical gold**. On the holding's page you
record more purchases or a sale, correct an entry, or delete a holding added by mistake. A property is sold whole; a part sale is not supported.

The command line does the same, and more. Only for what no statement covers: real estate, physical gold, SGBs, RDs, and FDs of banks whose advice is not read. Each command shows
the risk and asks you to type `YES`. Stocks, funds, NPS, EPF and PPF are refused. To repair data by hand, start the server with
`ALLOW_MANUAL_ENTRY=1`, and restart it without afterwards.

```bash
dhan add fd        --name "Co-op FD" --bank "City Co-op" --principal 500000 --rate 7.1 --start 2024-01-15 --maturity 2025-01-15 --compounding QUARTERLY --pan ABCDE1234F
dhan add rd        --name "SBI RD" --bank SBI --installment 10000 --rate 6.5 --start 2024-01-01 --maturity 2026-01-01 --compounding QUARTERLY --pan ABCDE1234F
dhan add real-estate --name "My Flat" --purchase-amount 7500000 --purchase-date 2021-01-15 --current-value 12000000 --value-date 2024-01-01 --pan ABCDE1234F
dhan add gold      --name "Digital Gold" --date 2023-06-01 --units 10 --price 5800 --pan ABCDE1234F
dhan add sgb       --name SGBDE31III --date 2023-12-28 --units 50 --price 6199 --pan ABCDE1234F
```

Name a gold bond by its NSE symbol, as above: that is how its price is found.

### Add Transactions and Valuations

```bash
# Manual transaction
dhan add txn --asset "Digital Gold" --type SELL --date 2024-09-01 --amount 30000 --units 5 --price 6000

# Manual valuation of real estate
dhan add valuation --asset "My Flat" --value 13000000 --date 2025-01-01
```

### Goal Management

```bash
dhan add goal --name "Retirement" --target 10000000 --date 2040-01-01 --asset "HDFC MF:50" --asset "PPF SBI:50"
dhan add goal --name "Emergency Fund" --target 500000 --date 2026-12-31

dhan update goal-allocation --goal "Retirement" --asset "HDFC MF" --pct 30
dhan remove goal-allocation --goal "Retirement" --asset "HDFC MF"
dhan delete goal --name "Retirement"
```

### Data Management

```bash
dhan list assets      # List all assets
dhan refresh-prices   # Refresh prices for all market assets
dhan snapshot         # Create a portfolio snapshot
dhan fetch-corp-actions   # NSE bonus, split and dividend events
dhan backup           # Back up now: to the folder in BACKUP_DIR, or to Google Drive (signs in the first time)
dhan backup --sign-in-again   # Google Drive: keep the copies in another Google account
dhan backup --folder my-custom-folder   # Google Drive only
```

Run `dhan --help` for every command, and `--help` after any of them for its flags.

### ITR Preparation

```bash
dhan itr prepare  --pan ABCDE1234F --fy 2025-26
dhan itr prefill  --pan ABCDE1234F --fy 2025-26 --file <pre-filled.json>
dhan itr form16   --pan ABCDE1234F --fy 2025-26 --file <form16.pdf>
dhan itr check    --pan ABCDE1234F --fy 2025-26   # what is still missing
dhan itr generate --pan ABCDE1234F --fy 2025-26   # --confirm: although figures differ from the department's
dhan itr download --pan ABCDE1234F --fy 2025-26 --out itr.json   # readable by you alone
dhan itr revise   --pan ABCDE1234F --fy 2025-26   # copy a filed return, to correct it
```

**What you need**

| File | Where from | Needed? |
|---|---|---|
| Pre-filled JSON | Tax portal → e-File → Income Tax Returns → Download Pre-filled Data, for the right assessment year | Recommended: your details, bank accounts, salary, interest, TDS, challans and old losses |
| Form 16 PDF | Employer | For a salary: exemptions and deductions |
| Basic pay for the year | Your payslips | Only when your employer pays into NPS and the Form 16 has no annexure listing it |
| 26AS, AIS, challans | Tax portal | Only for what the pre-filled file lacks; the same tax is not counted twice |
| Last year's return JSON | Tax portal | Only without a pre-filled file |

**File a return** has five steps. The pre-filled file only fills what is empty. **Review** puts each figure beside the department's; where they differ you
keep yours, take theirs or type another. Anything left open needs one more confirmation before the file is made. Review also compares both tax regimes.

**What you own and owe (Schedule AL)** is needed above ₹1 crore of income. It fills itself in, at cost on 31 March, and shows where each figure comes from:
- Shares, funds, gold and deposits come from Dhanboard; a gold fund counts as a security, not jewellery
- The rest comes from your cards on the **Family** page, entered once. Home: `Cost`, `Share` (your part of the cost), `Address` ending in the PIN code.
  Vehicle: `Cost`. Loan: `Balance Owed`, `Balance As Of`, `Interest Rate`, `EMI`; the balance on 31 March is worked out, so update it after a prepayment.
  Life insurance: `Annual Premium`, `Started On`; the premiums paid count, not the cover
- Each year you type the savings balances and tick that the list is complete. Cash and anything else is kept from last year. A box changed by hand stays

**Late or revised.** Under Documents say which return it is. A late return can only use the new regime. A revised one needs the acknowledgement number and
date of the first; add the filed JSON, then **Revise it** makes a copy to correct.

**In the official utility** choose File Return, then "Import draft ITR filled in Online mode or import JSON generated from Excel/HTML utility", and attach
the file. Skip the questions, open each schedule and press Confirm. For Schedule AL it asks whether you own immovable property: if you own none, answer No
there, as the file has no place for it. Late interest and fees are worked out there too. Check everything, then submit there: the app never contacts the tax portal, and the
portal refuses the file if it is uploaded directly ("Invalid Software Provider ID").

---

## Price Feeds

Prices are refreshed daily by the schedule (see [Running by Itself](#running-by-itself)), and on demand with
**Update now** on the Imports page or `dhan refresh-prices`; either also counts as the day's refresh. mfapi.in sometimes leaves a call
unanswered, so a fund that got no price is asked once more. A holding whose price could not be fetched keeps its last one and says so.

| Asset class | Source | Staleness threshold |
|---|---|---|
| Mutual funds (NAV) | [mfapi.in](https://mfapi.in) | 1 day |
| NPS (NAV) | [npsnav.in](https://npsnav.in/api) | 1 day |
| Indian stocks and gold ETFs | [Yahoo Finance](https://finance.yahoo.com/) (NSE/BSE) | 6 hours |
| US stocks + forex | Yahoo Finance | 6 hours |
| Physical and digital gold | [GoodReturns](https://www.goodreturns.in/gold-rates/) | 6 hours |
| SGBs | NSE | 6 hours |
| The index fund to compare with | mfapi.in, its whole NAV history | read once a day, when the comparison is shown |

---

## Docker

One container holds the server, with the web app built in, and `dhan`. Docker builds everything, so no Rust or Node is needed:

```bash
docker build -t dhanboard .
docker volume create dhanboard-data
mkdir -p ~/.config/dhanboard     # outside the repository, readable by you only
(umask 077 && echo "API_TOKEN=$(openssl rand -hex 32)" > ~/.config/dhanboard/docker.env)
docker run -d --name dhanboard -p 127.0.0.1:8080:8080 -v dhanboard-data:/data \
  --env-file ~/.config/dhanboard/docker.env dhanboard
docker exec -it dhanboard dhan list assets
```

Open http://127.0.0.1:8080 and give the token from that file.

**Notes:**
- The container listens on all its addresses, so it refuses to start without an `API_TOKEN` of 32 characters or more; the
  `127.0.0.1:` in `-p` keeps it to this computer.
- The database is `/data/dhanboard.db` in the volume, never in the image. Other settings go in the same `docker.env`.
- No system secret store or notifications are in a container, so the statements mailbox and the Google Drive backup are not
  available there; everything else works.
- A folder on the machine (`-v "$PWD/data:/data"`) works too if the container's user can write it: add `--user "$(id -u):$(id -g)"`.

---

## Using the App

Open http://127.0.0.1:8000 with the server running. The member selector in the top bar chooses whose holdings every
page shows (Goals use everyone's; Tax picks one PAN of its own).

| Tab | What it shows |
|---|---|
| Overview | Net worth: the holdings less what is owed on open loans. The holdings split into money added and growth; progress of all goals together; what needs attention; asset allocation against your targets; the open loans; what each type returned; the same money in a Nifty 50 index fund |
| Holdings | Every holding in one table, open or closed, grouped by type or asset class, with all-time P&L and XIRR per group. A holding opens its lots and transactions |
| Goals | Progress of all goals together, then funding and projection of each: try a monthly amount and growth rate before saving. Share out all holdings on one screen; a closed holding drops out of its goals, and what replaces it is listed under "Not in any goal". **Retirement:** whether the money lasts, and what more to save each month |
| Tax | **This year:** estimated tax, total income, payments. **Save tax:** gains to take tax-free and losses to use. **File a return:** five steps to the ITR file |
| Family | Accounts, insurance, loans, property, utilities, contacts, documents and links. An open loan with its balance, the date of that balance, its interest rate and EMI says about what is owed now and the month the EMI pays it off; that amount is taken off net worth on the Overview |

The button in the top bar with the last update opens **Imports**: last and next check, Check now, the last price update, Update now, waiting files,
missing statements, and recent imports with undo. The eye hides all amounts.

**Loans and net worth.** Net worth on the Overview is what the holdings are worth less what is owed today on the open loans
of the Family page, for the people chosen; a loan that is nobody's in particular counts when everyone is chosen. A loan with no
balance yet is listed but not taken off. The chart, the change over time and the daily
snapshots are of the holdings, as before. The summary email takes the loans off too, and lists them after the holdings.

**Asset allocation.** Shares are of everything you hold, real estate included. Set a target for equity, debt or gold with **Edit targets**,
and the range you accept; outside it, Overview says how much to move or add. Real estate takes no target.

**Against an index fund.** The Overview, and each holding's page, put the holdings beside the UTI Nifty 50 Index Fund (direct plan,
growth option): every payment into them buys the fund's units at that day's price, every payment out of them sells some, and
what the fund would hold is valued at its latest price, with its XIRR beside yours. The fund's price has the dividends of its
shares in it, and its costs taken off. It is an estimate of what might have been, not advice. Its prices come from mfapi.in, so
without the internet, or for payments from before the fund's prices start, it says so instead.

**Retirement.** Under Goals, **Retirement** starts from everyone's open holdings and asks your age and what you spend a month today.
It says the age the money lasts to, and how much more to save each month until retirement for it to last to the age you plan to.
EPF can be spent from retirement, NPS from 60 (or retirement, if later) with a share of it buying an annuity, PPF from the day it
matures, and everything else at any time. Property is left out. Every assumption (retirement age, inflation, growth before and after
retirement, today's EPF and PPF rates, the NPS annuity share and rate) is on the screen to change, and what you type is kept in that browser
only. Growth is steady and tax is not taken off, so it is an estimate, not advice.

**Tax for each person.** Each PAN is taxed separately. With nothing else entered, interest, dividends and gains are the whole income, so a small
income falls in the low slabs. Under **Total income** add a rough salary, rent and other income; a Form 16 added under **File a return** takes the place
of the rough salary. Salary and rent carry over to the next year until you change them. Tax on the salary itself is left out, because the
employer deducts it. It is an estimate under the new regime; the return works out the exact tax and compares both regimes.

---

## Development

[CONTRIBUTING.md](CONTRIBUTING.md) says how to build it, report a problem or suggest a statement format, [SECURITY.md](SECURITY.md)
how to report a security problem privately, and [CHANGELOG.md](CHANGELOG.md) what changed in each release.

To work on the screens, run the server and, in another terminal, `cd web && npm run dev`: http://localhost:5173 shows each change as
you save it. After changing an API route, run `UPDATE_OPENAPI=1 cargo test -p dhan-api --test openapi`, then `npm run api:types` in
`web/`, so the web app's types follow.

### Testing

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

## Repository layout

```text
crates/
  dhan-domain      core types: assets, transactions, money in paise, PAN, financial years
  dhan-pytext      text and number rules (whitespace, case, int/float, regex, dates, decoding)
  dhan-rules       bundled tax rates, ITR schemas, SBI TT rates, mutual fund scheme list
  dhan-engine      pure maths: lots, XIRR, capital gains, slab tax, deposits, goals
  dhan-itr         pure ITR preparation: schedules, tax, ITR-1 and ITR-2 builders, Form 16
  dhan-ports       traits for everything outside the core: the store and its repositories, the clock
  dhan-pdf         PDF text and tables
  dhan-importers   statement importers, Form 26AS, AIS, challans
  dhan-store       SQLite storage: the 19-table schema, repositories, undo log
  dhan-services    use cases
  dhan-adapters    price feeds, mail, secret stores, Google Drive
  dhan-api         HTTP API
  dhan-testkit     test builders and fakes
apps/
  dhanboard-server the server
  dhan             the command line
web/               the web app (React, TypeScript, Vite), built into the server
tools/             repository checks and the login agent; .githooks/ runs the personal-data check
docs/              architecture, glossary, tax rules
Dockerfile         one container: the server and dhan
```

How the pieces fit is in [docs/architecture.md](docs/architecture.md); the rules behind them
are in [CLAUDE.md](CLAUDE.md); the words are in [docs/glossary.md](docs/glossary.md) and the tax
rates in [docs/tax-rules.md](docs/tax-rules.md).

## Licence

Apache-2.0
