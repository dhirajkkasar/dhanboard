//! `dhan add`: holdings, transactions and valuations typed in.

use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{Consent, confirmed, goals, today};
use crate::cli::{Add, Deposit, EpfMonth, Purchase, TxnArgs, UsPurchase, Whose};
use crate::client::{Client, Stop};
use crate::lookup::{self, Holding};
use crate::show::{py_float_str, thousands, thousands_2, two};
use crate::term::Term;

/// A holding the server made.
#[derive(Debug, Deserialize)]
struct Made {
    id: i64,
    name: String,
}

pub(super) fn run(kind: Add, api: &Client, term: &mut dyn Term) -> Result<(), Stop> {
    let mut consent = Consent::default();
    let c = &mut consent;
    match kind {
        Add::Fd {
            terms,
            whose,
            principal,
            matured,
        } => {
            let member = member_of(api, term, &whose)?;
            fd(api, term, c, member, &terms, principal, matured)
        }
        Add::Rd {
            terms,
            whose,
            installment,
        } => {
            let member = member_of(api, term, &whose)?;
            rd(api, term, c, member, &terms, installment)
        }
        Add::RealEstate {
            name,
            purchase_amount,
            purchase_date,
            current_value,
            value_date,
            whose,
        } => {
            let member = member_of(api, term, &whose)?;
            let bought = (purchase_date.as_str(), purchase_amount);
            let valued = (value_date.as_str(), current_value);
            real_estate(api, term, c, member, &name, bought, valued)
        }
        Add::Gold { purchase, whose } => {
            let member = member_of(api, term, &whose)?;
            gold(api, term, c, member, &purchase)
        }
        Add::Sgb { purchase, whose } => {
            let member = member_of(api, term, &whose)?;
            sgb(api, term, c, member, &purchase)
        }
        Add::Rsu { vest, whose, notes } => {
            let member = member_of(api, term, &whose)?;
            let amount = us_shares(api, term, c, member, &vest, "VEST", notes.as_deref())?;
            say_us(term, "RSU VEST", &vest, amount);
            Ok(())
        }
        Add::UsStock { purchase: p, whose } => {
            let member = member_of(api, term, &whose)?;
            let amount = us_shares(api, term, c, member, &p, "BUY", None)?;
            say_us(term, "US Stock BUY", &p, amount);
            Ok(())
        }
        Add::EpfContribution(m) => epf_month(api, term, c, &m),
        Add::Goal {
            name,
            target,
            date,
            assets,
            notes,
            assumed_return,
        } => goals::add(
            api,
            term,
            &name,
            target,
            &date,
            &assets,
            notes.as_deref(),
            assumed_return,
        ),
        Add::Valuation { asset, value, date } => {
            let found = lookup::find_asset(api, term, &asset)?;
            c.send(term, |yes| {
                api.post::<Value>(
                    &format!("/assets/{}/valuations", found.id),
                    &confirmed(yes),
                    Some(&json!({"date": date, "value_inr": value, "source": "manual"})),
                )
            })?;
            term.say(&format!(
                "✓ Valuation added: {} → ₹{} on {date}",
                found.name,
                thousands(value)
            ));
            Ok(())
        }
        Add::Txn(t) => txn(api, term, c, &t),
    }
}

fn epf_month(
    api: &Client,
    term: &mut dyn Term,
    consent: &mut Consent,
    m: &EpfMonth,
) -> Result<(), Stop> {
    let month = Month::parse(&m.month_year)?;
    let found = lookup::find_asset(api, term, &m.asset)?;
    let employer_share = m.employer_share.unwrap_or(m.employee_share - m.eps_share);
    let mut entries = vec![
        Epf::contribution("CONTRIB_EMP", "Employee Share", m.employee_share),
        Epf::contribution("CONTRIB_ER", "Employer Share", employer_share),
        Epf::contribution("CONTRIB_EPS", "Pension Contribution (EPS)", m.eps_share),
    ];
    for (key, notes, amount) in [
        ("INTEREST_EMP", "Employee Interest", m.employee_interest),
        ("INTEREST_ER", "Employer Interest", m.employer_interest),
        ("INTEREST_EPS", "EPS Interest", m.eps_interest),
    ] {
        if let Some(a) = amount {
            entries.push(Epf::interest(key, notes, a));
        }
    }
    epf(api, term, consent, &found, &month, &entries)
}

fn txn(api: &Client, term: &mut dyn Term, consent: &mut Consent, t: &TxnArgs) -> Result<(), Stop> {
    let found = lookup::find_asset(api, term, &t.asset)?;
    let mut body = Map::new();
    body.insert("type".into(), json!(t.txn_type.as_str()));
    body.insert("date".into(), json!(t.date));
    body.insert("amount_inr".into(), json!(t.amount));
    body.insert("charges_inr".into(), json!(0.0));
    body.insert("notes".into(), json!(t.notes));
    for (key, value) in [
        ("units", t.units),
        ("price_per_unit", t.price),
        ("forex_rate", t.forex),
    ] {
        if let Some(v) = value {
            body.insert(key.into(), json!(v));
        }
    }
    add_txn(api, term, consent, found.id, &Value::Object(body))?;
    term.say(&format!(
        "✓ Transaction added: {} — {} ₹{} on {}",
        found.name,
        t.txn_type.as_str(),
        thousands_2(t.amount),
        t.date
    ));
    Ok(())
}

pub(super) fn fd(
    api: &Client,
    term: &mut dyn Term,
    consent: &mut Consent,
    member: i64,
    terms: &Deposit,
    principal: f64,
    matured: bool,
) -> Result<(), Stop> {
    // ISO dates compare as text; a date that is not one is refused by the server.
    let matured = matured || terms.maturity.as_str() < today().to_string().as_str();
    let made = deposit(
        api,
        term,
        consent,
        member,
        terms,
        "FD",
        principal,
        Some(matured),
    )?;
    term.say(&format!(
        "✓ FD created: {} (id={}) — ₹{} @ {}% until {} [{}]",
        terms.name,
        made.id,
        thousands(principal),
        py_float_str(terms.rate),
        terms.maturity,
        if matured { "matured" } else { "active" }
    ));
    Ok(())
}

pub(super) fn rd(
    api: &Client,
    term: &mut dyn Term,
    consent: &mut Consent,
    member: i64,
    terms: &Deposit,
    installment: f64,
) -> Result<(), Stop> {
    let made = deposit(api, term, consent, member, terms, "RD", installment, None)?;
    term.say(&format!(
        "✓ RD created: {} (id={}) — ₹{}/month @ {}% until {}",
        terms.name,
        made.id,
        thousands(installment),
        py_float_str(terms.rate),
        terms.maturity
    ));
    Ok(())
}

pub(super) fn gold(
    api: &Client,
    term: &mut dyn Term,
    consent: &mut Consent,
    member: i64,
    p: &Purchase,
) -> Result<(), Stop> {
    buy(api, term, consent, member, p, "GOLD", Some("Gold22k"))?;
    term.say(&format!(
        "✓ Gold BUY: {}g × ₹{} = ₹{} on {}",
        py_float_str(p.units),
        thousands_2(p.price),
        thousands_2(p.units * p.price),
        p.date
    ));
    Ok(())
}

/// A property: what was paid (day, amount) and what it is worth now (day, value).
pub(super) fn real_estate(
    api: &Client,
    term: &mut dyn Term,
    consent: &mut Consent,
    member: i64,
    name: &str,
    bought: (&str, f64),
    valued: (&str, f64),
) -> Result<(), Stop> {
    let made: Made = consent.send(term, |yes| {
        api.post(
            "/assets",
            &confirmed(yes),
            Some(&json!({
                "name": name, "asset_type": "REAL_ESTATE", "asset_class": "REAL_ESTATE",
                "currency": "INR", "member_id": member,
            })),
        )
    })?;
    add_txn(
        api,
        term,
        consent,
        made.id,
        &contribution(bought.0, bought.1),
    )?;
    consent.send(term, |yes| {
        api.post::<Value>(
            &format!("/assets/{}/valuations", made.id),
            &confirmed(yes),
            Some(&json!({"date": valued.0, "value_inr": valued.1, "source": "manual"})),
        )
    })?;
    term.say(&format!(
        "✓ Real estate created: {name} (id={}) — purchased ₹{}, current ₹{}",
        made.id,
        thousands(bought.1),
        thousands(valued.1)
    ));
    Ok(())
}

fn say_us(term: &mut dyn Term, what: &str, p: &UsPurchase, amount: f64) {
    term.say(&format!(
        "✓ {what}: {} × ${} @ ₹{} = ₹{} on {}",
        py_float_str(p.units),
        two(p.price),
        py_float_str(p.forex),
        thousands_2(amount.abs()),
        p.date
    ));
}

fn member_of(api: &Client, term: &mut dyn Term, whose: &Whose) -> Result<i64, Stop> {
    lookup::member(api, term, &whose.pan, whose.member_name.as_deref())
}

fn add_txn(
    api: &Client,
    term: &mut dyn Term,
    consent: &mut Consent,
    asset_id: i64,
    body: &Value,
) -> Result<Value, Stop> {
    consent.send(term, |yes| {
        api.post(
            &format!("/assets/{asset_id}/transactions"),
            &confirmed(yes),
            Some(body),
        )
    })
}

/// Money put in on `date`.
fn contribution(date: &str, amount: f64) -> Value {
    json!({"type": "CONTRIBUTION", "date": date, "amount_inr": -amount, "charges_inr": 0.0})
}

/// A fixed or recurring deposit: the holding with its terms, then the money put in.
#[allow(clippy::too_many_arguments)]
fn deposit(
    api: &Client,
    term: &mut dyn Term,
    consent: &mut Consent,
    member: i64,
    terms: &Deposit,
    kind: &str,
    amount: f64,
    matured: Option<bool>,
) -> Result<Made, Stop> {
    let mut details = json!({
        "bank": terms.bank, "fd_type": kind, "principal_amount": amount,
        "interest_rate_pct": terms.rate, "compounding": terms.compounding.as_str(),
        "start_date": terms.start, "maturity_date": terms.maturity,
    });
    if let Some(m) = matured {
        details["is_matured"] = json!(m);
    }
    let made: Made = consent.send(term, |yes| {
        api.post(
            "/assets",
            &confirmed(yes),
            Some(&json!({
                "name": terms.name, "asset_type": kind, "asset_class": "DEBT", "currency": "INR",
                "member_id": member, "deposit": details,
            })),
        )
    })?;
    add_txn(
        api,
        term,
        consent,
        made.id,
        &contribution(&terms.start, amount),
    )?;
    Ok(made)
}

/// The member's holding with exactly this name, or a new one.
fn holding(
    api: &Client,
    term: &mut dyn Term,
    consent: &mut Consent,
    name: &str,
    kind: (&str, &str),
    member: i64,
    identifier: Option<&str>,
) -> Result<i64, Stop> {
    if let Some(h) = lookup::holdings(api, Some(member))?
        .into_iter()
        .find(|h| h.name == name)
    {
        term.say(&format!(
            "  → using existing asset: {} (id={})",
            h.name, h.id
        ));
        return Ok(h.id);
    }
    let mut body = json!({
        "name": name, "asset_type": kind.0, "asset_class": kind.1, "currency": "INR",
        "member_id": member,
    });
    if let Some(i) = identifier.filter(|i| !i.is_empty()) {
        body["identifier"] = json!(i);
    }
    let made: Made = consent.send(term, |yes| {
        api.post("/assets", &confirmed(yes), Some(&body))
    })?;
    term.say(&format!(
        "  → created asset: {} (id={})",
        made.name, made.id
    ));
    Ok(made.id)
}

fn sgb(
    api: &Client,
    term: &mut dyn Term,
    consent: &mut Consent,
    member: i64,
    p: &Purchase,
) -> Result<(), Stop> {
    if !is_sgb_symbol(&p.name) {
        term.say(&format!(
            "  ! '{}' is not an NSE symbol, such as SGBDE31III: the bond will get no price, and net worth will leave it out.",
            p.name
        ));
    }
    buy(api, term, consent, member, p, "SGB", None)?;
    term.say(&format!(
        "✓ SGB BUY: {} units × ₹{} = ₹{} on {}",
        py_float_str(p.units),
        thousands_2(p.price),
        thousands_2(p.units * p.price),
        p.date
    ));
    Ok(())
}

/// Whether a gold bond's name can be an NSE symbol, by which its price is found.
fn is_sgb_symbol(name: &str) -> bool {
    name.trim()
        .to_ascii_uppercase()
        .strip_prefix("SGB")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// Gold or a gold bond bought by the gram or unit.
fn buy(
    api: &Client,
    term: &mut dyn Term,
    consent: &mut Consent,
    member: i64,
    p: &Purchase,
    kind: &str,
    identifier: Option<&str>,
) -> Result<(), Stop> {
    let id = holding(
        api,
        term,
        consent,
        &p.name,
        (kind, "GOLD"),
        member,
        identifier,
    )?;
    add_txn(
        api,
        term,
        consent,
        id,
        &json!({
            "type": "BUY", "date": p.date, "units": p.units, "price_per_unit": p.price,
            "amount_inr": -(p.units * p.price), "charges_inr": 0.0,
        }),
    )?;
    Ok(())
}

/// US shares bought or vested; the amount in rupees, negative.
fn us_shares(
    api: &Client,
    term: &mut dyn Term,
    consent: &mut Consent,
    member: i64,
    p: &UsPurchase,
    kind: &str,
    notes: Option<&str>,
) -> Result<f64, Stop> {
    let id = holding(
        api,
        term,
        consent,
        &p.name,
        ("STOCK_US", "EQUITY"),
        member,
        p.identifier.as_deref(),
    )?;
    let amount = -(p.units * p.price * p.forex);
    let mut body = json!({
        "type": kind, "date": p.date, "units": p.units, "price_per_unit": p.price,
        "forex_rate": p.forex, "amount_inr": amount, "charges_inr": 0.0,
    });
    if kind == "VEST" {
        body["notes"] = json!(notes);
    }
    add_txn(api, term, consent, id, &body)?;
    Ok(amount)
}

/// An EPF month, `MM/YYYY`.
#[derive(Debug, PartialEq, Eq)]
struct Month {
    number: i8,
    year: i16,
    /// As typed, for the summary line.
    typed: String,
}

impl Month {
    fn parse(typed: &str) -> Result<Month, Stop> {
        let wrong = || Stop::say("--month-year must be MM/YYYY (e.g. 03/2026)");
        let (m, y) = typed.split_once('/').ok_or_else(wrong)?;
        let month: i8 = m.trim().parse().map_err(|_| wrong())?;
        let year: i16 = y.trim().parse().map_err(|_| wrong())?;
        if !(1..=12).contains(&month) || !(2000..=2998).contains(&year) {
            return Err(wrong());
        }
        Ok(Month {
            number: month,
            year,
            typed: typed.to_owned(),
        })
    }

    /// The month's last day, which the passbook dates its lines with.
    fn last_day(&self) -> jiff::civil::Date {
        jiff::civil::date(self.year, self.number, 1).last_of_month()
    }

    /// `MMYYYY`, as in the passbook importer's IDs.
    fn code(&self) -> String {
        format!("{:02}{}", self.number, self.year)
    }
}

/// One line of an EPF month.
struct Epf {
    key: &'static str,
    notes: &'static str,
    kind: &'static str,
    /// As saved: negative for a contribution (money put in), positive for interest.
    amount: f64,
    /// As typed, for the ID.
    typed: f64,
}

impl Epf {
    fn contribution(key: &'static str, notes: &'static str, amount: f64) -> Epf {
        Epf {
            key,
            notes,
            kind: "CONTRIBUTION",
            amount: -amount,
            typed: amount,
        }
    }

    fn interest(key: &'static str, notes: &'static str, amount: f64) -> Epf {
        Epf {
            key,
            notes,
            kind: "INTEREST",
            amount,
            typed: amount,
        }
    }

    /// The ID the passbook importer and the monthly auto-fill give the same line, so a month
    /// typed in, imported and filled is saved once: the EPF account (or, for a holding with
    /// none, the holding, as the auto-fill names it), contributions by month, interest by day,
    /// the amount in paise. Python named it by the household member, so a month typed in and
    /// also imported was counted twice (owner's decision, migration log item 24).
    fn txn_id(&self, account: &str, month: &Month) -> String {
        let when = if self.kind == "INTEREST" {
            month.last_day().to_string()
        } else {
            month.code()
        };
        // Python's round(): ties to even.
        #[allow(clippy::cast_possible_truncation)]
        let paise = (self.typed * 100.0).round_ties_even() as i64;
        dhan_domain::stable_hash(
            "epf_",
            &[account, self.key, &when, &paise.to_string()],
            "|",
            None,
        )
    }
}

fn epf(
    api: &Client,
    term: &mut dyn Term,
    consent: &mut Consent,
    found: &Holding,
    month: &Month,
    entries: &[Epf],
) -> Result<(), Stop> {
    let day = month.last_day().to_string();
    let account = found
        .identifier
        .clone()
        .filter(|i| !i.trim().is_empty())
        .unwrap_or_else(|| format!("asset-{}", found.id));
    let (mut inserted, mut skipped) = (0, 0);
    for e in entries {
        let body = json!({
            "type": e.kind, "date": day, "amount_inr": e.amount, "charges_inr": 0.0,
            "notes": e.notes, "txn_id": e.txn_id(&account, month),
        });
        match add_txn(api, term, consent, found.id, &body) {
            Ok(_) => {
                term.say(&format!(
                    "  + {} ({}): ₹{}",
                    e.kind,
                    e.notes,
                    thousands_2(e.amount.abs())
                ));
                inserted += 1;
            }
            Err(stop) if stop.is_duplicate() => {
                term.say(&format!(
                    "  ~ skipped (duplicate): {} ({})",
                    e.kind, e.notes
                ));
                skipped += 1;
            }
            Err(stop) => return Err(stop),
        }
    }
    term.say(&format!(
        "✓ EPF {}: {inserted} inserted, {skipped} skipped",
        month.typed
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epf_months_are_checked() {
        let m = Month::parse("3/2026").unwrap();
        assert_eq!((m.number, m.year, m.typed.as_str()), (3, 2026, "3/2026"));
        for bad in ["3-2026", "13/2026", "00/2026", "03/1999", "x/2026", ""] {
            assert!(Month::parse(bad).is_err(), "{bad}");
        }
        let feb = Month::parse("02/2024").unwrap();
        assert_eq!(feb.last_day().to_string(), "2024-02-29");
        assert_eq!(feb.code(), "022024");
    }

    #[test]
    fn epf_ids_are_the_importers() {
        // As the passbook importer names an account's lines (`epf_txn_id`): by account,
        // contributions by MMYYYY, interest by day, paise.
        let month = Month::parse("03/2026").unwrap();
        let id = Epf::contribution("CONTRIB_EMP", "Employee Share", 5000.0)
            .txn_id("made-up-account", &month);
        assert_eq!(
            id,
            format!(
                "epf_{}",
                dhan_domain::sha256_hex("made-up-account|CONTRIB_EMP|032026|500000")
            )
        );
        let interest =
            Epf::interest("INTEREST_EMP", "Employee Interest", 500.0).txn_id("asset-7", &month);
        assert_eq!(
            interest,
            format!(
                "epf_{}",
                dhan_domain::sha256_hex("asset-7|INTEREST_EMP|2026-03-31|50000")
            )
        );
    }
}
