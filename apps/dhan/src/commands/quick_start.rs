//! `dhan quick-start`: the first-time wizard. It asks, kind by kind, for the files to import
//! and the holdings to type in, for a household with nothing saved yet.

use std::path::PathBuf;

use serde_json::Value;

use super::Consent;
use super::add;
use super::imports::{self, Statement};
use super::inbox;
use crate::cli::{Compounding, Deposit, Purchase};
use crate::client::{Client, Stop};
use crate::lookup::{self, Member};
use crate::term::Term;

/// Tries at each question before the wizard gives up.
const TRIES: usize = 3;

const HELP: &str = "\
Your database already has existing data. Use individual commands to add more:

  Import commands (server must be running):
    dhan import ppf <file> --pan <PAN>
    dhan import epf <file> --pan <PAN>
    dhan import cas <file> --pan <PAN>
    dhan import nps <file> --pan <PAN>
    dhan import zerodha <file> --pan <PAN>
    dhan import fidelity-lots --open open.csv --closed closed.csv --ticker AMZN --pan <PAN> --exchange-rates '{\"2025-03\": 86.5}'
    dhan import ibkr <file> --pan <PAN> --exchange-rates '{\"2026-05\": 86.0}'

  Manual add commands:
    dhan add fd --name ... --pan <PAN> --bank ... --principal ... --rate ... --start ... --maturity ... --compounding ...
    dhan add rd --name ... --pan <PAN> --bank ... --installment ... --rate ... --start ... --maturity ... --compounding ...
    dhan add gold --name ... --pan <PAN> --date ... --units ... --price ...
    dhan add real-estate --name ... --pan <PAN> --purchase-amount ... --purchase-date ... --current-value ... --value-date ...
";

pub(super) fn run(api: &Client, term: &mut dyn Term) -> Result<(), Stop> {
    term.say("");
    term.say("=== Portfolio Quick-Start ===");
    term.say("This wizard will guide you through importing all your investments.");
    term.say("");
    if !api.get::<Vec<Value>>("/assets", &[])?.is_empty() {
        for line in HELP.lines() {
            term.say(line);
        }
        term.say("");
        return offer_mailbox(api, term);
    }
    let mut w = Wizard {
        api,
        term,
        members: Vec::new(),
        ended: false,
    };
    w.members = w.members_to_use()?;
    for (label, kind) in [
        ("PPF", Statement::Ppf),
        ("EPF", Statement::Epf),
        ("Mutual Funds (CAS PDF)", Statement::Cas),
        ("NPS", Statement::Nps),
        ("Indian Stocks (Zerodha CSV)", Statement::Zerodha),
    ] {
        w.files(label, |w, member, path| {
            imports::statement(w.api, w.term, member, kind, &path, false)
        })?;
    }
    w.fidelity()?;
    w.files("US Stocks — IBKR Flex Trades CSV", |w, member, path| {
        imports::ibkr(w.api, w.term, member, &path, None, false)
    })?;
    w.typed("FD", |w, member| {
        let (terms, principal) = w.deposit("HDFC FD 2024", "Principal amount (INR): ")?;
        add::fd(
            w.api,
            w.term,
            &mut Consent::default(),
            member,
            &terms,
            principal,
            false,
        )
    })?;
    w.typed("RD", |w, member| {
        let (terms, installment) = w.deposit("SBI RD 2024", "Monthly installment (INR): ")?;
        add::rd(
            w.api,
            w.term,
            &mut Consent::default(),
            member,
            &terms,
            installment,
        )
    })?;
    w.typed("Gold", |w, member| {
        let purchase = Purchase {
            name: w.text("Name (e.g. Digital Gold): ")?,
            date: w.date("Purchase date (YYYY-MM-DD): ")?,
            units: w.amount("Units (grams): ")?,
            price: w.amount("Price per unit (INR/gram): ")?,
        };
        add::gold(w.api, w.term, &mut Consent::default(), member, &purchase)
    })?;
    w.typed("Real Estate", |w, member| {
        let name = w.text("Name (e.g. My Flat): ")?;
        let paid = w.amount("Purchase amount (INR): ")?;
        let bought = w.date("Purchase date (YYYY-MM-DD): ")?;
        let value = w.amount("Current value (INR): ")?;
        let valued = w.date("Value date (YYYY-MM-DD): ")?;
        let mut consent = Consent::default();
        add::real_estate(
            w.api,
            w.term,
            &mut consent,
            member,
            &name,
            (&bought, paid),
            (&valued, value),
        )
    })?;
    w.term.say("");
    w.term.say("Quick-start complete! Next steps:");
    w.term
        .say("  dhan refresh-prices   # fetch current prices for all assets");
    w.term
        .say("  dhan snapshot         # save a portfolio snapshot");
    offer_mailbox(api, w.term)
}

/// At the end, statements by email, offered and never forced: only to someone at the
/// terminal, with no mailbox set yet, on a machine that can keep its passwords.
fn offer_mailbox(api: &Client, term: &mut dyn Term) -> Result<(), Stop> {
    if !term.interactive() || !inbox::worth_offering(api) {
        return Ok(());
    }
    term.say("");
    let answer = term
        .ask("Import statements from email by themselves? (y/N) ")
        .unwrap_or_default();
    if matches!(answer.trim().to_lowercase().as_str(), "y" | "yes") {
        return inbox::setup(api, term).map_err(|e| {
            Stop::say(format!(
                "{e}\nWhat you added is saved. Set up statements by email later: dhan inbox setup"
            ))
        });
    }
    term.say("Statements by email can be set up later: dhan inbox setup");
    Ok(())
}

struct Wizard<'a> {
    api: &'a Client,
    term: &'a mut dyn Term,
    members: Vec<Member>,
    /// Set at the end of input, which ends the wizard wherever it comes.
    ended: bool,
}

impl Wizard<'_> {
    /// A line typed; the end of input stops the wizard.
    fn line(&mut self, prompt: &str) -> Result<String, Stop> {
        let Some(answer) = self.term.ask(prompt) else {
            self.ended = true;
            return Err(Stop::say("\nQuick-start stopped: no more input."));
        };
        Ok(answer.trim().to_owned())
    }

    fn yes(&mut self, prompt: &str) -> Result<bool, Stop> {
        Ok(self.line(prompt)?.to_lowercase() == "y")
    }

    /// An answer that `parse` accepts, within a few tries.
    fn valid<T>(&mut self, prompt: &str, parse: impl Fn(&str) -> Option<T>) -> Result<T, Stop> {
        self.valid_or(prompt, "  Invalid input. Please try again.", parse)
    }

    /// As [`Wizard::valid`], with its own line after a wrong answer.
    fn valid_or<T>(
        &mut self,
        prompt: &str,
        wrong: &str,
        parse: impl Fn(&str) -> Option<T>,
    ) -> Result<T, Stop> {
        for _ in 0..TRIES {
            let typed = self.line(prompt)?;
            if let Some(v) = parse(&typed) {
                return Ok(v);
            }
            self.term.say(wrong);
        }
        Err(Stop::say("Too many invalid attempts. Aborting."))
    }

    fn text(&mut self, prompt: &str) -> Result<String, Stop> {
        self.valid(prompt, |t| Some(t.to_owned()))
    }

    /// A positive number.
    fn amount(&mut self, prompt: &str) -> Result<f64, Stop> {
        // Python's float(): `1_000` and `inf` too; the server refuses what it cannot keep.
        self.valid(prompt, |t| dhan_pytext::py_float(t).filter(|x| *x > 0.0))
    }

    /// A `YYYY-MM-DD` date.
    fn date(&mut self, prompt: &str) -> Result<String, Stop> {
        self.valid(prompt, |t| {
            dhan_pytext::strptime(t, "%Y-%m-%d")
                .ok()
                .map(|d| format!("{:04}-{:02}-{:02}", d.year, d.month, d.day))
        })
    }

    fn deposit(&mut self, example: &str, money: &str) -> Result<(Deposit, f64), Stop> {
        let name = self.text(&format!("Name (e.g. {example}): "))?;
        let bank = self.text("Bank: ")?;
        let amount = self.amount(money)?;
        let rate = self.amount("Interest rate (%): ")?;
        let start = self.date("Start date (YYYY-MM-DD): ")?;
        let maturity = self.date("Maturity date (YYYY-MM-DD): ")?;
        let compounding = self.valid(
            "Compounding [MONTHLY/QUARTERLY/HALF_YEARLY/YEARLY] (default QUARTERLY): ",
            |t| match t.to_uppercase().as_str() {
                "" | "QUARTERLY" => Some(Compounding::Quarterly),
                "MONTHLY" => Some(Compounding::Monthly),
                "HALF_YEARLY" => Some(Compounding::HalfYearly),
                "YEARLY" => Some(Compounding::Yearly),
                _ => None,
            },
        )?;
        let terms = Deposit {
            name,
            bank,
            rate,
            start,
            maturity,
            compounding,
        };
        Ok((terms, amount))
    }

    /// The members to add to: one made now when there are none.
    fn members_to_use(&mut self) -> Result<Vec<Member>, Stop> {
        let members = lookup::members(self.api)?;
        match members.as_slice() {
            [] => {
                self.term.say("No members found. Let's create one first.");
                let pan = self.valid_or(
                    "PAN (e.g. ABCDE1234F): ",
                    "  Invalid PAN. Expected format: 5 letters + 4 digits + 1 letter (e.g. ABCDE1234F)",
                    |t| lookup::pan(t).ok(),
                )?;
                let name = self.line("Name: ")?;
                if name.is_empty() {
                    return Err(Stop::say("PAN and name are required."));
                }
                let m = lookup::add_member(self.api, &pan, &name)?;
                self.term
                    .say(&format!("  → created member: {} (PAN: {})", m.name, m.pan));
                Ok(vec![m])
            }
            [m] => {
                self.term
                    .say(&format!("Using: {} (PAN: {})", m.name, m.pan));
                Ok(members)
            }
            _ => {
                self.term.say("Multiple members found:");
                for (i, m) in members.iter().enumerate() {
                    self.term
                        .say(&format!("  {}. {} (PAN: {})", i + 1, m.name, m.pan));
                }
                Ok(members)
            }
        }
    }

    /// The member a file or entry is for: the only one, or the one picked.
    fn whose(&mut self, label: &str) -> Result<i64, Stop> {
        if let [m] = self.members.as_slice() {
            return Ok(m.id);
        }
        self.term.say("");
        self.term
            .say(&format!("Which member does this {label} belong to?"));
        let listed: Vec<String> = self
            .members
            .iter()
            .enumerate()
            .map(|(i, m)| format!("  {}. {} (PAN: {})", i + 1, m.name, m.pan))
            .collect();
        for line in &listed {
            self.term.say(line);
        }
        let n = self.members.len();
        loop {
            let typed = self.line(&format!("Enter number [1-{n}]: "))?;
            if let Some(m) = typed
                .parse::<usize>()
                .ok()
                .and_then(|i| i.checked_sub(1))
                .and_then(|i| self.members.get(i))
            {
                return Ok(m.id);
            }
            self.term
                .say(&format!("  Please enter a number between 1 and {n}."));
        }
    }

    /// A path to a file that is there, asked until one is.
    fn path(&mut self, prompt: &str) -> Result<PathBuf, Stop> {
        loop {
            let typed = self.line(prompt)?;
            let path = expand_home(&typed);
            if path.is_file() {
                return Ok(path);
            }
            self.term.say(&format!(
                "  File not found: {}. Please try again.",
                path.display()
            ));
        }
    }

    /// Files of one kind, one after another; a failed import is said and the wizard goes on.
    fn files(
        &mut self,
        label: &str,
        import: impl Fn(&mut Self, i64, PathBuf) -> Result<(), Stop>,
    ) -> Result<(), Stop> {
        if !self.yes(&format!("\nDo you have {label} investments? [y/n]: "))? {
            return Ok(());
        }
        loop {
            let member = self.whose(label)?;
            let path = self.path(&format!("Enter file path for {label}: "))?;
            if let Err(e) = import(self, member, path) {
                self.term.say(&format!("  Import failed: {e}"));
            }
            if !self.yes(&format!("Import another file for {label}? [y/N]: "))? {
                return Ok(());
            }
        }
    }

    fn fidelity(&mut self) -> Result<(), Stop> {
        if !self.yes("\nDo you have US Stocks — Fidelity lots CSVs (open + closed)? [y/n]: ")? {
            return Ok(());
        }
        loop {
            let member = self.whose("Fidelity lots")?;
            let open = self.path("Enter open lots file path: ")?;
            let closed = self.path("Enter closed lots file path: ")?;
            let ticker = Some(
                self.line("Ticker for these lots (e.g. AMZN): ")?
                    .to_uppercase(),
            )
            .filter(|t| !t.is_empty());
            if let Err(e) = imports::fidelity(
                self.api, self.term, member, &open, &closed, ticker, None, false,
            ) {
                self.term.say(&format!("  Import failed: {e}"));
            }
            if !self.yes("Import another Fidelity lots pair? [y/N]: ")? {
                return Ok(());
            }
        }
    }

    /// Holdings of one kind typed in, one after another.
    fn typed(
        &mut self,
        label: &str,
        add: impl Fn(&mut Self, i64) -> Result<(), Stop>,
    ) -> Result<(), Stop> {
        if !self.yes(&format!("\nDo you have {label} investments? [y/n]: "))? {
            return Ok(());
        }
        loop {
            let member = self.whose(label)?;
            match add(self, member) {
                // The end of input ends the wizard; anything else, even too many wrong
                // answers, is said and the wizard goes on, as in Python.
                Err(e) if self.ended => return Err(e),
                Err(e) => self.term.say(&format!("  Add failed: {e}")),
                Ok(()) => {}
            }
            if !self.yes(&format!("Add another {label}? [y/N]: "))? {
                return Ok(());
            }
        }
    }
}

/// `~/file` as the shell would read it.
fn expand_home(typed: &str) -> PathBuf {
    // The home folder as the system has it: HOME, or the user's profile on Windows.
    match (typed.strip_prefix("~/"), std::env::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(typed),
    }
}
