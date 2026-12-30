//! The summary email, sent after each statement check (scheduled or Check now) to the
//! default member's own address. What it says is ported from `app/services/inbox/summary.py`.
//!
//! It holds amounts, by the user's choice, but never a PAN, an account or folio number, or a
//! file name: those can sit in asset names, file names and reasons, so FDs are named by bank
//! and member, files by kind and member, and reasons are masked.

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};

use dhan_domain::{AssetType, Paise, py_sum};
use dhan_ports::{AssetFilter, Clock, MailSender, Notifier, SnapshotTotal, Store};
use dhan_pytext::{py_regex, py_sub_words, round_to_int};
use jiff::civil::Date;
use jiff::{Span, ToSpan};
use regex::Regex;

use super::check::{CheckResponse, CheckedFile, SummaryEmail, late_statements};
use super::summary_view::{GoalBar, LoanLine, Report, TypeRow, as_html, as_text};
use crate::error::{ServiceError, ServiceResult};
use crate::records::{self, LoanRow, RecordsService};
use crate::returns::ReturnsService;

/// FDs maturing within this many days are listed.
pub const MATURING_WITHIN: i64 = 45;
const MONTH_AGO: i64 = 30;

fn type_label(asset_type: &str) -> &str {
    match asset_type {
        "MF" => "Mutual Funds",
        "STOCK_IN" => "Indian Stocks",
        "STOCK_US" => "US Stocks",
        "RSU" => "RSUs",
        "FD" => "Fixed Deposits",
        "RD" => "Recurring Deposits",
        "PPF" => "PPF",
        "EPF" => "EPF",
        "NPS" => "NPS",
        "GOLD" | "SGB" => "Gold",
        "REAL_ESTATE" => "Real Estate",
        other => other,
    }
}

fn kind_label(kind: Option<&str>) -> &'static str {
    match kind.unwrap_or("") {
        "cas" => "CAMS statement",
        "cdsl" => "CDSL eCAS",
        "mfcentral" => "MF Central CAS",
        "mfu" => "MFU statement",
        "nps" => "NPS statement",
        "epf" => "EPF passbook",
        "ppf" => "PPF statement",
        "zerodha" => "Zerodha trades",
        "contract_note" => "Contract note",
        "ibkr" => "IBKR trades",
        "fidelity_open" => "Fidelity open lots",
        "fidelity_closed" => "Fidelity closed lots",
        "hdfc_fd" => "HDFC FD advice",
        "icici_fd" => "ICICI FD advice",
        "sbi_fd" => "SBI FD advice",
        "paasa" => "Paasa weekly snapshot",
        "paasa_order" => "Paasa order",
        _ => "An unrecognised file",
    }
}

static PAN: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\b[A-Z]{5}\d{4}[A-Z]\b"));
/// Account, folio and masked numbers: five characters or more.
static NUMBER: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\b[\dX]*\d[\dX]{4,}\b"));

/// A PAN in any case, also inside a word or a file name (`CAS_ABCDE1234F_2026.pdf`), and with
/// spaces, slashes or hyphens between its parts.
static ANY_PAN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i:[A-Z]{5}[0-9]{4}[A-Z])|\b[A-Z]{5}[ /-][0-9]{4}[ /-][A-Z]\b").expect("pattern")
});
/// A file's name: it can hold a PAN, an account number or a name.
static FILE_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[^\s;:,()]+\.(?:pdf|csv|xlsx?|zip|txt|json|html?)\b").expect("pattern")
});
/// An email address or a UPI ID.
static ADDRESS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\w.+-]+@[\w-]+(?:\.[\w-]+)*").expect("pattern"));
/// A number after the word that names it: `Account 1234`, `A/c: 0012-3456`, `Folio 123/45`.
static NAMED_NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(a/c|acct|account|folio|card|ending(?: in)?|no\.)(\s*[:#]?\s*)[0-9X*][0-9X*/ -]*[0-9X*]",
    )
    .expect("pattern")
});
/// Numbers masked by the bank (`XXXXXX7777`, `****5678`, `XX-1234`, `XXXX XXXX 1234`),
/// numbers after a few letters (`SB12345678`), and numbers in groups (`1234 56XX XXXX 7890`).
static MORE_NUMBERS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?:(?:\bX+|\*+)[\s-]?)+[0-9X*]*[0-9]{2,}|(?i:\b[A-Z]{1,6}[0-9]{5,})|\b[0-9X*]{4}(?:[ -][0-9X*]{2,4})+\b|…/[0-9]+",
    )
    .expect("pattern")
});
/// Years and days, not numbers to hide: `2025-26`, `2025-2026`, `2026-03-31`.
static YEARS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\A(?:19|20)[0-9]{2}-(?:(?:19|20)[0-9]{2}|[0-9]{2}|(?:0[1-9]|1[0-2])-(?:0[1-9]|[12][0-9]|3[01]))\z",
    )
    .expect("pattern")
});

/// Text for the email with its PANs, file names, addresses and account, card or folio numbers
/// taken out. Python's mask let some through (owner's decision, migration log item 18).
pub fn safe(text: &str) -> String {
    let text = FILE_NAME.replace_all(text, "a file");
    let text = ADDRESS.replace_all(&text, "…");
    let text = NAMED_NUMBER.replace_all(&text, "$1$2…");
    let text = ANY_PAN.replace_all(&text, "the PAN");
    let text = py_sub_words(&NUMBER, &py_sub_words(&PAN, &text, "the PAN"), "…");
    MORE_NUMBERS
        .replace_all(&text, |c: &regex::Captures<'_>| {
            let found = &c[0];
            if YEARS.is_match(found) {
                found.to_owned()
            } else {
                "…".to_owned()
            }
        })
        .into_owned()
}

/// Indian grouping, whole rupees: `₹12,34,567`.
pub fn inr(amount: f64) -> String {
    let whole = round_to_int(amount.abs()).unwrap_or_else(|_| "0".into());
    let digits = if whole.len() > 3 {
        let (head, tail) = whole.split_at(whole.len() - 3);
        let mut groups: Vec<&str> = Vec::new();
        let mut end = head.len();
        while end > 0 {
            let start = end.saturating_sub(2);
            groups.push(&head[start..end]);
            end = start;
        }
        groups.reverse();
        groups.push(tail);
        groups.join(",")
    } else {
        whole.clone()
    };
    let sign = if amount < 0.0 && whole != "0" {
        "−"
    } else {
        ""
    };
    format!("{sign}₹{digits}")
}

const LAKH: f64 = 100_000.0;
const CRORE: f64 = 10_000_000.0;

/// `₹12.3 L`, `₹1.23 Cr`: as `formatINRShort` in the web app.
pub fn inr_short(amount: f64) -> String {
    let size = amount.abs();
    let sign = if amount.round_ties_even() < 0.0 {
        "−"
    } else {
        ""
    };
    if size >= 9_999_500.0 {
        format!("{sign}₹{:.2} Cr", size / CRORE)
    } else if size >= 99_999.5 {
        format!("{sign}₹{:.1} L", size / LAKH)
    } else {
        inr(amount)
    }
}

/// `05 Nov 2026`.
fn day(d: Date) -> String {
    d.strftime("%d %b %Y").to_string()
}

/// One type's figures, as the Overview page's breakdown gives them.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeFigures {
    pub asset_type: String,
    pub invested: f64,
    pub value: f64,
    pub xirr: Option<f64>,
}

/// The terms of an open FD.
#[derive(Clone, Debug, PartialEq)]
pub struct FdTerms {
    pub member_id: Option<i64>,
    pub bank: String,
    pub principal: Paise,
    pub maturity_date: Date,
    pub maturity_amount: Option<Paise>,
}

/// A monthly statement that has not come since a day.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LateStatement {
    pub member_id: i64,
    pub kind: String,
    pub since: Date,
}

/// Everything the email says, as read from the tracker.
#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    pub today: Date,
    pub names: BTreeMap<i64, String>,
    /// The household's total of each day, oldest first.
    pub snapshots: Vec<SnapshotTotal>,
    pub fds: Vec<FdTerms>,
    pub total: f64,
    pub breakdown: Vec<TypeFigures>,
    pub late: Vec<LateStatement>,
    /// The open loans of the Family page.
    pub loans: Vec<LoanRow>,
    /// Each goal's target and what it holds.
    pub goals: Vec<(f64, f64)>,
}

/// Subject, plain text and HTML. No amount in the subject: it shows on a locked phone.
///
/// # Errors
/// `Unworkable` when an amount is not a number or infinite, where Python's `round` fails.
pub fn compose(facts: &Facts, check: &CheckResponse) -> ServiceResult<(String, String, String)> {
    // The goal bar is drawn unless the targets add up to nothing, as `target <= 0` is false
    // for a target that is not a number.
    let target = py_sum(facts.goals.iter().map(|g| g.0));
    let goals_shown = !matches!(
        target.partial_cmp(&0.0),
        Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
    );
    let amounts = std::iter::once(facts.total)
        .chain(facts.breakdown.iter().flat_map(|b| [b.invested, b.value]))
        .chain(facts.loans.iter().filter_map(|l| l.owed))
        .chain(
            facts
                .goals
                .iter()
                .filter(|_| goals_shown)
                .flat_map(|g| [g.0, g.1]),
        );
    for a in amounts {
        if !a.is_finite() {
            return Err(ServiceError::Unworkable(
                "an amount in the tracker is not a number".into(),
            ));
        }
    }
    let report = report(facts, &check.files);
    Ok((
        format!("Dhanboard: your portfolio for {}", report.month),
        as_text(&report),
        as_html(&report),
    ))
}

/// Python's `f"{x:.2f}"`, `nan` and `inf` included.
fn fixed_2(x: f64) -> String {
    if x.is_nan() {
        "nan".into()
    } else if x.is_infinite() {
        if x > 0.0 { "inf".into() } else { "-inf".into() }
    } else {
        format!("{x:.2}")
    }
}

fn days(n: i64) -> Span {
    n.days()
}

fn report(f: &Facts, files: &[CheckedFile]) -> Report {
    let today = f.today;
    let whose = |member_id: Option<i64>| -> &str {
        member_id
            .and_then(|id| f.names.get(&id))
            .map_or("someone not known", String::as_str)
    };

    let mut sections = vec![(
        "This month's statements".to_owned(),
        statements(files, &whose),
    )];
    let notes: Vec<String> = files
        .iter()
        .filter(|f| matches!(f.status.as_str(), "saved" | "matched"))
        .flat_map(|f| f.reasons.iter().map(|r| safe(r)))
        .collect();
    if !notes.is_empty() {
        sections.push(("Differences to look at".into(), notes));
    }
    if !f.late.is_empty() {
        sections.push((
            "Statements not received".into(),
            f.late
                .iter()
                .map(|m| {
                    format!(
                        "{} for {} has not come since {}",
                        kind_label(Some(&m.kind)),
                        whose(Some(m.member_id)),
                        day(m.since)
                    )
                })
                .collect(),
        ));
    }
    let until = today.saturating_add(days(MATURING_WITHIN));
    let mut maturing: Vec<&FdTerms> = f
        .fds
        .iter()
        .filter(|fd| today <= fd.maturity_date && fd.maturity_date <= until)
        .collect();
    maturing.sort_by_key(|fd| fd.maturity_date);
    if !maturing.is_empty() {
        sections.push((
            format!("FDs maturing in the next {MATURING_WITHIN} days"),
            maturing
                .iter()
                .map(|fd| {
                    let amount = fd
                        .maturity_amount
                        .filter(|a| a.0 != 0)
                        .map_or(String::new(), |a| format!(": {}", inr(rupees(a))));
                    format!(
                        "{} FD of {}, {}, matures on {}{amount}",
                        // Typed by hand: it can hold an account number.
                        safe(&fd.bank),
                        whose(fd.member_id),
                        inr(rupees(fd.principal)),
                        day(fd.maturity_date)
                    )
                })
                .collect(),
        ));
    }
    let month_ago = today.saturating_sub(days(MONTH_AGO));
    let earlier = f.snapshots.iter().rfind(|s| s.date <= month_ago);
    let (change, fell) = change(f.total, earlier);
    // As on the Overview: the holdings less what is owed today on the open loans.
    let owed = py_sum(f.loans.iter().filter_map(|l| l.owed));
    Report {
        date: day(today),
        month: today.strftime("%B %Y").to_string(),
        net_worth: inr(f.total - owed),
        after_loans: after_loans(f.total, owed, &f.loans),
        // The loans' past balances are not kept, so the change is of the holdings alone.
        change: change.map(|c| {
            if owed > 0.0 {
                format!("holdings {c}")
            } else {
                c
            }
        }),
        fell,
        goals: goal_bar(&f.goals),
        types: type_rows(&f.breakdown),
        loans: loan_lines(&f.loans, &whose),
        sections,
    }
}

#[allow(clippy::cast_precision_loss)]
fn rupees(p: Paise) -> f64 {
    p.0 as f64 / 100.0
}

/// How net worth comes from the holdings and the loans, in the Overview's words.
fn after_loans(total: f64, owed: f64, loans: &[LoanRow]) -> Vec<String> {
    let mut said = Vec::new();
    if owed > 0.0 {
        said.push(format!(
            "{} in holdings, less {} owed on loans.",
            inr(total),
            inr(owed)
        ));
    }
    match loans.iter().filter(|l| l.owed.is_none()).count() {
        0 => {}
        1 => said.push("1 loan has no balance yet, so it is not taken off.".into()),
        n => said.push(format!(
            "{n} loans have no balance yet, so they are not taken off."
        )),
    }
    said
}

/// The types, the largest first.
fn type_rows(breakdown: &[TypeFigures]) -> Vec<TypeRow> {
    let mut breakdown: Vec<&TypeFigures> = breakdown.iter().collect();
    breakdown.sort_by(|a, b| {
        b.value
            .partial_cmp(&a.value)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    breakdown
        .iter()
        .map(|row| TypeRow {
            label: type_label(&row.asset_type).to_owned(),
            invested: inr(row.invested),
            value: inr(row.value),
            xirr: row
                .xirr
                .map_or_else(|| "—".to_owned(), |x| format!("{}%", fixed_2(x * 100.0))),
        })
        .collect()
}

fn loan_lines<'a>(loans: &[LoanRow], whose: &impl Fn(Option<i64>) -> &'a str) -> Vec<LoanLine> {
    loans
        .iter()
        .map(|l| LoanLine {
            // Typed by hand: it can hold an account number.
            label: safe(&l.label),
            owner: l.member_id.map(|id| whose(Some(id)).to_owned()),
            owed: l.owed.map_or_else(|| "Not known".into(), inr),
            ends: l
                .paid_off
                .map_or_else(|| "—".into(), |d| d.strftime("%b %Y").to_string()),
        })
        .collect()
}

/// Files of one kind, member and outcome.
type Group<'f> = (
    (Option<&'f str>, Option<i64>, &'f str),
    Vec<&'f CheckedFile>,
);

/// One line per kind, member and outcome, then one per file that waits.
fn statements<'a>(files: &[CheckedFile], whose: &impl Fn(Option<i64>) -> &'a str) -> Vec<String> {
    let files: Vec<&CheckedFile> = files
        .iter()
        .filter(|f| matches!(f.status.as_str(), "saved" | "matched" | "waiting"))
        .collect();
    let mut lines = Vec::new();
    if files.is_empty() {
        lines.push("Nothing new arrived.".to_owned());
    }
    // By kind, member and outcome, in the order first seen.
    let mut groups: Vec<Group<'_>> = Vec::new();
    for f in files.iter().filter(|f| f.status != "waiting") {
        let key = (f.kind.as_deref(), f.member_id, f.status.as_str());
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, same)) => same.push(f),
            None => groups.push((key, vec![f])),
        }
    }
    for ((kind, member_id, status), same) in groups {
        let count = if same.len() > 1 {
            format!("{} files, ", same.len())
        } else {
            String::new()
        };
        let said = if status == "matched" {
            "already in the tracker".to_owned()
        } else {
            let added: i64 = same.iter().map(|f| f.added).sum();
            let mut said = if added == 0 {
                "corrected".to_owned()
            } else {
                format!("{added} added")
            };
            if added != 0 && same.iter().any(|f| f.added == 0) {
                said.push_str(", the rest corrected");
            }
            said
        };
        lines.push(format!(
            "{} for {}: {count}{said}",
            kind_label(kind),
            whose(member_id)
        ));
    }
    for f in files.iter().filter(|f| f.status == "waiting") {
        lines.push(format!(
            "{} for {} is waiting for you: {}",
            kind_label(f.kind.as_deref()),
            whose(f.member_id),
            safe(&f.reasons.join("; "))
        ));
    }
    lines
}

/// What all goals hold together against their targets together, as on the Overview page.
fn goal_bar(goals: &[(f64, f64)]) -> Option<GoalBar> {
    let target = py_sum(goals.iter().map(|g| g.0));
    let current = py_sum(goals.iter().map(|g| g.1));
    if target <= 0.0 {
        return None;
    }
    Some(GoalBar {
        pct: (current / target * 100.0).clamp(0.0, 100.0),
        held: format!("{} of {}", inr_short(current), inr_short(target)),
        left: if current >= target {
            "Targets reached".into()
        } else {
            format!("{} to go", inr_short(target - current))
        },
    })
}

/// The change since the earlier total in words, and whether it is a fall.
#[allow(clippy::cast_precision_loss)]
fn change(total: f64, earlier: Option<&SnapshotTotal>) -> (Option<String>, bool) {
    let Some(earlier) = earlier.filter(|e| e.total_value.0 != 0) else {
        return (None, false);
    };
    let before = earlier.total_value.0 as f64 / 100.0;
    let change = total - before;
    let word = if change >= 0.0 { "up" } else { "down" };
    (
        Some(format!(
            "{word} {} ({:.1}%) since {}",
            inr(change.abs()),
            change.abs() / before * 100.0,
            day(earlier.date)
        )),
        change < 0.0,
    )
}

/// Reads what the email says from the tracker, and sends it.
pub struct SummaryService<S> {
    store: Arc<S>,
    clock: Arc<dyn Clock>,
    sender: Arc<dyn MailSender>,
}

impl<S> std::fmt::Debug for SummaryService<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SummaryService").finish_non_exhaustive()
    }
}

impl<S: Store> SummaryService<S> {
    pub fn new(
        store: Arc<S>,
        clock: Arc<dyn Clock>,
        sender: Arc<dyn MailSender>,
    ) -> SummaryService<S> {
        SummaryService {
            store,
            clock,
            sender,
        }
    }

    /// Everything the email says, as the tracker has it now.
    ///
    /// # Errors
    /// When the store cannot be read.
    pub fn facts(&self) -> ServiceResult<Facts> {
        let now = self.clock.now();
        let today = self.clock.today();
        let tz = jiff::tz::TimeZone::system();
        let returns = ReturnsService::new(Arc::clone(&self.store), Arc::clone(&self.clock));
        let total = returns.overview(None, None)?.total_current_value;
        let breakdown = returns
            .breakdown(None)?
            .into_iter()
            .map(|r| TypeFigures {
                asset_type: r.asset_type.as_str().to_owned(),
                invested: r.total_invested,
                value: r.total_current_value,
                xirr: r.xirr,
            })
            .collect();
        let goals = RecordsService::new(Arc::clone(&self.store), Arc::clone(&self.clock))
            .goals()?
            .into_iter()
            .map(|g| (g.target_amount_inr, g.current_value_inr))
            .collect();
        let late = late_statements(&*self.store, now)?
            .into_iter()
            .map(|m| LateStatement {
                member_id: m.member_id,
                kind: m.kind,
                since: m.last_received.to_zoned_datetime(tz.clone()).date(),
            })
            .collect();
        let (names, snapshots, fds, loans) = self.store.read(|r| -> ServiceResult<_> {
            let names = r
                .members()?
                .into_iter()
                .map(|m| (m.row.id, m.row.name))
                .collect();
            let snapshots =
                r.snapshot_totals(None, Some(today.saturating_sub(days(MONTH_AGO))), None)?;
            let mut fds = Vec::new();
            let open_fds = r.assets(&AssetFilter {
                asset_type: Some(AssetType::Fd),
                active: Some(true),
                ..AssetFilter::default()
            })?;
            for a in open_fds {
                if let Some(d) = r.deposit(a.row.id)? {
                    fds.push(FdTerms {
                        member_id: a.row.member_id,
                        bank: d.row.bank,
                        principal: d.row.principal,
                        maturity_date: d.row.maturity_date,
                        maturity_amount: d.row.maturity_amount,
                    });
                }
            }
            Ok((names, snapshots, fds, records::loans(r, today)?))
        })?;
        Ok(Facts {
            today,
            names,
            snapshots,
            fds,
            total,
            breakdown,
            late,
            loans,
            goals,
        })
    }

    /// Where the email goes: the default member's first address. Members added in the app are
    /// never the default, so with none it is the first member who has an address.
    ///
    /// # Errors
    /// When the store cannot be read.
    pub fn recipient(&self) -> ServiceResult<Option<String>> {
        self.store.read(|r| -> ServiceResult<_> {
            let mut addresses = r.addresses()?;
            let to = match r.default_member()? {
                Some(default) => addresses.remove(&default.row.id),
                None => addresses.into_values().find(|a| !a.is_empty()),
            };
            Ok(to.and_then(|a| a.into_iter().next()))
        })
    }

    /// Sends the email for a check, and says to whom; `None` when there is no one to send it to.
    ///
    /// # Errors
    /// When the store cannot be read, or the email cannot go.
    pub fn send(&self, check: &CheckResponse) -> ServiceResult<Option<String>> {
        let Some(to) = self.recipient()? else {
            return Ok(None);
        };
        let (subject, text, html) = compose(&self.facts()?, check)?;
        self.sender.send(&to, &subject, &text, &html)?;
        Ok(Some(to))
    }

    /// Sends the email after a check, telling the user when it cannot go: an email that
    /// cannot go does not undo the check.
    pub fn report(&self, check: &CheckResponse, notifier: &dyn Notifier) -> SummaryEmail {
        match self.send(check) {
            Ok(Some(to)) => SummaryEmail::SentTo(to),
            Ok(None) => SummaryEmail::NoAddress,
            Err(e) => {
                let why = match e {
                    ServiceError::MailboxUnavailable(why) => why,
                    other => other.to_string(),
                };
                notifier.notify(
                    "Dhanboard",
                    &format!("The summary email could not be sent: {why}"),
                );
                SummaryEmail::NotSent(why)
            }
        }
    }
}
