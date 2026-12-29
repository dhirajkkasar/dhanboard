//! Schedule AL figures from the Family page: homes, vehicles, loans and life insurance.
//! Cards hold free text, so amounts and dates are read as people write them; what a card
//! lacks becomes a note and nothing is guessed. Ported from `itr/family_assets.py`.

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::sync::LazyLock;

use dhan_domain::{py_max, py_min};
use dhan_pytext as pytext;
use indexmap::IndexMap;
use jiff::civil::Date;
use regex::Regex;
use serde_json::Value;

use crate::al::{PropertyFound, truthy};
use crate::rounding::{AMOUNT_LIMIT, round_half_even};
use crate::text::{py_float, py_g, py_str, thousands};

/// One card of the Family page.
#[derive(Clone, PartialEq)]
pub struct FamilyCard {
    pub category: String,
    pub label: String,
    pub fields: IndexMap<String, Value>,
}

impl FamilyCard {
    /// A field's text, whatever the case of its name: the first field so named with a value.
    pub fn get(&self, name: &str) -> String {
        let wanted = pytext::lower(name);
        self.fields
            .iter()
            .find(|(k, v)| pytext::lower(pytext::strip(k)) == wanted && truthy(v))
            .map_or_else(String::new, |(_, v)| pytext::strip(&py_str(v)).to_owned())
    }
}

/// What the cards give Schedule AL.
#[derive(Clone, Default, PartialEq)]
pub struct FamilyAssets {
    pub amounts: IndexMap<String, i64>,
    pub immovable: Vec<PropertyFound>,
    /// Where each figure comes from.
    pub sources: IndexMap<String, Vec<String>>,
    /// What a card lacks.
    pub notes: Vec<String>,
}

impl FamilyAssets {
    /// Adds a card's figure, or a note where the card's figures give one no return can hold
    /// (Python would fail or file it as typed).
    fn add(&mut self, label: &str, name: &str, value: f64, source: String) {
        if !(value.is_finite() && value.abs() <= AMOUNT_LIMIT) {
            self.notes.push(format!(
                "{label}: the figures on your Family page give more than a return can hold; check them there"
            ));
            return;
        }
        let before = self.amounts.get(name).copied().unwrap_or(0);
        self.amounts
            .insert(name.into(), before.saturating_add(round_half_even(value)));
        self.sources.entry(name.into()).or_default().push(source);
    }

    fn source(&mut self, name: &str, text: String) {
        self.sources.entry(name.into()).or_default().push(text);
    }
}

static AMOUNT: LazyLock<Regex> = LazyLock::new(|| {
    let d = pytext::digit_class();
    Regex::new(&format!(
        r"({d}(?:{d}|,)*(?:\.{d}+)?)[\s\x1c-\x1f]*([a-z]*)"
    ))
    .expect("fixed pattern")
});

fn unit(word: &str) -> f64 {
    match word {
        "cr" | "crore" | "crores" => 1e7,
        "l" | "lac" | "lacs" | "lakh" | "lakhs" => 1e5,
        _ => 1.0,
    }
}

/// `₹25,00,000`, `1 cr` or `7 lakh` in rupees.
pub fn amount(text: &str) -> Option<f64> {
    let lower = pytext::lower(text);
    let m = AMOUNT.captures(&lower)?;
    // Beyond a lakh crore, or past what a float holds, is a typing slip, not an amount: the
    // card then gets a note.
    Some(py_float(&m[1].replace(',', ""))? * unit(&m[2])).filter(|v| v.abs() <= AMOUNT_LIMIT)
}

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

static DAY_FORMATS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    let digit = pytext::digit_class();
    let d = format!(r"(3[0-1]|[1-2]{digit}|0[1-9]|[1-9]| [1-9])");
    let m = r"(1[0-2]|0[1-9]|[1-9])";
    let y = format!(r"({digit}{{4}})");
    let sp = r"[\s\x1c-\x1f]+";
    let short = "(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)";
    let long =
        "(september|february|november|december|january|october|august|march|april|june|july|may)";
    [
        format!(r"(?i)\A{d}/{m}/{y}\z"),
        format!(r"(?i)\A{d}-{m}-{y}\z"),
        format!(r"(?i)\A{y}-{m}-{d}\z"),
        format!(r"(?i)\A{d}{sp}{short}{sp}{y}\z"),
        format!(r"(?i)\A{d}{sp}{long}{sp}{y}\z"),
    ]
    .iter()
    .map(|p| Regex::new(p).expect("fixed pattern"))
    .collect()
});

/// A date as people write it: Python's `strptime` with `%d/%m/%Y`, `%d-%m-%Y`, `%Y-%m-%d`,
/// `%d %b %Y` or `%d %B %Y`, in that order.
fn day(text: &str) -> Option<Date> {
    let text = pytext::strip(text);
    let number = |s: &str| pytext::py_int(s).and_then(|n| i16::try_from(n).ok());
    for (i, format) in DAY_FORMATS.iter().enumerate() {
        let Some(c) = format.captures(text) else {
            continue;
        };
        let (d, m, y) = match i {
            0 | 1 => (number(&c[1]), number(&c[2]), number(&c[3])),
            2 => (number(&c[3]), number(&c[2]), number(&c[1])),
            _ => {
                let name = pytext::lower(&c[2]);
                let month = MONTHS.iter().position(|full| {
                    if i == 3 {
                        full.starts_with(&name)
                    } else {
                        *full == name
                    }
                });
                (
                    number(&c[1]),
                    month.and_then(|p| i16::try_from(p + 1).ok()),
                    number(&c[3]),
                )
            }
        };
        let found = match (d, m, y) {
            (Some(d), Some(m), Some(y)) => {
                Date::new(y, i8::try_from(m).ok()?, i8::try_from(d).ok()?).ok()
            }
            _ => None,
        };
        if let Some(found) = found.filter(|f| f.year() >= 1) {
            return Some(found);
        }
    }
    None
}

/// A loan's balance on `on`, from the one known `as_of`: an EMI is paid each month.
pub fn owed_on(mut balance: f64, as_of: Date, rate_pct: f64, emi: f64, on: Date) -> f64 {
    let growth = 1.0 + rate_pct / 1200.0;
    let months = (i32::from(as_of.year()) - i32::from(on.year())) * 12 + i32::from(as_of.month())
        - i32::from(on.month());
    for _ in 0..months.unsigned_abs() {
        balance = if months > 0 {
            (balance + emi) / growth
        } else {
            py_max(0.0, balance * growth - emi)
        };
    }
    balance
}

/// `strftime("%d/%m/%Y")` as glibc writes it: the year without leading zeros.
fn long(d: Date) -> String {
    format!("{:02}/{:02}/{}", d.day(), d.month(), d.year())
}

/// One member's cards as Schedule AL wants them on `end`. `tracked` is the tracker's real
/// estate.
pub fn family_assets(cards: &[FamilyCard], end: Date, tracked: &[PropertyFound]) -> FamilyAssets {
    let mut out = FamilyAssets::default();
    let mut tracked = Tracked::new(tracked);
    let loans: Vec<&FamilyCard> = cards.iter().filter(|c| c.category == "LOAN").collect();
    if !loans.is_empty() && !loans.iter().any(|c| owed(c, end)) {
        out.amounts.insert("liabilities".into(), 0);
    }
    for card in cards {
        match card.category.as_str() {
            "PROPERTY" => property(&mut out, card, end, &mut tracked),
            "VEHICLE" => {
                if !after(card, "Bought On", end) {
                    at_cost(&mut out, card);
                }
            }
            "LOAN" => loan(&mut out, card, end),
            "INSURANCE" => insurance(&mut out, card, end),
            _ => {}
        }
    }
    for p in tracked.rest() {
        out.source("immovable", format!("{}: from the tracker", p.description));
        out.immovable.push(p);
    }
    out
}

/// The tracker's homes, each taken at most once by a Family card with the same first word
/// in its name (case aside): the first such home in the tracker's order. Looking one up
/// costs the same however many there are.
struct Tracked {
    homes: Vec<Option<PropertyFound>>,
    by_word: HashMap<String, VecDeque<usize>>,
}

impl Tracked {
    fn new(homes: &[PropertyFound]) -> Tracked {
        let mut by_word: HashMap<String, VecDeque<usize>> = HashMap::new();
        for (i, home) in homes.iter().enumerate() {
            if let Some(word) = pytext::split(&pytext::lower(&home.description)).next() {
                by_word.entry(word.to_owned()).or_default().push_back(i);
            }
        }
        Tracked {
            homes: homes.iter().cloned().map(Some).collect(),
            by_word,
        }
    }

    fn take(&mut self, first_word: &str) -> Option<PropertyFound> {
        let at = self.by_word.get_mut(first_word)?.pop_front()?;
        self.homes.get_mut(at)?.take()
    }

    fn rest(self) -> impl Iterator<Item = PropertyFound> {
        self.homes.into_iter().flatten()
    }
}

fn after(card: &FamilyCard, name: &str, end: Date) -> bool {
    day(&card.get(name)).is_some_and(|d| d > end)
}

/// Python's `re.search(r"[/&,;]|\band\b", owners, re.I)`, with Python's word characters.
fn several_owners(owners: &str) -> bool {
    owners.contains(['/', '&', ',', ';'])
        || pytext::Folded::new(owners).has_word(&pytext::fold_word("and"))
}

fn property(out: &mut FamilyAssets, card: &FamilyCard, end: Date, tracked: &mut Tracked) {
    // Python raises for a card with no label; such a card matches no tracked home here.
    let first = pytext::split(&card.label).next().map(pytext::lower);
    let same = first.and_then(|first| tracked.take(&first));
    if after(card, "Date Acquired", end) {
        return;
    }
    let cost = amount(&card.get("Cost"))
        .filter(|c| *c != 0.0)
        .or_else(|| same.as_ref().map(|s| s.amount));
    let Some(cost) = cost.filter(|c| *c != 0.0) else {
        out.notes.push(format!(
            "{} is on your Family page without a cost: add \"Cost\" there, or its details here",
            card.label
        ));
        return;
    };
    let share = amount(&card.get("Share"));
    let owners = Some(card.get("Owners"))
        .filter(|o| !o.is_empty())
        .unwrap_or_else(|| card.get("Owner"));
    if share.is_none() && several_owners(&owners) {
        out.notes.push(format!(
            "{} has more than one owner: add your \"Share\" of the cost (for example 50%) on the Family page",
            card.label
        ));
        return;
    }
    let share = share.map_or(100.0, |s| py_min(s, 100.0));
    let mut home = address(&card.get("Address"));
    home.description.clone_from(&card.label);
    #[allow(clippy::cast_precision_loss)] // whole rupees within ±1e15
    {
        home.amount = round_half_even(cost * share / 100.0) as f64;
    }
    out.immovable.push(home);
    out.source(
        "immovable",
        format!("{}: {}% of Rs {}", card.label, py_g(share), thousands(cost)),
    );
}

/// The form's cells, from an address written as house, area, city and PIN code.
fn address(text: &str) -> PropertyFound {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let digit = |c: char| pytext::decimal(c).is_some();
    let space = pytext::is_space;
    // Python searches `\b(\d{3})\s?(\d{3})\b\.?$`; the match ends at the end of the text, so
    // it starts within its last eight characters.
    let mut pin: Option<(usize, String)> = None;
    for start in chars.len().saturating_sub(8)..chars.len() {
        let rest: Vec<char> = chars[start..].iter().map(|c| c.1).collect();
        let mut at = 0;
        let three = |at: usize| rest.get(at..at + 3).filter(|s| s.iter().all(|c| digit(*c)));
        let Some(first) = three(at) else { continue };
        at += 3;
        if rest.get(at).is_some_and(|c| space(*c)) && three(at + 1).is_some() {
            at += 1;
        }
        let Some(second) = three(at) else { continue };
        at += 3;
        let boundary_after = !rest.get(at).is_some_and(|c| pytext::is_word(*c));
        if rest.get(at) == Some(&'.') {
            at += 1;
        }
        let boundary_before = start == 0 || !pytext::is_word(chars[start - 1].1);
        if at == rest.len() && boundary_before && boundary_after {
            pin = Some((chars[start].0, first.iter().chain(second).collect()));
            break;
        }
    }
    let before = pin.as_ref().map_or(text, |(at, _)| &text[..*at]);
    let parts: Vec<&str> = before
        .split(',')
        .map(|p| p.trim_matches([' ', '-']))
        .filter(|p| !p.is_empty())
        .collect();
    match pin {
        Some((_, digits)) if parts.len() >= 3 => PropertyFound {
            line1: Some(parts[0].into()),
            area: Some(parts[1..parts.len() - 1].join(", ")),
            city: Some(parts[parts.len() - 1].into()),
            pin: pytext::py_int(&digits).and_then(|p| i64::try_from(p).ok()),
            ..PropertyFound::default()
        },
        _ => PropertyFound::default(),
    }
}

fn at_cost(out: &mut FamilyAssets, card: &FamilyCard) {
    match amount(&card.get("Cost")).filter(|c| *c != 0.0) {
        Some(cost) => out.add(
            &card.label,
            "vehicles",
            cost,
            format!("{}: Rs {}", card.label, thousands(cost)),
        ),
        None => out.notes.push(format!(
            "{} is on your Family page without a cost: add \"Cost\" there if it is yours",
            card.label
        )),
    }
}

fn owed(card: &FamilyCard, end: Date) -> bool {
    !["closed", "paid", "repaid"].contains(&pytext::lower(&card.get("Status")).as_str())
        && !after(card, "Started On", end)
}

fn loan(out: &mut FamilyAssets, card: &FamilyCard, end: Date) {
    if !owed(card, end) {
        return;
    }
    let (Some(mut balance), Some(as_of)) = (
        amount(&card.get("Balance Owed")),
        day(&card.get("Balance As Of")),
    ) else {
        out.notes.push(format!(
            "{} is open: add \"Balance Owed\" and \"Balance As Of\" on the Family page",
            card.label
        ));
        return;
    };
    let mut source = format!(
        "{}: Rs {} on {}",
        card.label,
        thousands(balance),
        long(as_of)
    );
    if (as_of.year(), as_of.month()) != (end.year(), end.month()) {
        let (Some(rate), Some(emi)) =
            (amount(&card.get("Interest Rate")), amount(&card.get("EMI")))
        else {
            out.notes.push(format!(
                "{}: add \"Interest Rate\" and \"EMI\" to work out what was owed on {}",
                card.label,
                long(end)
            ));
            return;
        };
        balance = owed_on(balance, as_of, rate, emi, end);
        if let Some(borrowed) = amount(&card.get("Amount")).filter(|b| *b != 0.0) {
            balance = py_min(balance, borrowed);
        }
        let _ = write!(
            source,
            ", worked out for {} at {}% with an EMI of Rs {}",
            long(end),
            py_g(rate),
            thousands(emi)
        );
    }
    out.add(&card.label, "liabilities", balance, source);
}

fn insurance(out: &mut FamilyAssets, card: &FamilyCard, end: Date) {
    let kind = pytext::lower(&format!("{} {}", card.label, card.get("Type")));
    if !kind.contains("life") && !pytext::lower(&card.label).contains("term") {
        return;
    }
    let (premium, start) = (
        amount(&card.get("Annual Premium")),
        day(&card.get("Started On")),
    );
    let (Some(premium), Some(start)) = (premium, start) else {
        let lacking: Vec<String> = [
            ("Annual Premium", premium.is_none()),
            ("Started On", start.is_none()),
        ]
        .into_iter()
        .filter(|(_, missing)| *missing)
        .map(|(name, _)| format!("\"{name}\""))
        .collect();
        out.notes.push(format!(
            "{}: add {} on the Family page. The form asks for the premiums paid, not the cover",
            card.label,
            lacking.join(" and ")
        ));
        return;
    };
    if start <= end {
        let paid = i32::from(end.year()) - i32::from(start.year())
            + i32::from((end.month(), end.day()) >= (start.month(), start.day()));
        out.add(
            &card.label,
            "insurance",
            premium * f64::from(paid),
            format!(
                "{}: {paid} yearly premiums of Rs {}",
                card.label,
                thousands(premium)
            ),
        );
    }
}

shown_in_debug! {
    FamilyCard { category, label }
}

shown_in_debug! {
    FamilyAssets { amounts }
}

/// An open loan on the Family page, today.
#[derive(Clone, Debug, PartialEq)]
pub struct LoanToday {
    /// About what is owed today, worked out as Schedule AL works it out; `None` when the card
    /// does not say enough.
    pub owed: Option<f64>,
    /// The first day of the month the last EMI would be paid in, at the card's rate and EMI.
    pub paid_off: Option<Date>,
    /// What the card lacks, or why there is no end.
    pub note: Option<String>,
}

/// The most months worked through looking for the end of a loan: a hundred years.
const MOST_MONTHS: u32 = 1200;

/// The first day of the month in which `balance`, owed in the month of `from`, is paid off at
/// `rate_pct` a year and `emi` a month; `None` when it never is.
pub fn paid_off(mut balance: f64, from: Date, rate_pct: f64, emi: f64) -> Option<Date> {
    if !(balance.is_finite() && emi.is_finite() && rate_pct.is_finite()) || emi <= 0.0 {
        return None;
    }
    let growth = 1.0 + rate_pct / 1200.0;
    let start = from.first_of_month();
    for month in 1..=MOST_MONTHS {
        let next = balance * growth - emi;
        if next <= 0.0 {
            return start.checked_add(jiff::Span::new().months(month)).ok();
        }
        if next >= balance {
            return None;
        }
        balance = next;
    }
    None
}

/// A loan card on `today`: `None` when it is closed, paid or repaid. Its balance is brought to
/// this month as Schedule AL brings it to 31 March.
pub fn loan_today(card: &FamilyCard, today: Date) -> Option<LoanToday> {
    if ["closed", "paid", "repaid"].contains(&pytext::lower(&card.get("Status")).as_str()) {
        return None;
    }
    let lacks = |what: &str| LoanToday {
        owed: None,
        paid_off: None,
        note: Some(what.into()),
    };
    let (Some(balance), Some(as_of)) = (
        amount(&card.get("Balance Owed")),
        day(&card.get("Balance As Of")),
    ) else {
        return Some(lacks(
            "Add \"Balance Owed\" and \"Balance As Of\" to work out what is owed",
        ));
    };
    let terms = (amount(&card.get("Interest Rate")), amount(&card.get("EMI")));
    let mut owed = balance;
    if (as_of.year(), as_of.month()) != (today.year(), today.month()) {
        let (Some(rate), Some(emi)) = terms else {
            return Some(lacks(
                "Add \"Interest Rate\" and \"EMI\" to work out what is owed now",
            ));
        };
        owed = owed_on(balance, as_of, rate, emi, today);
        if let Some(borrowed) = amount(&card.get("Amount")).filter(|b| *b != 0.0) {
            owed = py_min(owed, borrowed);
        }
    }
    if owed <= 0.0 {
        return Some(LoanToday {
            owed: Some(0.0),
            paid_off: None,
            note: Some("Nothing is owed".into()),
        });
    }
    let (Some(rate), Some(emi)) = terms else {
        return Some(LoanToday {
            owed: Some(owed),
            paid_off: None,
            note: Some("Add \"Interest Rate\" and \"EMI\" to work out when it ends".into()),
        });
    };
    let end = paid_off(owed, today, rate, emi);
    Some(LoanToday {
        owed: Some(owed),
        paid_off: end,
        note: end
            .is_none()
            .then(|| "At this EMI the loan is not paid off within a hundred years".into()),
    })
}
