# Changelog

What a user notices in each release. Dates are when it was published.

## Unreleased

## 0.1.1 (2026-12-30)

### Added
- Against a Nifty 50 index fund: what the same money, put in and taken out on the same days, would be worth in an index fund, with
  its XIRR, on the overview and on each holding's page
- Loans on the Family page say about what is owed now, and the month the EMI pays them off, from the card's own balance, rate and
  EMI
- A retirement planner under Goals: whether everyone's money lasts to the age you plan to, and how much more to save each
  month. It counts when EPF, NPS and PPF can be spent and the NPS annuity, and shows every assumption to change
- Set up Dhanboard in the browser: add the people of the household, and bring in past statement files. Each file is recognised, shown
  before it is saved, and asks for its password when it is locked
- A list of which statement to download for each kind of investment, and where
- Tick what each person owns in the setup: it lists only the statements you need, and a reminder names what is still missing
- Add property and physical gold in the browser, record a sale, and correct or delete what you typed
- A mailbox check says why emails were ignored, and which of them may hold a statement
- Which emails to turn on for what you own, with the Gmail filters to paste
- Shares in your demat account that are missing here are shown on the Imports and setup pages
- Double-click to start: Dhanboard opens in the browser, and joins one that is already running
- A new database is kept in the system's usual folder, wherever the app is; one you already have is used where it is
- Try the demo with one click, apart from your own data, and leave it the same way
- Choose where backups go, and back up now, in the browser
- Fetch bonuses, splits and dividends from the Imports page; they are also fetched after each automatic mailbox check
- Bring back a statement file you dismissed
- A sign that a mailbox check or price update is running
- Set up statements by email in the browser, on a Mac, Windows and Linux
- Starting Dhanboard at each login is a switch on the Imports page, on a Mac, Windows and Linux; no terminal needed
- The Imports page says whether the last summary email was sent, to whom, and why not; a failure is in the server's log too
- When the page waits for the computer to allow the use of saved passwords, it says so instead of showing grey bars
- Start at login, and notifications, on Windows and Linux too

### Changed
- The demo household holds other, newly made-up investments
- Net worth on the Overview takes off what is owed on the open loans of the Family page, and the Overview lists those loans.
  The chart and the daily snapshots are still of the holdings
- Schedule FA of the tax return has a row for each vesting or purchase of a foreign share (Table A3), each with its own values,
  and the broker's account they are held in (Table A2). Its details are asked once and kept for the next year, or read from
  the return already filed
- The summary email takes open loans off net worth too, and lists them after the holdings
- No other web page may reach the data unless you list it in `CORS_ORIGINS`. A page at `http://localhost:3000` could before; if your
  `.env` was copied from `.env.example`, delete its `CORS_ORIGINS` line
- The summary email has the Dhanboard name and logo, comes from "Dhanboard", keeps amounts out of the inbox preview, and says so when
  there are no goals or no earlier month to compare with
- A statement in a name that is not in the household is saved only once you accept that
- The README, website and wiki start with the double-click and the browser; the terminal steps come after, for
  v0.1.0 and for those who prefer them
- The website and README open with "Statements in by email. Tax return out as a file.", and the website shows the app on its
  first screen
- The website has a section on the tax return: its five steps, the comparison with the department's figures, foreign shares, and
  its limits
- The website's section on statements by email says that the mailbox is read-only, which mail is trusted, and that nothing runs
  outside your computer
- A comparison page on the website: Dhanboard beside Wealthfolio, Paisa, ArthSaarthi and a spreadsheet, with where each does more,
  and a source for every claim
- `START-HERE.txt` in each download says to back up before updating, to copy all the new files, and to start again with a double-click
- Files can be imported by hand with a statements mailbox set up
- A holding with no price is named on the overview, because net worth leaves it out

### Fixed
- The demat warning on the Imports and setup pages goes away once the missing trades are imported
- The pages no longer stop loading after several reloads, or with six Dhanboard tabs open
- On Linux, the library that talks to the Secret Service is updated for a security advisory (RUSTSEC-2026-0740)
- The summary email goes out when people were added in the app: to the first person with an address. The Statements by email page
  says who gets it
- Google Drive sign-in problems point to the Backup page, not to a command
- On a Mac, a Keychain problem says what went wrong and what to do
- Dhanboard opens from a link on another site
- The demo's tax return can be opened, and its net worth history reaches today
- `dhan add goal` ends with an error when a holding could not be given its share

## 0.1.0 (2026-12-29)

The first release with downloads, for macOS, Windows and Linux.
