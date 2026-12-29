//! The command line against a real Dhanboard server on made-up data: what each command
//! prints and what it leaves in the database.
#![allow(clippy::unwrap_used)] // a test file

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;

use clap::Parser;
use dhan::cli::Cli;
use dhan::{Client, Stop, Term};
use dhan_api::{App, HttpConfig, Options, Ports};
use dhan_ports::{SecretError, SecretStore};
use dhan_store::{Database, SqliteStore};
use dhan_testkit::fakes::{EmptyMailbox, FixedClock, Kept, NoBackup, NoWeb};
use serde_json::Value;

/// A server on a free port of this computer, with an empty database and no outside world.
struct Server {
    base: String,
}

impl Server {
    fn start(options: Options, token: Option<&str>) -> Server {
        Server::start_with(options, token, None)
    }

    fn start_with(options: Options, token: Option<&str>, drive: Option<Arc<Stand>>) -> Server {
        Server::start_full(options, token, drive, None)
    }

    /// A server whose machine cannot keep passwords, as on Linux without a Keychain.
    fn without_keychain() -> Server {
        Server::start_full(Options::default(), None, None, Some(Arc::new(NoKeychain)))
    }

    fn start_full(
        options: Options,
        token: Option<&str>,
        drive: Option<Arc<Stand>>,
        secrets: Option<Arc<dyn SecretStore>>,
    ) -> Server {
        let clock = Arc::new(FixedClock("2026-12-20T06:30:00Z".parse().unwrap()));
        let store = Arc::new(SqliteStore::new(
            Database::open_in_memory().unwrap(),
            clock.clone(),
        ));
        let kept = Kept::default();
        let ports = Ports {
            clock,
            web: Arc::new(NoWeb),
            secrets: secrets.unwrap_or_else(|| kept.secrets.clone()),
            mailbox: Arc::new(EmptyMailbox),
            sender: kept.mail.clone(),
            notifier: kept.notes.clone(),
            backup: Arc::new(NoBackup),
        };
        let config = HttpConfig {
            token: token.map(str::to_owned),
            ..HttpConfig::default()
        };
        let mut app = App::new(store, ports, options);
        if let Some(d) = drive {
            app = app.with_offsite(d);
        }
        let router = dhan_api::router(Arc::new(app), &config);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                axum::serve(
                    listener,
                    router.into_make_service_with_connect_info::<std::net::SocketAddr>(),
                )
                .await
                .unwrap();
            });
        });
        Server { base }
    }

    fn open() -> Server {
        Server::start(
            Options {
                allow_manual_entry: true,
                ..Options::default()
            },
            None,
        )
    }

    fn client(&self) -> Client {
        Client::new(&self.base, None)
    }
}

/// No place for passwords on this machine.
struct NoKeychain;

impl SecretStore for NoKeychain {
    fn get(&self, _: &str) -> Result<Option<String>, SecretError> {
        Err(SecretError("No Keychain here.".into()))
    }
    fn set(&self, _: &str, _: &str) -> Result<(), SecretError> {
        Err(SecretError("No Keychain here.".into()))
    }
}

/// A terminal with answers ready, keeping what it was told.
#[derive(Default)]
struct Script {
    answers: VecDeque<String>,
    asked: Vec<String>,
    said: Vec<String>,
    interactive: bool,
    /// Where the browser goes back to after a Google sign-in, standing in for the person.
    browser: Option<String>,
    opened: Vec<String>,
}

impl Script {
    fn answering(answers: &[&str]) -> Script {
        Script {
            answers: answers.iter().map(|a| (*a).to_owned()).collect(),
            interactive: true,
            ..Script::default()
        }
    }

    fn text(&self) -> String {
        self.said.join("\n")
    }
}

impl Term for Script {
    fn say(&mut self, line: &str) {
        self.said.push(line.to_owned());
    }
    fn interactive(&self) -> bool {
        self.interactive
    }
    fn ask(&mut self, prompt: &str) -> Option<String> {
        self.asked.push(prompt.to_owned());
        self.answers.pop_front()
    }
    fn secret(&mut self, prompt: &str) -> Option<String> {
        self.ask(prompt)
    }
    fn open(&mut self, url: &str) -> bool {
        self.opened.push(url.to_owned());
        let Some(base) = &self.browser else {
            return false;
        };
        let state = url.split("state=").nth(1).unwrap_or("");
        ureq::get(format!("{base}/oauth/google?state={state}&code=made-up"))
            .call()
            .is_ok()
    }
}

/// Google Drive (or, with `place` a folder, a backup folder), as a list of what was asked of it.
#[derive(Default)]
struct Stand {
    place: dhan_ports::OffsitePlace,
    signed_in: std::sync::Mutex<bool>,
    copies: std::sync::Mutex<Vec<Option<String>>>,
}

impl dhan_ports::Offsite for Stand {
    fn status(&self) -> dhan_ports::OffsiteStatus {
        dhan_ports::OffsiteStatus {
            place: self.place,
            configured: true,
            signed_in: *self.signed_in.lock().unwrap(),
            message: None,
            folder: "made-up-folder".into(),
            account: Some("someone@example.com".into()),
        }
    }
    fn sign_in_at(&self, _return_to: &str) -> Result<String, dhan_ports::OffsiteError> {
        Ok("https://accounts.google.com/auth?client_id=x&state=s1".into())
    }
    fn finish_sign_in(
        &self,
        state: &str,
        _code: &str,
    ) -> Result<Option<String>, dhan_ports::OffsiteError> {
        if state != "s1" {
            return Err(dhan_ports::OffsiteError::Failed("unknown".into()));
        }
        *self.signed_in.lock().unwrap() = true;
        Ok(Some("someone@example.com".into()))
    }
    fn back_up(
        &self,
        folder: Option<&str>,
    ) -> Result<dhan_ports::OffsiteCopy, dhan_ports::OffsiteError> {
        if !*self.signed_in.lock().unwrap() {
            return Err(dhan_ports::OffsiteError::SignInNeeded(
                "Sign in first.".into(),
            ));
        }
        self.copies.lock().unwrap().push(folder.map(str::to_owned));
        if self.place == dhan_ports::OffsitePlace::Folder {
            return Ok(dhan_ports::OffsiteCopy {
                place: self.place,
                name: "dhanboard_backup_2026-12-20T12-00-00.db".into(),
                folder: "/made-up/backups".into(),
                file_id: "/made-up/backups/dhanboard_backup_2026-12-20T12-00-00.db".into(),
            });
        }
        Ok(dhan_ports::OffsiteCopy {
            place: self.place,
            name: "dhanboard_backup_2026-12-20T12-00-00.db.gz".into(),
            folder: folder.unwrap_or("made-up-folder").into(),
            file_id: "file-1".into(),
        })
    }
}

fn reference(path: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/parity/reference")
        .join(path)
        .display()
        .to_string()
}

/// Runs `line` (split on spaces; `~` stands for a space inside an argument).
fn dhan(api: &Client, term: &mut Script, line: &str) -> Result<(), Stop> {
    dhan_args(api, term, line.split(' ').map(|a| a.replace('~', " ")))
}

/// As `dhan`, with the arguments given one by one: for a path, which may hold spaces or `~`
/// (a Windows short name such as `RUNNER~1`).
fn dhan_args(
    api: &Client,
    term: &mut Script,
    args: impl IntoIterator<Item = String>,
) -> Result<(), Stop> {
    let cli = Cli::try_parse_from(std::iter::once("dhan".to_owned()).chain(args)).unwrap();
    dhan::run(cli.command, api, term)
}

fn ok(api: &Client, line: &str) -> String {
    let mut term = Script::default();
    dhan(api, &mut term, line).unwrap_or_else(|e| panic!("{line}: {e}"));
    term.text()
}

fn holdings(api: &Client) -> Vec<Value> {
    api.get::<Value>("/holdings", &[]).unwrap()["holdings"]
        .as_array()
        .unwrap()
        .clone()
}

const PAN: &str = "ABCPE1234F";

#[test]
fn members_are_found_by_pan_or_made() {
    let s = Server::open();
    let api = s.client();
    let made = ok(
        &api,
        &format!(
            "add-member --pan {} --member-name Ravi~Tester",
            PAN.to_lowercase()
        ),
    );
    assert_eq!(
        made,
        format!("  → created member: Ravi Tester (id=1, PAN={PAN})")
    );
    // Without a name and with no one to ask, a new PAN is refused, with the way forward.
    let mut term = Script::default();
    let e = dhan(
        &api,
        &mut term,
        "add gold --name Coins --pan ABCPX1234F --date 2024-01-01 --units 1 --price 6000",
    )
    .unwrap_err();
    assert!(
        e.to_string()
            .starts_with("No member with PAN 'ABCPX1234F'."),
        "{e}"
    );
    assert!(e.to_string().contains("dhan add-member --pan ABCPX1234F"));
    // Asked for at a terminal.
    let mut term = Script::answering(&["Asha Tester"]);
    dhan(
        &api,
        &mut term,
        "add gold --name Coins --pan ABCPX1234F --date 2024-01-01 --units 1 --price 6000",
    )
    .unwrap();
    assert!(
        term.text()
            .contains("  → created member: Asha Tester (id=2, PAN=ABCPX1234F)")
    );
    // A PAN in the wrong shape never reaches the server.
    let mut term = Script::default();
    let e = dhan(&api, &mut term, "add-member --pan ABC123 --member-name X").unwrap_err();
    assert!(e.to_string().starts_with("Invalid PAN 'ABC123'"));
}

#[test]
fn a_file_is_previewed_asked_about_and_saved() {
    let s = Server::open();
    let api = s.client();
    let file = reference("csv/ppf_statement.csv");
    // Nobody to answer: nothing is saved.
    let mut term = Script::default();
    let e = dhan(
        &api,
        &mut term,
        &format!("import ppf {file} --pan {PAN} --member-name Ravi"),
    )
    .unwrap_err();
    assert!(
        e.to_string()
            .starts_with("Nothing was saved: this needs your confirmation"),
        "{e}"
    );
    assert_eq!(holdings(&api).len(), 0);
    // "n" at the question: nothing is saved either.
    let mut term = Script::answering(&["n"]);
    assert_eq!(
        dhan(&api, &mut term, &format!("import ppf {file} --pan {PAN}"))
            .unwrap_err()
            .to_string(),
        "Nothing was saved."
    );
    assert_eq!(term.asked, ["Save this? [y/N] "]);
    // --yes answers the question.
    let out = ok(&api, &format!("import ppf {file} --pan {PAN} --yes"));
    assert!(out.contains("Preview: "), "{out}");
    let saved = out.lines().last().unwrap();
    assert!(
        saved.starts_with("✓ PPF: ") && saved.ends_with(" skipped"),
        "{out}"
    );
    assert_eq!(holdings(&api).len(), 1);
    // Again: all already there.
    let again = ok(&api, &format!("import ppf {file} --pan {PAN} --yes"));
    assert!(again.contains(" 0 new, "), "{again}");
    assert!(
        again.ends_with("inserted, 0 skipped") || again.contains("✓ PPF: 0 inserted"),
        "{again}"
    );
}

#[test]
fn files_are_checked_before_they_are_sent() {
    let s = Server::open();
    let api = s.client();
    let mut term = Script::default();
    let e = dhan(
        &api,
        &mut term,
        &format!("import ppf /no/such.csv --pan {PAN} --member-name R"),
    )
    .unwrap_err();
    assert_eq!(e.to_string(), "File not found: /no/such.csv");
    let pdf = reference("c6/nps0.pdf");
    let e = dhan(&api, &mut term, &format!("import ppf {pdf} --pan {PAN}")).unwrap_err();
    assert!(
        e.to_string()
            .starts_with("Unexpected file extension '.pdf'"),
        "{e}"
    );
}

#[test]
fn deposits_and_purchases_are_typed_in() {
    let s = Server::open();
    let api = s.client();
    ok(&api, &format!("add-member --pan {PAN} --member-name Ravi"));
    let fd = ok(
        &api,
        &format!(
            "add fd --name Made-up~FD --pan {PAN} --bank Made-up~Bank --principal 500000 --rate 7.1 --start 2024-01-15 --maturity 2025-01-15"
        ),
    );
    assert!(
        fd.ends_with(
            "✓ FD created: Made-up FD (id=1) — ₹500,000 @ 7.1% until 2025-01-15 [matured]"
        ),
        "{fd}"
    );
    let rd = ok(
        &api,
        &format!(
            "add rd --name Made-up~RD --pan {PAN} --bank Made-up~Bank --installment 10000 --rate 6.5 --start 2025-01-01 --maturity 2030-01-01 --compounding MONTHLY"
        ),
    );
    assert!(
        rd.ends_with("✓ RD created: Made-up RD (id=2) — ₹10,000/month @ 6.5% until 2030-01-01"),
        "{rd}"
    );
    let detail: Value = api.get("/assets/1", &[]).unwrap();
    assert_eq!(detail["deposit"]["is_matured"], true);
    assert_eq!(detail["deposit"]["principal_amount"], 500000.0);
    // The second purchase goes to the same holding.
    let first = ok(
        &api,
        &format!("add gold --name Coins --pan {PAN} --date 2024-06-01 --units 10 --price 5800"),
    );
    assert!(first.contains("  → created asset: Coins (id=3)"), "{first}");
    assert!(
        first.ends_with("✓ Gold BUY: 10.0g × ₹5,800.00 = ₹58,000.00 on 2024-06-01"),
        "{first}"
    );
    let second = ok(
        &api,
        &format!("add gold --name Coins --pan {PAN} --date 2024-07-01 --units 2.5 --price 6000"),
    );
    assert!(
        second.contains("  → using existing asset: Coins (id=3)"),
        "{second}"
    );
    let txns: Value = api.get("/assets/3/transactions", &[]).unwrap();
    assert_eq!(txns["items"].as_array().map(Vec::len), Some(2), "{txns}");
    let rsu = ok(
        &api,
        &format!(
            "add rsu --name Made-up~RSU --identifier AMZN --pan {PAN} --date 2024-09-01 --units 5 --price 215 --forex 84 --notes Made-up~note"
        ),
    );
    assert!(
        rsu.ends_with("✓ RSU VEST: 5.0 × $215.00 @ ₹84.0 = ₹90,300.00 on 2024-09-01"),
        "{rsu}"
    );
    let estate = ok(
        &api,
        &format!(
            "add real-estate --name Made-up~Flat --pan {PAN} --purchase-amount 7500000 --purchase-date 2021-01-15 --current-value 12000000 --value-date 2024-01-01"
        ),
    );
    assert!(
        estate.ends_with("— purchased ₹7,500,000, current ₹12,000,000"),
        "{estate}"
    );
    let valued = ok(
        &api,
        "add valuation --asset Made-up~Flat --value 13000000 --date 2025-01-01",
    );
    assert!(
        valued.ends_with("✓ Valuation added: Made-up Flat → ₹13,000,000 on 2025-01-01"),
        "{valued}"
    );
    let txn = ok(
        &api,
        "add txn --asset Made-up~RSU --type VEST --date 2025-03-01 --amount -45000 --units 2 --price 225 --forex 86",
    );
    assert!(txn.contains("  → matched: Made-up RSU (id="), "{txn}");
    assert!(txn.ends_with("— VEST ₹-45,000.00 on 2025-03-01"), "{txn}");
    let listed = ok(&api, "list assets");
    assert!(
        listed.starts_with("ID    Name                                Type            Active\n─"),
        "{listed}"
    );
    assert!(
        listed.contains("3     Coins                               GOLD            ✓"),
        "{listed}"
    );
}

#[test]
fn a_risk_is_shown_and_must_be_accepted() {
    // Without ALLOW_MANUAL_ENTRY, what a statement brings needs its risk accepted.
    let s = Server::start(Options::default(), None);
    let api = s.client();
    ok(&api, &format!("add-member --pan {PAN} --member-name Ravi"));
    let line =
        format!("add sgb --name Made-up~SGB --pan {PAN} --date 2023-12-01 --units 50 --price 6200");
    let mut term = Script::answering(&["no"]);
    let refused = dhan(&api, &mut term, &line);
    assert_eq!(refused.unwrap_err().to_string(), "Nothing was saved.");
    assert!(term.text().contains("  ! "), "{}", term.text());
    assert_eq!(holdings(&api).len(), 0);
    let mut term = Script::answering(&["YES"]);
    dhan(&api, &mut term, &line).unwrap();
    // One question for the whole command, though it made a holding and a transaction.
    assert_eq!(term.asked, ["Type YES to save it anyway: "]);
    assert_eq!(holdings(&api).len(), 1);
    // What a statement brings cannot be typed in at all: the server's reason is passed on.
    let mut term = Script::answering(&["YES"]);
    let e = dhan(
        &api,
        &mut term,
        &format!(
            "add us-stock --name X --pan {PAN} --date 2024-01-01 --units 1 --price 1 --forex 80"
        ),
    )
    .unwrap_err();
    assert_eq!(term.asked.len(), 0, "{:?}", term.asked);
    assert!(
        e.to_string().contains("cannot be typed in") || e.to_string().contains("statement"),
        "{e}"
    );
    assert_eq!(holdings(&api).len(), 1);
}

#[test]
fn closed_lots_alone_are_imported() {
    let s = Server::open();
    let api = s.client();
    let dir = std::env::temp_dir().join(format!("dhan-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let open = std::fs::read_to_string(reference("csv/fidelity_open.csv")).unwrap();
    let header_only = dir.join("open.csv");
    std::fs::write(&header_only, format!("{}\n", open.lines().next().unwrap())).unwrap();
    let closed = reference("csv/fidelity_closed.csv");
    // Made-up rates for every month the file could need; the test server reads no website.
    let rates: Vec<String> = (2024..=2026)
        .flat_map(|y| (1..=12).map(move |m| format!("\"{y}-{m:02}\":85.0")))
        .collect();
    let args = [
        "import",
        "fidelity-lots",
        "--open",
        &header_only.display().to_string(),
        "--closed",
        &closed,
        "--ticker",
        "AMZN",
        "--pan",
        PAN,
        "--member-name",
        "Ravi",
        "--exchange-rates",
        &format!("{{{}}}", rates.join(",")),
    ];
    let mut term = Script::answering(&["y", "YES"]);
    let result = dhan_args(&api, &mut term, args.map(str::to_owned));
    let text = term.text();
    assert!(!text.contains("No lot rows found"), "{text}");
    assert!(text.contains("Closed lots: "), "{text} {result:?}");
    result.unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_epf_month_is_added_once() {
    let s = Server::open();
    let api = s.client();
    ok(&api, &format!("add-member --pan {PAN} --member-name Ravi"));
    api.post::<Value>(
        "/assets",
        &[("confirm", "true")],
        Some(&serde_json::json!({"name": "Made-up EPF", "asset_type": "EPF", "asset_class": "DEBT", "member_id": 1})),
    )
    .unwrap();
    let line = "add epf-contribution --asset Made-up~EPF --month-year 03/2026 --employee-share 5000 --employee-interest 500";
    let first = ok(&api, line);
    assert!(
        first.contains("  + CONTRIBUTION (Employer Share): ₹3,750.00"),
        "{first}"
    );
    assert!(
        first.contains("  + INTEREST (Employee Interest): ₹500.00"),
        "{first}"
    );
    assert!(
        first.ends_with("✓ EPF 03/2026: 4 inserted, 0 skipped"),
        "{first}"
    );
    let second = ok(&api, line);
    assert!(
        second.contains("  ~ skipped (duplicate): CONTRIBUTION (Employee Share)"),
        "{second}"
    );
    assert!(
        second.ends_with("✓ EPF 03/2026: 0 inserted, 4 skipped"),
        "{second}"
    );
    let txns: Value = api.get("/assets/1/transactions", &[]).unwrap();
    let dates: Vec<&str> = txns["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["date"].as_str().unwrap())
        .collect();
    assert_eq!(dates, ["2026-03-31"; 4]);
    let mut term = Script::default();
    assert_eq!(
        dhan(
            &api,
            &mut term,
            "add epf-contribution --asset EPF --month-year 2026-03 --employee-share 1"
        )
        .unwrap_err()
        .to_string(),
        "--month-year must be MM/YYYY (e.g. 03/2026)"
    );
}

#[test]
fn goals_and_their_shares() {
    let s = Server::open();
    let api = s.client();
    ok(&api, &format!("add-member --pan {PAN} --member-name Ravi"));
    ok(
        &api,
        &format!("add gold --name Coins --pan {PAN} --date 2024-06-01 --units 10 --price 5800"),
    );
    let unnamed = ok(
        &api,
        &format!("add sgb --name Made-up~SGB --pan {PAN} --date 2023-12-01 --units 5 --price 6200"),
    );
    assert!(
        unnamed.contains("'Made-up SGB' is not an NSE symbol, such as SGBDE31III"),
        "{unnamed}"
    );
    let named = ok(
        &api,
        &format!("add sgb --name SGBDE31III --pan {PAN} --date 2023-12-28 --units 5 --price 6199"),
    );
    assert!(!named.contains("NSE symbol"), "{named}");
    let mut term = Script::default();
    let e = dhan(
        &api,
        &mut term,
        "add goal --name Retirement --target 10000000 --date 2040-01-01 --asset Coins:100 --asset Made-up~SGB:50",
    )
    .unwrap_err();
    // The goal is made, but a script must be able to tell that a share is missing.
    assert_eq!(
        e.to_string(),
        "The goal was created, but 1 of 2 holdings could not be given a share."
    );
    let made = term.text();
    assert!(
        made.contains("✓ Goal created: Retirement (id=1) — ₹10,000,000 by 2040-01-01"),
        "{made}"
    );
    assert!(made.contains("  + Coins: 100%"), "{made}");
    // A holding's shares add up to 100% or to nothing: half of one alone is refused.
    assert!(
        made.contains(
            "  ! Failed to allocate 'Made-up SGB' 50%: Made-up SGB: the shares add up to 50%."
        ),
        "{made}"
    );
    ok(
        &api,
        "add goal --name House --target 5000000 --date 2030-01-01",
    );
    let mut term = Script::default();
    let e = dhan(
        &api,
        &mut term,
        "update goal-allocation --goal House --asset Coins --pct 50",
    )
    .unwrap_err();
    assert_eq!(
        e.to_string(),
        "No allocation found for 'Coins' in goal 'House'"
    );
    let e = dhan(
        &api,
        &mut term,
        "update goal-allocation --goal Retirement --asset Coins --pct 50",
    )
    .unwrap_err();
    assert!(e.to_string().contains("the shares add up to 50%"), "{e}");
    let removed = ok(
        &api,
        "remove goal-allocation --goal Retirement --asset Coins",
    );
    assert!(
        removed.ends_with("✓ Removed: 'Coins' from goal 'Retirement'"),
        "{removed}"
    );
    let gone = ok(&api, "delete goal --name Retirment");
    assert!(
        gone.contains("  → matched goal: Retirement (id=1)"),
        "{gone}"
    );
    assert!(
        gone.ends_with("✓ Goal deleted: Retirement (id=1)"),
        "{gone}"
    );
    let e = dhan(&api, &mut term, "delete goal --name zzzzzz").unwrap_err();
    assert_eq!(e.to_string(), "No goal matching 'zzzzzz'.");
}

#[test]
fn a_return_from_start_to_its_checks() {
    let s = Server::open();
    let api = s.client();
    let prepared = ok(
        &api,
        &format!("itr prepare --pan {PAN} --fy 2025-26 --member-name Ravi"),
    );
    assert!(
        prepared.ends_with("✓ Prepared ITR return 1 — FY 2025-26 (AY 2026-27, status=draft)"),
        "{prepared}"
    );
    let listed = ok(&api, &format!("itr list --pan {PAN}"));
    assert!(listed.contains("1     2025-26   2026-27   "), "{listed}");
    let checked = ok(&api, &format!("itr check --pan {PAN} --fy 2025-26"));
    assert!(checked.starts_with("Still missing:\n  • "), "{checked}");
    let assembled = ok(&api, &format!("itr assemble --pan {PAN} --fy 2025-26"));
    assert!(
        assembled.starts_with("✓ Assembled return 1 — form=ITR"),
        "{assembled}"
    );
    // The file is not made while details are missing.
    let mut term = Script::default();
    assert!(
        dhan(
            &api,
            &mut term,
            &format!("itr generate --pan {PAN} --fy 2025-26")
        )
        .is_err()
    );
    let e = dhan(
        &api,
        &mut term,
        &format!("itr check --pan {PAN} --fy 2024-25"),
    )
    .unwrap_err();
    assert!(
        e.to_string()
            .contains("→ Run: dhan itr prepare --pan ABCPE1234F --fy 2024-25"),
        "{e}"
    );
    let e = dhan(&api, &mut term, "itr list --pan ABCPX1234F").unwrap_err();
    assert!(
        e.to_string()
            .starts_with("No member with PAN 'ABCPX1234F'."),
        "{e}"
    );
}

#[test]
fn market_commands_and_the_mailbox() {
    let s = Server::open();
    let api = s.client();
    assert_eq!(ok(&api, "refresh-prices"), "✓ Price refresh triggered");
    assert!(ok(&api, "snapshot").starts_with("✓ Snapshot taken: 2026-12-20 — ₹0.00"));
    assert_eq!(
        ok(&api, "fetch-corp-actions"),
        "✓ Corp actions (all stocks): bonus=0, split=0, dividend=0, dividends corrected=0"
    );
    assert_eq!(ok(&api, "inbox waiting"), "0 file(s) waiting");
    let tested = ok(&api, "inbox test");
    assert!(
        tested.starts_with("Not connected: ") || tested.starts_with("Connected."),
        "{tested}"
    );
}

#[test]
fn the_server_must_be_there_and_given_its_token() {
    let mut term = Script::default();
    let gone = Client::new("http://127.0.0.1:9", None);
    let e = dhan(&gone, &mut term, "list assets").unwrap_err();
    assert_eq!(
        e.to_string(),
        "Cannot connect to http://127.0.0.1:9. Is the server running?"
    );
    let s = Server::start(Options::default(), Some("a-long-made-up-token-for-tests"));
    let e = dhan(&s.client(), &mut term, "list assets").unwrap_err();
    assert!(
        e.to_string().contains("API_TOKEN") || e.to_string().to_lowercase().contains("token"),
        "{e}"
    );
    let with = Client::new(&s.base, Some("a-long-made-up-token-for-tests".into()));
    dhan(&with, &mut term, "list assets").unwrap();
}

#[test]
fn passwords_are_not_sent_over_plain_http_to_another_computer() {
    let mut term = Script::answering(&["x"]);
    let far = Client::new("http://192.0.2.1:8000", None);
    let e = dhan(&far, &mut term, "inbox setup").unwrap_err();
    assert!(
        e.to_string()
            .starts_with("Passwords are only sent to this computer or over https.")
    );
    assert_eq!(term.asked.len(), 0);
}

#[test]
fn quick_start_walks_an_empty_household_through() {
    let s = Server::open();
    let api = s.client();
    let ppf = reference("csv/ppf_statement.csv");
    let answers = [
        "BAD",
        "ABCPE1234F",
        "Ravi Tester", // a PAN wrong once, then the member
        "y",
        &ppf,
        "y",
        "n", // PPF: one file, saved
        "n",
        "n",
        "n",
        "n",
        "n",
        "n", // EPF, CAS, NPS, Zerodha, Fidelity, IBKR
        "y",
        "Made-up FD",
        "Made-up Bank",
        "500000",
        "7.1",
        "2024-01-15",
        "2030-01-15",
        "",
        "n", // one FD
        "n", // RD
        "y",
        "Coins",
        "2024-06-01",
        "-1",
        "10",
        "5800",
        "n", // gold, a wrong amount once
        "n", // real estate
    ];
    let mut term = Script::answering(&answers);
    dhan(&api, &mut term, "quick-start").unwrap();
    let text = term.text();
    assert!(
        text.contains("  Invalid input. Please try again."),
        "{text}"
    );
    assert!(
        text.contains("  → created member: Ravi Tester (PAN: ABCPE1234F)"),
        "{text}"
    );
    assert!(text.contains("✓ PPF: "), "{text}");
    assert!(
        text.contains(
            "✓ FD created: Made-up FD (id=2) — ₹500,000 @ 7.1% until 2030-01-15 [active]"
        ),
        "{text}"
    );
    assert!(text.contains("✓ Gold BUY: 10.0g × ₹5,800.00"), "{text}");
    assert!(
        text.contains("  dhan snapshot         # save a portfolio snapshot"),
        "{text}"
    );
    // The answers ran out at the offer of statements by email, which is a no.
    assert_eq!(term.asked.last().map(String::as_str), Some(OFFER));
    assert_eq!(holdings(&api).len(), 3);
    // With holdings saved, it only points to the commands.
    let again = ok(&api, "quick-start");
    assert!(
        again.contains("Your database already has existing data."),
        "{again}"
    );
}

#[test]
fn quick_start_ends_only_at_the_end_of_input() {
    // The end of input stops it, wherever it comes.
    for answers in [
        &["ABCPE1234F"][..],
        &["ABCPE1234F", "Ravi", "y"],
        &[
            "ABCPE1234F",
            "Ravi",
            "n",
            "n",
            "n",
            "n",
            "n",
            "n",
            "n",
            "y",
            "x",
        ],
    ] {
        let s = Server::open();
        let mut term = Script::answering(answers);
        let e = dhan(&s.client(), &mut term, "quick-start").unwrap_err();
        assert!(e.to_string().contains("Quick-start stopped"), "{e}");
    }
    // Three wrong answers end that entry, not the wizard.
    let s = Server::open();
    let answers = [
        "ABCPE1234F",
        "Ravi",
        "n",
        "n",
        "n",
        "n",
        "n",
        "n",
        "n",
        "y",
        "FD",
        "Bank",
        "x",
        "x",
        "x",
        "n",
        "n",
        "n",
        "n",
    ];
    let mut term = Script::answering(&answers);
    dhan(&s.client(), &mut term, "quick-start").unwrap();
    assert!(
        term.text()
            .contains("  Add failed: Too many invalid attempts. Aborting."),
        "{}",
        term.text()
    );
    assert!(term.text().contains("Quick-start complete!"));
}

#[test]
fn the_demo_household_is_a_new_database() {
    let dir = std::env::temp_dir().join(format!("dhan-demo-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("demo.db");
    let run = || {
        std::process::Command::new(env!("CARGO_BIN_EXE_dhan"))
            .arg("demo")
            .arg(&db)
            .output()
            .unwrap()
    };
    let first = run();
    assert!(first.status.success(), "{first:?}");
    let said = String::from_utf8_lossy(&first.stdout);
    assert!(said.contains("made-up household"), "{said}");
    assert!(said.contains("  members: 2 rows"), "{said}");
    assert!(std::fs::metadata(&db).unwrap().len() > 100_000);
    // Never over an existing file.
    let second = run();
    assert!(!second.status.success());
    assert!(String::from_utf8_lossy(&second.stderr).contains("already exists"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_backup_signs_in_the_first_time() {
    let drive = Arc::new(Stand::default());
    let s = Server::start_with(Options::default(), None, Some(drive.clone()));
    let api = s.client();
    let mut term = Script {
        browser: Some(s.base.clone()),
        ..Script::default()
    };
    dhan(&api, &mut term, "backup").unwrap();
    let text = term.text();
    assert!(
        text.contains("  https://accounts.google.com/auth?client_id=x&state=s1"),
        "{text}"
    );
    assert!(
        text.contains("  → Signed in as someone@example.com."),
        "{text}"
    );
    assert!(text.ends_with("  → Uploaded dhanboard_backup_2026-12-20T12-00-00.db.gz to made-up-folder\n  → Done. File ID: file-1"), "{text}");
    // Signed in now: straight to the copy.
    let again = ok(&api, "backup --folder Other");
    assert!(!again.contains("sign in"), "{again}");
    assert!(again.contains(" to Other"), "{again}");
    assert_eq!(
        *drive.copies.lock().unwrap(),
        [None, Some("Other".to_owned())]
    );
    // Another account: asked for, and the server keeps the first until the new one comes.
    let mut term = Script {
        browser: Some(s.base.clone()),
        answers: vec![String::new()].into(),
        interactive: true,
        ..Script::default()
    };
    dhan(&api, &mut term, "backup --sign-in-again").unwrap();
    assert_eq!(term.opened.len(), 1);
    assert!(
        term.text()
            .contains("  → Signed in as someone@example.com.")
    );
    // Not from a script: nobody is there to say when the browser is done.
    let e = dhan(&api, &mut Script::default(), "backup --sign-in-again").unwrap_err();
    assert!(e.to_string().contains("in a terminal"), "{e}");
    // Without the flag, a kept sign-in is not replaced.
    let e = api.post::<Value>("/backup/sign-in", &[], None).unwrap_err();
    assert!(
        e.to_string()
            .contains("Already signed in to Google Drive as someone@example.com"),
        "{e}"
    );
    // A server without Drive says so.
    let plain = Server::open();
    let mut term = Script::default();
    let e = dhan(&plain.client(), &mut term, "backup").unwrap_err();
    assert_eq!(e.to_string(), "Backup is not set up on this server.");
}

/// The wizard's answers for a new household that adds nothing: a member, then no to every kind.
const NOTHING_TO_ADD: [&str; 13] = [
    "ABCPE1234F",
    "Ravi Tester",
    "n",
    "n",
    "n",
    "n",
    "n",
    "n",
    "n", // PPF, EPF, CAS, NPS, Zerodha, Fidelity, IBKR
    "n",
    "n",
    "n",
    "n", // FD, RD, gold, real estate
];

/// A made-up app password of the right shape (16 letters), built so that no scanner takes it
/// for a real one.
fn made_up_app_password() -> String {
    "abcd".repeat(4)
}

const OFFER: &str = "Import statements from email by themselves? (y/N) ";

#[test]
fn quick_start_offers_statements_by_email_at_the_end() {
    let s = Server::open();
    let api = s.client();
    let mut answers = NOTHING_TO_ADD.to_vec();
    answers.push("");
    let mut term = Script::answering(&answers);
    dhan(&api, &mut term, "quick-start").unwrap();
    assert_eq!(term.asked.last().map(String::as_str), Some(OFFER));
    let text = term.text();
    assert!(
        text.ends_with("Statements by email can be set up later: dhan inbox setup"),
        "{text}"
    );
    // No means no mailbox: nothing was saved.
    let page = api.get::<Value>("/inbox", &[]).unwrap();
    assert!(page["settings"]["address"].is_null(), "{page}");
}

#[test]
fn yes_to_statements_by_email_runs_the_mailbox_setup() {
    let s = Server::open();
    let api = s.client();
    let made_up = made_up_app_password();
    let mut answers = NOTHING_TO_ADD.to_vec();
    answers.extend([
        "y",
        "statements@example.com",
        made_up.as_str(),
        "",
        "",
        "", // CAMS password, the member's birth date and forwarding addresses left out
    ]);
    let mut term = Script::answering(&answers);
    dhan(&api, &mut term, "quick-start").unwrap();
    assert!(
        term.asked
            .iter()
            .any(|a| a.starts_with("Gmail address that receives the statements")),
        "{:?}",
        term.asked
    );
    let page = api.get::<Value>("/inbox", &[]).unwrap();
    assert_eq!(page["settings"]["address"], "statements@example.com");
    assert_eq!(page["settings"]["app_password_set"], true);
    // The password is never printed back.
    assert!(!term.text().contains(&made_up));
}

#[test]
fn statements_by_email_are_not_offered_without_someone_to_answer() {
    let s = Server::open();
    let mut term = Script::answering(&NOTHING_TO_ADD);
    term.interactive = false;
    dhan(&s.client(), &mut term, "quick-start").unwrap();
    assert!(!term.asked.iter().any(|a| a == OFFER), "{:?}", term.asked);
}

#[test]
fn statements_by_email_are_not_offered_once_the_mailbox_is_set() {
    let s = Server::open();
    let api = s.client();
    api.put::<Value>(
        "/inbox/settings",
        &serde_json::json!({"address": "statements@example.com", "app_password": made_up_app_password()}),
    )
    .unwrap();
    let mut term = Script::answering(&NOTHING_TO_ADD);
    dhan(&api, &mut term, "quick-start").unwrap();
    assert!(!term.asked.iter().any(|a| a == OFFER), "{:?}", term.asked);
}

#[test]
fn statements_by_email_are_not_offered_where_passwords_cannot_be_kept() {
    let s = Server::without_keychain();
    let mut term = Script::answering(&NOTHING_TO_ADD);
    dhan(&s.client(), &mut term, "quick-start").unwrap();
    assert!(!term.asked.iter().any(|a| a == OFFER), "{:?}", term.asked);
}

#[test]
fn a_household_with_data_is_offered_statements_by_email_too() {
    let s = Server::open();
    let api = s.client();
    let mut first = NOTHING_TO_ADD[..11].to_vec();
    first.extend(["y", "Coins", "2024-06-01", "10", "5800", "n"]); // one gold purchase
    first.extend(["n", "n"]); // no real estate, no mailbox
    let mut term = Script::answering(&first);
    dhan(&api, &mut term, "quick-start").unwrap();
    let mut again = Script::answering(&["n"]);
    dhan(&api, &mut again, "quick-start").unwrap();
    let text = again.text();
    assert!(
        text.contains("Your database already has existing data."),
        "{text}"
    );
    assert_eq!(again.asked, [OFFER]);
}

#[test]
fn a_mailbox_setup_that_fails_says_what_was_kept_and_how_to_try_again() {
    let s = Server::open();
    let api = s.client();
    let made_up = made_up_app_password();
    let mut answers = NOTHING_TO_ADD.to_vec();
    answers.extend([
        "y",
        "statements@example.com",
        made_up.as_str(),
        "",
        "1980-12-31",
    ]);
    let mut term = Script::answering(&answers);
    let e = dhan(&api, &mut term, "quick-start")
        .unwrap_err()
        .to_string();
    assert!(
        e.starts_with("Birth dates must look like 31-12-1980."),
        "{e}"
    );
    assert!(
        e.ends_with("What you added is saved. Set up statements by email later: dhan inbox setup"),
        "{e}"
    );
    // The member made in the wizard is kept.
    let members = api.get::<Value>("/members", &[]).unwrap();
    assert_eq!(members.as_array().unwrap().len(), 1, "{members}");
}

#[test]
fn a_backup_to_a_folder_says_where_the_copy_is() {
    let folder = Arc::new(Stand {
        place: dhan_ports::OffsitePlace::Folder,
        signed_in: std::sync::Mutex::new(true),
        ..Stand::default()
    });
    let s = Server::start_with(Options::default(), None, Some(folder));
    let text = ok(&s.client(), "backup");
    assert_eq!(
        text,
        "  → Saved dhanboard_backup_2026-12-20T12-00-00.db in /made-up/backups"
    );
}
