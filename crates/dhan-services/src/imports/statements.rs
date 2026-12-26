//! What EPF passbooks, FD advices, NPS statements and contract notes are matched against.
//! Ported from `epf_reconciler.py`, `fd_reconciler.py`, `nps_reconciler.py` and
//! `trade_reconciler.py` in `app/services/imports/`.

use std::collections::HashMap;
use std::sync::LazyLock;

use dhan_domain::{Asset, AssetType, DepositType, Paise, Txn, TxnType, py_round};
use dhan_engine::is_pension;
use dhan_importers::{ImportResult, MATURITY_TOLERANCE, ParsedDeposit, Source};
use dhan_ports::{Deposit, Portfolio, Stored};
use dhan_pytext::{py_g, py_regex, thousands};
use indexmap::IndexMap;
use jiff::civil::{Date, date};
use regex::Regex;

use crate::returns::rupees;

fn of_type(p: &Portfolio, member_id: Option<i64>, t: Option<AssetType>) -> Vec<&Stored<Asset>> {
    let ids = member_id.map(|m| vec![m]);
    p.holdings(None, ids.as_deref())
        .into_iter()
        .filter(|a| t.is_none_or(|t| a.asset_type == t))
        .collect()
}

// ── EPF ──────────────────────────────────────────────────────────────────────

/// Passbooks are in whole rupees.
const TOLERANCE_INR: f64 = 1.0;

/// Where the tracker, with this passbook imported, does not reach the balances printed on it.
pub fn epf_balance_differences(
    result: &ImportResult,
    p: &Portfolio,
    member_id: Option<i64>,
) -> Vec<String> {
    let Some(printed) = &result.epf_closing else {
        return Vec::new();
    };
    let (mut epf, mut pension) = (0.0, 0.0);
    let year = printed.day.year() - i16::from(printed.day.month() < 4);
    let year_start = date(year, 4, 1);
    for asset in of_type(p, member_id, Some(AssetType::Epf)) {
        if asset.identifier.as_deref() != Some(printed.account.as_str()) {
            continue;
        }
        for row in p.txns_of(asset.id) {
            if row.date > printed.day {
                continue;
            }
            if row.kind == TxnType::Interest && !printed.with_interest && row.date >= year_start {
                continue; // credited after this passbook was printed
            }
            let mut amount = if row.kind == TxnType::Interest {
                rupees(row.amount)
            } else {
                rupees(row.amount.abs())
            };
            if matches!(row.kind, TxnType::Withdrawal | TxnType::Transfer) {
                amount = -amount;
            }
            if is_pension(row.notes.as_deref()) {
                pension += amount;
            } else {
                epf += amount;
            }
        }
    }
    let mut found: Vec<String> = [
        ("EPF", epf, printed.epf_inr),
        ("EPF pension", pension, printed.pension_inr),
    ]
    .into_iter()
    .filter(|(_, held, says)| (held - says).abs() > TOLERANCE_INR)
    .map(|(name, held, says)| {
        format!(
            "{name}: on {} the tracker would have Rs {}, the passbook Rs {}",
            printed.day.strftime("%d %b %Y"),
            thousands(held),
            thousands(says)
        )
    })
    .collect();
    if !found.is_empty() {
        found.push(
            "If an earlier year is missing, forward the passbooks of the earlier years too.".into(),
        );
    }
    found
}

/// A contribution's holding, month and share.
type EpfKey = (Option<String>, i16, i8, Option<String>);

/// The passbook is the authority for the months it covers: where it shows another amount
/// for a month and share than the one filled in ahead, its row takes the stored one's place.
pub fn replace_epf_estimates(result: &mut ImportResult, p: &Portfolio, member_id: Option<i64>) {
    let in_file: std::collections::HashSet<&str> = result
        .all_txn_ids
        .iter()
        .map(String::as_str)
        .chain(result.transactions.iter().map(|t| t.txn_id.as_str()))
        .collect();
    // Python's dict by identifier: a later holding with the same one takes its place.
    let mut assets: IndexMap<Option<&str>, &Stored<Asset>> = IndexMap::new();
    for a in of_type(p, member_id, Some(AssetType::Epf)) {
        assets.insert(a.identifier.as_deref(), a);
    }
    let mut stored: HashMap<EpfKey, Vec<i64>> = HashMap::new();
    for asset in assets.values() {
        for row in p.txns_of(asset.id) {
            if row.kind == TxnType::Contribution && !in_file.contains(row.txn_id.as_str()) {
                let key = (
                    asset.identifier.clone(),
                    row.date.year(),
                    row.date.month(),
                    row.notes.clone(),
                );
                stored.entry(key).or_default().push(row.id);
            }
        }
    }
    let mut keep = Vec::new();
    for parsed in std::mem::take(&mut result.transactions) {
        let rows = (parsed.txn_type == TxnType::Contribution)
            .then(|| {
                let key = (
                    Some(parsed.asset_identifier.clone()),
                    parsed.date.year(),
                    parsed.date.month(),
                    parsed.notes.clone(),
                );
                stored.get_mut(&key)
            })
            .flatten()
            .filter(|rows| !rows.is_empty());
        if let Some(rows) = rows {
            let id = rows.remove(0);
            result.superseded.push((id, parsed));
            result.duplicate_count += 1;
        } else {
            keep.push(parsed);
        }
    }
    result.transactions = keep;
}

// ── Fixed deposit advices ────────────────────────────────────────────────────

fn bank_names(bank: &str) -> &'static [&'static str] {
    match bank {
        "HDFC" => &["hdfc"],
        "SBI" => &["sbi", "state bank of india"],
        "ICICI" => &["icici"],
        _ => &[],
    }
}

fn could_be(asset: &Asset, fd: &Deposit, deposit: &ParsedDeposit) -> bool {
    if let Some(id) = asset.identifier.as_deref().filter(|i| !i.is_empty())
        && id.starts_with(&format!("{}:", deposit.bank))
        && id != deposit.identifier()
    {
        return false; // known to be another account
    }
    let bank = dhan_pytext::lower(&fd.bank);
    fd.fd_type == DepositType::Fd
        && bank_names(&deposit.bank)
            .iter()
            .any(|n| bank.starts_with(n))
        && fd.start_date == deposit.start_date
}

fn show(day: Date) -> String {
    format!("{} {}", day.day(), day.strftime("%b %Y"))
}

/// Where the stored deposit and the advice disagree.
pub fn deposit_differences(fd: &Deposit, deposit: &ParsedDeposit) -> Vec<String> {
    let mut found = Vec::new();
    if fd.maturity_date != deposit.maturity_date {
        found.push(format!(
            "maturity date {} → {}",
            show(fd.maturity_date),
            show(deposit.maturity_date)
        ));
    }
    if (fd.interest_rate_pct - deposit.rate_pct).abs() > 0.001 {
        found.push(format!(
            "rate {}% → {}%",
            py_g(fd.interest_rate_pct),
            py_g(deposit.rate_pct)
        ));
    }
    let stored = rupees(fd.maturity_amount.unwrap_or(Paise(0)));
    if (stored - deposit.maturity_inr).abs() > MATURITY_TOLERANCE * deposit.maturity_inr {
        found.push(format!(
            "maturity amount ₹{} → ₹{}",
            thousands(stored),
            thousands(deposit.maturity_inr)
        ));
    }
    found
}

/// Points the advice at the stored deposit, if there is one, so that no second one is made.
pub fn match_stored_deposit(result: &mut ImportResult, p: &Portfolio, member_id: Option<i64>) {
    let Some(deposit) = result.deposit.clone() else {
        return;
    };
    let similar: Vec<(&Stored<Asset>, &Stored<Deposit>)> =
        of_type(p, member_id, Some(AssetType::Fd))
            .into_iter()
            .filter_map(|a| p.deposit(a.id).map(|fd| (a, fd)))
            .filter(|(a, fd)| could_be(a, fd, &deposit))
            .collect();
    let principal = Paise::from_rupees_f64(deposit.principal_inr).ok();
    let same: Vec<_> = similar
        .iter()
        .filter(|m| Some(m.1.principal) == principal)
        .copied()
        .collect();
    let exact: Vec<_> = same
        .iter()
        .filter(|m| m.0.identifier.as_deref() == Some(deposit.identifier().as_str()))
        .copied()
        .collect();
    let matches = if exact.is_empty() { same } else { exact };
    if matches.is_empty() {
        for (asset, fd) in &similar {
            result.warnings.push(format!(
                "The tracker has “{}” from the same bank and day, but for ₹{} instead of ₹{}. If it is the same FD, \
                 correct that one instead of importing this.",
                asset.name,
                thousands(rupees(fd.principal)),
                thousands(deposit.principal_inr)
            ));
        }
        return;
    }
    result.duplicate_count += result.transactions.len();
    result.transactions.clear();
    if matches.len() > 1 {
        result.warnings.push(
            "This deposit matches more than one FD in the tracker, so nothing will be changed."
                .into(),
        );
        return;
    }
    let (asset, fd) = matches[0];
    result.deposit_asset_id = Some(asset.id);
    let changes = deposit_differences(fd, &deposit);
    if !changes.is_empty() {
        result.warnings.push(format!(
            "“{}” will be corrected to match the bank: {}.",
            asset.name,
            changes.join("; ")
        ));
    }
}

// ── NPS ──────────────────────────────────────────────────────────────────────

/// PFRDA's scheme codes start with the fund manager's number. The code wins over the name.
fn manager_of_code(code: &str) -> Option<&'static str> {
    Some(match code {
        "SM001" => "SBI",
        "SM002" => "UTI",
        "SM003" => "LIC",
        "SM005" => "KOTAK",
        "SM007" => "ICICI",
        "SM008" => "HDFC",
        "SM010" => "ADITYA",
        "SM011" => "TATA",
        "SM012" => "MAX",
        "SM013" => "AXIS",
        "SM014" => "DSP",
        _ => return None,
    })
}

/// (fund manager, scheme letter, tier) of an NPS holding, which outlive its scheme's name,
/// code and plan; `None` for a name without them.
pub fn scheme_key(name: &str, identifier: Option<&str>) -> Option<(String, String, String)> {
    static TRUST: LazyLock<Regex> = LazyLock::new(|| py_regex(r"^NPS TRUST\s*-?\s*A/C\s*-?\s*"));
    static SCHEME: LazyLock<Regex> =
        LazyLock::new(|| py_regex(r"SCHEME\s+([A-Z])\b.*\bTIER\s*-?\s*(II|I|2|1)\b"));
    let upper = dhan_pytext::upper(name);
    let text = TRUST.replace(dhan_pytext::strip(&upper), "").into_owned();
    let view = dhan_pytext::py_word_view(&text);
    let m = SCHEME.captures(&view)?;
    let first = dhan_pytext::split(&text).next()?;
    let code: String = identifier.unwrap_or("").chars().take(5).collect();
    let manager = manager_of_code(&code).map_or_else(
        || match first {
            "UTIPF" => "UTI".to_owned(),
            "ABSLPF" | "BIRLA" => "ADITYA".to_owned(),
            other => other.to_owned(),
        },
        str::to_owned,
    );
    let tier = match &m[2] {
        "1" => "I",
        "2" => "II",
        other => other,
    };
    Some((manager, m[1].to_owned(), tier.to_owned()))
}

/// The version of the scheme held. Names from before plans existed are today's POP.
pub fn plan(name: &str) -> String {
    static PLAN: LazyLock<Regex> = LazyLock::new(|| py_regex(r"\b(POP|DIRECT|GS)\s*$"));
    let upper = dhan_pytext::upper(name);
    let view = dhan_pytext::py_word_view(&upper);
    PLAN.captures(&view)
        .map_or_else(|| "POP".to_owned(), |m| m[1].to_owned())
}

/// A row as NPS rows are compared: day, kind and units to 4 places (0 and -0 alike).
fn nps_row(day: Date, kind: TxnType, units: Option<f64>) -> (Date, TxnType, u64) {
    let u = py_round(units.unwrap_or(0.0), 4);
    (day, kind, if u == 0.0 { 0 } else { u.to_bits() })
}

/// How many stored rows of each kind a scheme has.
type NpsRows = HashMap<(Date, TxnType, u64), i64>;

/// Leaves out rows already stored under an earlier scheme name (their IDs hold the name).
pub fn drop_stored_nps_rows(result: &mut ImportResult, p: &Portfolio, member_id: Option<i64>) {
    let mut stored: HashMap<(String, String, String), NpsRows> = HashMap::new();
    for asset in of_type(p, member_id, Some(AssetType::Nps)) {
        if let Some(key) = scheme_key(&asset.name, asset.identifier.as_deref()) {
            let rows = stored.entry(key).or_default();
            for t in p.txns_of(asset.id) {
                *rows.entry(nps_row(t.date, t.kind, t.units)).or_default() += 1;
            }
        }
    }
    // Rows recognised by their ID have already used up their stored row.
    for t in &result.recognised {
        if let Some(rows) = scheme_key(&t.asset_name, None).and_then(|k| stored.get_mut(&k)) {
            *rows
                .entry(nps_row(t.date, t.txn_type, t.units))
                .or_default() -= 1;
        }
    }
    let mut fresh = Vec::new();
    for t in std::mem::take(&mut result.transactions) {
        let count = scheme_key(&t.asset_name, None)
            .and_then(|k| stored.get_mut(&k))
            .and_then(|rows| rows.get_mut(&nps_row(t.date, t.txn_type, t.units)))
            .filter(|n| **n > 0);
        if let Some(n) = count {
            *n -= 1;
            result.duplicate_count += 1;
        } else {
            fresh.push(t);
        }
    }
    result.transactions = fresh;
}

// ── Contract notes and tradebooks ────────────────────────────────────────────

/// Sources whose trades have two numbers, so that nothing may double if they ever differ.
pub fn has_trade_numbers(source: Source) -> bool {
    source == Source::Zerodha
}

const PRICE_TOLERANCE: f64 = 0.005;

/// After deduplication: a new trade equal to a stored one the file does not mention is
/// doubtful.
pub fn warn_of_other_numbers(result: &mut ImportResult, p: &Portfolio, member_id: Option<i64>) {
    let mut in_file: std::collections::HashSet<Option<&str>> = result
        .all_txn_ids
        .iter()
        .map(|s| Some(s.as_str()))
        .collect();
    in_file.extend(result.recognised.iter().map(|t| t.former_txn_id.as_deref()));
    let isins: Vec<Option<&str>> = result
        .transactions
        .iter()
        .map(|t| t.isin.as_deref())
        .collect();
    let stored: Vec<(Option<&str>, &Stored<Txn>)> = of_type(p, member_id, None)
        .into_iter()
        .filter(|a| isins.contains(&a.identifier.as_deref()))
        .flat_map(|a| {
            p.txns_of(a.id)
                .iter()
                .filter(|row| !in_file.contains(&Some(row.txn_id.as_str())))
                .map(move |row| (a.identifier.as_deref(), row))
        })
        .collect();
    let mut by_day: HashMap<(Option<&str>, Date), Vec<&Stored<Txn>>> = HashMap::new();
    for (isin, row) in stored {
        by_day.entry((isin, row.date)).or_default().push(row);
    }
    let mut warnings = Vec::new();
    for t in &result.transactions {
        let price = t.price_per_unit.unwrap_or(f64::NAN);
        let rows = by_day
            .get(&(t.isin.as_deref(), t.date))
            .map_or(&[][..], Vec::as_slice);
        let doubtful = rows.iter().any(|row| {
            row.date == t.date
                && row.kind == t.txn_type
                && row.units == t.units
                && (row.price_per_unit.unwrap_or(0.0) - price).abs() < PRICE_TOLERANCE
        });
        if doubtful {
            warnings.push(format!(
                "{}: a trade of {} units on {} at the same price is already stored under another number. \
                 Saving this could count it twice.",
                t.asset_name,
                py_g(t.units.unwrap_or(0.0)),
                t.date.strftime("%d %b %Y")
            ));
        }
    }
    result.warnings.extend(warnings);
}
