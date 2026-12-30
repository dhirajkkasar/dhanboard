//! Each member's return for each year: prepared, filled from documents, assembled and kept.
//! Ported from `app/services/itr_service.py`.

use std::collections::BTreeMap;
use std::sync::Arc;

use dhan_domain::{AssetType, Txn, TxnType, py_sum};
use dhan_importers::{TaxStatement, parse_tax_statement, pdf_text};
use dhan_itr::al::truthy;
use dhan_itr::comparison::{Use, settle};
use dhan_itr::draft::{
    FOREIGN_ASSET_TYPES, ReturnDraft, TaxSummary as DraftSummary, assemble_draft,
};
use dhan_itr::error::ItrError;
use dhan_itr::filed::{FiledReturn, parse_filed_return};
use dhan_itr::foreign::{
    ForeignHolding, LotValue, MarketHistory, calendar_year_window, detect_foreign_holding,
    value_holding, value_lots,
};
use dhan_itr::form16::parse_form16_text;
use dhan_itr::input::{EmployerIn, FilingIn, FilingKind, ForeignAccountIn, Form16Source};
use dhan_itr::labels::{ay_to_fy, fy_to_ay};
use dhan_itr::prefill::{merge_prefill, parse_prefill, wrong_year};
use dhan_itr::taxes_paid::{merge_26as, merge_ais, merge_challan};
use dhan_itr::{ReturnInput, filing, identity};
use dhan_ports::{AssetFilter, Clock, ItrReturn, LossType, Repos, Store, Stored};
use dhan_pytext::{lower, py_repr, py_str, strip, thousands, upper};
use dhan_rules::{FxRates, Regime, TaxRules};
use indexmap::IndexMap;
use jiff::civil::Date;
use serde::Serialize;
use serde_json::{Map, Value, json};

use super::archive::ItrArchive;
use super::portfolio::portfolio_facts;
use crate::tax::TaxService;
use crate::{ServiceError, ServiceResult};

/// Blocks that carry across years unchanged: identity and the fixed blocks. They are copied
/// into a new year's return; the year's income, gains and challans are not.
const SEED_BLOCKS: [&str; 14] = [
    "first_name",
    "middle_name",
    "last_name",
    "dob",
    "aadhaar",
    "address",
    "bank_accounts",
    "verification",
    "creation",
    "regime",
    "residential_status",
    "residence_condition",
    "employers",
    "assets_liabilities",
];

/// The years with tax rules, sorted.
pub fn available_fys() -> Vec<String> {
    let mut out: Vec<String> = TaxRules::bundled()
        .years()
        .map(dhan_domain::Fy::label)
        .collect();
    out.sort();
    out
}

/// Prices and dividends of US shares, and SBI's USD rates, for Schedule FA.
pub trait ForeignMarket: Send + Sync {
    /// # Errors
    /// Why no history could be read, safe to show.
    fn history(&self, symbol: &str, start: Date) -> Result<MarketHistory, String>;
    /// # Errors
    /// Why the rates could not be read, safe to show.
    fn usd_rates(&self) -> Result<BTreeMap<Date, f64>, String>;
}

/// What is still missing before a return can be generated.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Readiness {
    pub ready: bool,
    pub missing: Vec<String>,
    pub suggestions: Vec<String>,
    pub sold: Vec<String>,
}

pub struct ItrService<S> {
    store: Arc<S>,
    clock: Arc<dyn Clock>,
    market: Option<Arc<dyn ForeignMarket>>,
    archive: ItrArchive,
}

impl<S> std::fmt::Debug for ItrService<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ItrService").finish_non_exhaustive()
    }
}

pub(crate) fn invalid(e: ItrError) -> ServiceError {
    match e {
        ItrError::Refused(m) => ServiceError::Invalid(m),
        ItrError::Rules(r) => ServiceError::Unworkable(r.to_string()),
    }
}

fn not_found(id: i64) -> ServiceError {
    ServiceError::NotFound(format!("ITR return {id} not found"))
}

fn to_value<T: Serialize>(v: &T) -> ServiceResult<Value> {
    serde_json::to_value(v).map_err(|e| ServiceError::Unworkable(e.to_string()))
}

fn to_json<T: Serialize>(v: &T) -> ServiceResult<String> {
    serde_json::to_string(v).map_err(|e| ServiceError::Unworkable(e.to_string()))
}

/// A return's input, checked as Python's `model_validate` checks it. Messages name the
/// field or the place, never a value: the values are personal.
fn parse_input(v: &Value) -> ServiceResult<ReturnInput> {
    let text = serde_json::to_string(v).map_err(|e| ServiceError::Unworkable(e.to_string()))?;
    ReturnInput::parse_validated(&text).map_err(|problems| {
        // A few, then a count: a crafted input could list thousands.
        const SHOWN: usize = 20;
        let mut said: Vec<String> = problems.iter().take(SHOWN).cloned().collect();
        if problems.len() > SHOWN {
            said.push(format!("and {} more", problems.len() - SHOWN));
        }
        ServiceError::Invalid(said.join("; "))
    })
}

/// Text that is not JSON, named by its place only.
fn unreadable(e: &serde_json::Error) -> ServiceError {
    ServiceError::Unworkable(format!(
        "The stored return cannot be read (line {}, column {})",
        e.line(),
        e.column()
    ))
}

/// The stored input, or a blank one.
pub(crate) fn load_input(record: &ItrReturn) -> ServiceResult<ReturnInput> {
    match record.input_json.as_deref() {
        Some(text) if !text.is_empty() => serde_json::from_str(text).map_err(|e| unreadable(&e)),
        _ => parse_input(&json!({
            "member_id": record.member_id,
            "fy_label": record.fy_label,
            "ay_label": record.ay_label,
        })),
    }
}

fn require_editable(record: &ItrReturn) -> ServiceResult<()> {
    if record.status == "filed" {
        return Err(ServiceError::Invalid(format!(
            "The AY {} return is already filed and is kept as filed",
            record.ay_label
        )));
    }
    Ok(())
}

/// `base` with `patch` laid over it, objects merged key by key.
pub fn deep_merge(base: &Value, patch: &Value) -> Value {
    let (Value::Object(base), Value::Object(patch)) = (base, patch) else {
        return patch.clone();
    };
    let mut out = base.clone();
    for (key, value) in patch {
        let merged = match (out.get(key), value) {
            (Some(old @ Value::Object(_)), Value::Object(_)) => deep_merge(old, value),
            _ => value.clone(),
        };
        out.insert(key.clone(), merged);
    }
    Value::Object(out)
}

/// `base` with its empty values taken from `source`; what the user typed wins.
pub fn fill_blanks(base: &Map<String, Value>, source: &Map<String, Value>) -> Map<String, Value> {
    let mut out = base.clone();
    for (key, value) in source {
        match (out.get(key), value) {
            (Some(Value::Object(old)), Value::Object(new)) => {
                let filled = fill_blanks(old, new);
                out.insert(key.clone(), Value::Object(filled));
            }
            (old, _) if !old.is_some_and(truthy) => {
                out.insert(key.clone(), value.clone());
            }
            _ => {}
        }
    }
    out
}

/// Fills a blank employer address from the last one used for that TAN, and remembers new
/// ones.
pub fn recall_employers(inp: &mut ReturnInput) {
    let mut known: IndexMap<String, EmployerIn> = inp
        .employers
        .iter()
        .map(|e| (e.tan.clone(), e.clone()))
        .collect();
    for f in &mut inp.salary {
        let tan = upper(strip(&f.employer_tan));
        if tan.is_empty() {
            continue;
        }
        let old = known.get(&tan).cloned().unwrap_or_else(|| EmployerIn {
            tan: tan.clone(),
            ..EmployerIn::default()
        });
        if f.employer_address.is_empty() {
            f.employer_address = old.address;
        }
        if f.employer_city.is_empty() {
            f.employer_city = old.city;
        }
        if f.employer_state_code.is_empty() {
            f.employer_state_code = old.state_code;
        }
        if f.employer_pin.is_none_or(|p| p == 0) {
            f.employer_pin = old.pin;
        }
        if !f.employer_address.is_empty() {
            known.insert(
                tan.clone(),
                EmployerIn {
                    tan,
                    address: f.employer_address.clone(),
                    city: f.employer_city.clone(),
                    state_code: f.employer_state_code.clone(),
                    pin: f.employer_pin,
                },
            );
        }
    }
    inp.employers = known.into_values().collect();
}

/// The year's filing due date, where a form is bundled for it.
fn due_date(ay_label: &str) -> Option<Date> {
    dhan_itr::forms::get_builder("ITR-2", ay_label)
        .ok()
        .and_then(|b| b.filing_due_date().parse().ok())
}

/// Is this Schedule FA row about this holding?
fn describes(row: &Map<String, Value>, h: &ForeignHolding) -> bool {
    let wanted = [lower(strip(&h.name)), lower(strip(&h.identifier))];
    ["asset", "entity", "name"].iter().any(|k| {
        let name = row
            .get(*k)
            .filter(|v| truthy(v))
            .map_or_else(String::new, |v| lower(strip(&py_str(v))));
        !name.is_empty() && wanted.contains(&name)
    })
}

/// Python's `round(x)`, a whole number.
fn whole(x: f64) -> Value {
    dhan_pytext::round_to_int(x)
        .ok()
        .and_then(|s| s.parse::<i64>().ok())
        .map_or(Value::Null, Value::from)
}

/// What describes the company in a Schedule FA row, the same for all its lots.
const COMPANY: [&str; 5] = ["entity", "address", "zip_code", "nature", "country"];
const FIGURES: [&str; 6] = [
    "acquire_date",
    "initial",
    "peak",
    "closing",
    "gross_paid",
    "gross_proceeds",
];

/// The cells of a row the app filled, which it may fill again.
fn derived(row: &Map<String, Value>) -> Vec<String> {
    row.get("derived")
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |d| d.iter().map(py_str).collect())
}

/// A figure of the row is the person's own.
fn typed_figures(row: &Map<String, Value>) -> bool {
    let ours = derived(row);
    FIGURES
        .iter()
        .any(|k| row.get(*k).is_some_and(truthy) && !ours.iter().any(|o| o == k))
}

/// Fills the row's blanks; `derived` lists what was filled here, so a later run may redo it.
fn fill_fa_row(
    row: &mut Map<String, Value>,
    h: &ForeignHolding,
    market: &MarketHistory,
    figures: &[(&'static str, Value)],
) {
    let mut ours = derived(row);
    let entity = row
        .get("entity")
        .filter(|v| truthy(v))
        .map_or_else(String::new, |v| lower(strip(&py_str(v))));
    // A bare ticker is not the company's name.
    if entity == lower(&h.name) || entity == lower(&h.identifier) {
        ours.push("entity".into());
    }
    if !row.get("asset").is_some_and(truthy) {
        row.insert("asset".into(), json!(h.name));
    }
    let company: [(&'static str, Value); 4] = [
        (
            "entity",
            json!(if market.name.is_empty() {
                &h.name
            } else {
                &market.name
            }),
        ),
        ("address", json!(market.address)),
        ("zip_code", json!(market.zip_code)),
        (
            "nature",
            json!(if market.is_fund {
                "EXCHANGE TRADED FUND"
            } else {
                "LISTED FOREIGN COMPANY"
            }),
        ),
    ];
    let mut filled = Vec::new();
    for (k, v) in figures.iter().cloned().chain(company) {
        if ours.iter().any(|o| o == k) || !row.get(k).is_some_and(truthy) {
            row.insert(k.into(), v);
            filled.push(k);
        }
    }
    row.insert("derived".into(), json!(filled));
}

/// Puts one row for each lot in place of the holding's rows, keeping what was typed: the
/// company's details in all of them, a figure in its own lot's.
fn fill_lot_rows(
    rows: &mut Vec<Map<String, Value>>,
    matches: &[usize],
    h: &ForeignHolding,
    market: &MarketHistory,
    lots: &[LotValue],
) {
    let old: Vec<Map<String, Value>> = matches.iter().map(|i| rows[*i].clone()).collect();
    let at = matches.first().copied().unwrap_or(rows.len());
    let mut i = 0;
    rows.retain(|_| {
        i += 1;
        !matches.contains(&(i - 1))
    });
    let new = lots.iter().map(|lot| {
        let same = old
            .iter()
            .find(|r| r.get("lot").and_then(Value::as_str) == Some(&lot.lot_id));
        let mut row = same.cloned().unwrap_or_else(|| {
            let mut row = Map::new();
            row.insert("asset".into(), json!(h.name));
            row.insert("country".into(), json!("UNITED STATES OF AMERICA"));
            if let Some(first) = old.first() {
                for k in COMPANY {
                    if let Some(v) = first.get(k) {
                        row.insert(k.into(), v.clone());
                    }
                }
                let ours: Vec<String> = derived(first)
                    .into_iter()
                    .filter(|k| COMPANY.contains(&k.as_str()))
                    .collect();
                row.insert("derived".into(), json!(ours));
            }
            row
        });
        row.insert("lot".into(), json!(lot.lot_id));
        let figures = [
            ("acquire_date", json!(lot.acquired.to_string())),
            ("initial", whole(lot.initial_inr)),
            ("peak", whole(lot.peak_inr)),
            ("closing", whole(lot.closing_inr)),
            ("gross_paid", whole(lot.dividends_inr)),
            ("gross_proceeds", whole(lot.proceeds_inr)),
        ];
        fill_fa_row(&mut row, h, market, &figures);
        row
    });
    let new: Vec<_> = new.collect();
    rows.splice(at..at, new);
}

/// Fills the figures of the account the shares are held in from what they were worth
/// together each day. With several accounts, which one holds a share is not known.
fn fill_foreign_account(
    accounts: &mut [ForeignAccountIn],
    days: &BTreeMap<Date, f64>,
    lots: &[LotValue],
    complete: bool,
) -> String {
    let account = match accounts {
        [] => {
            return "Schedule FA also lists the account the shares are held in (Table A2): add it below, then work out the values again".into();
        }
        [only] if complete => only,
        _ => {
            return "The figures of your foreign accounts could not be worked out from the shares: enter them from the broker's statements".into();
        }
    };
    let mut peak = days.values().copied().fold(0.0, f64::max);
    if peak == 0.0 {
        // Everything was sold on the day it came.
        peak = lots.iter().map(|l| l.peak_inr).fold(0.0, f64::max);
    }
    let closing = py_sum(lots.iter().map(|l| l.closing_inr));
    let sold = py_sum(lots.iter().map(|l| l.proceeds_inr));
    let paid = py_sum(lots.iter().map(|l| l.dividends_inr));
    // One row says one nature: the sales when there were any, as dividends are in Table A3 too.
    let (nature, gross) = if sold > 0.0 {
        ("S", sold)
    } else if paid > 0.0 {
        ("D", paid)
    } else {
        ("N", 0.0)
    };
    let whole = |v: f64| dhan_domain::py_round(v, 0);
    let ours = std::mem::take(&mut account.derived);
    let may = |k: &str, blank: bool| blank || ours.iter().any(|o| o == k);
    let mut filled = Vec::new();
    if may("peak", account.peak == 0.0) {
        account.peak = whole(peak);
        filled.push("peak".to_owned());
    }
    if may("closing", account.closing == 0.0) {
        account.closing = whole(closing);
        filled.push("closing".to_owned());
    }
    if may(
        "gross_paid",
        account.gross_paid == 0.0 && account.nature.is_empty(),
    ) {
        account.gross_paid = whole(gross);
        nature.clone_into(&mut account.nature);
        filled.push("gross_paid".to_owned());
    }
    account.derived = filled;
    format!(
        "{}: highest value Rs {}, Rs {} at the end. These are the shares alone: add any cash kept in the account",
        if account.institution.is_empty() {
            "Your foreign account"
        } else {
            &account.institution
        },
        thousands(account.peak),
        thousands(account.closing)
    )
}

/// Is this Form 16 for this person and this year?
fn form16_mismatches(
    f: &dhan_itr::input::Form16SummaryIn,
    pan: &str,
    fy_label: &str,
) -> Vec<String> {
    let mut issues = Vec::new();
    if !f.employee_pan.is_empty() && !pan.is_empty() && f.employee_pan != upper(pan) {
        issues.push("This Form 16's employee PAN is not the PAN of this return".to_owned());
    }
    if let Some(start) = fy_label.get(..4).and_then(|y| y.parse::<i32>().ok()) {
        let (from, to) = (format!("{start}-04-01"), format!("{}-03-31", start + 1));
        let outside = [&f.period_from, &f.period_to].iter().any(|d| {
            d.as_deref()
                .is_some_and(|d| !d.is_empty() && (d < from.as_str() || d > to.as_str()))
        });
        if outside {
            issues.push(format!("This Form 16 is not for FY {fy_label}"));
        }
    }
    issues
}

/// Another PAN's or year's Form 16 is refused, as the other documents are (owner's decision,
/// migration log item 21; Python only warned and added it).
fn refuse_another(
    f: &dhan_itr::input::Form16SummaryIn,
    pan: &str,
    fy_label: &str,
) -> ServiceResult<()> {
    let wrong = form16_mismatches(f, pan, fy_label);
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(ServiceError::Invalid(wrong.join("; ")))
    }
}

#[allow(clippy::cast_precision_loss)]
fn rupees(paise: i64) -> f64 {
    paise as f64 / 100.0
}

impl<S: Store> ItrService<S> {
    pub fn new(
        store: Arc<S>,
        clock: Arc<dyn Clock>,
        market: Option<Arc<dyn ForeignMarket>>,
        archive: ItrArchive,
    ) -> ItrService<S> {
        ItrService {
            store,
            clock,
            market,
            archive,
        }
    }

    // ── prepare and read ──────────────────────────────────────────────────────

    /// The member's return for the year, made and seeded from their identity and last
    /// year's fixed blocks when there is none.
    ///
    /// # Errors
    /// `Invalid` for a year that is not one; `NotFound` for an unknown member.
    pub fn prepare(&self, member_id: i64, fy_label: &str) -> ServiceResult<Stored<ItrReturn>> {
        let ay_label = fy_to_ay(fy_label).map_err(invalid)?;
        self.store.write(|r| {
            let member = r
                .member(member_id)?
                .ok_or_else(|| ServiceError::NotFound(format!("Member {member_id} not found")))?;
            if let Some(existing) = r.latest_itr_return(member_id, &ay_label)? {
                return Ok(existing);
            }
            let record = r.itr_return_or_new(member_id, fy_label, &ay_label)?;
            let mut inp = parse_input(&json!({
                "member_id": member_id,
                "fy_label": fy_label,
                "ay_label": ay_label,
                "pan": member.row.pan.as_str(),
                "name": member.row.name,
            }))?;
            seed_fixed_blocks(r, &mut inp, member_id, &ay_label)?;
            Ok(r.save_itr_input(record.row.id, &to_json(&inp)?)?)
        })
    }

    /// # Errors
    /// When the store cannot be read.
    pub fn get(&self, id: i64) -> ServiceResult<Option<Stored<ItrReturn>>> {
        self.store.read(|r| Ok(r.itr_return(id)?))
    }

    fn record(&self, id: i64) -> ServiceResult<ItrReturn> {
        Ok(self.get(id)?.ok_or_else(|| not_found(id))?.row)
    }

    /// # Errors
    /// When the store cannot be read.
    pub fn list_for_member(&self, member_id: i64) -> ServiceResult<Vec<Stored<ItrReturn>>> {
        self.store.read(|r| Ok(r.itr_returns(member_id)?))
    }

    /// # Errors
    /// `NotFound` for an unknown return.
    pub fn input(&self, id: i64) -> ServiceResult<ReturnInput> {
        load_input(&self.record(id)?)
    }

    /// The draft as last assembled, or `None` before the first.
    ///
    /// # Errors
    /// `NotFound` for an unknown return.
    pub fn draft(&self, id: i64) -> ServiceResult<Option<Value>> {
        stored_draft(&self.record(id)?)
    }

    // ── filed returns ─────────────────────────────────────────────────────────

    /// Stores an officially filed return and carries its lasting facts forward: it is kept
    /// read-only, its identity and bank details seed later years, and its Schedule CFL
    /// replaces the losses worked out for the years it covers.
    ///
    /// # Errors
    /// `Invalid` for a file that is not a filed return, or one of another PAN.
    pub fn import_filed(
        &self,
        member_id: i64,
        file: &[u8],
    ) -> ServiceResult<(Stored<ItrReturn>, Vec<String>)> {
        let filed = parse_filed_return(file).map_err(invalid)?;
        // A year the app knows, so that no date is out of range later.
        if filed.fy_label.parse::<dhan_domain::Fy>().is_err() {
            // The file's own year is not quoted back.
            return Err(ServiceError::Invalid(
                "This return is for an assessment year the app does not know".into(),
            ));
        }
        let text = std::str::from_utf8(file)
            .map_err(|_| ServiceError::Invalid("The file is not UTF-8 text".into()))?;
        let (record, inp) = self.store.write(|r| {
            let member = r
                .member(member_id)?
                .ok_or_else(|| ServiceError::NotFound(format!("Member {member_id} not found")))?;
            if upper(&filed.pan) != upper(member.row.pan.as_str()) {
                return Err(ServiceError::Invalid(
                    "This return belongs to a different PAN than the selected member".into(),
                ));
            }
            let document = dhan_pytext::py_json_dumps(&filed.document);
            let mut record = r.itr_return_or_new(member_id, &filed.fy_label, &filed.ay_label)?;
            if !filed.revised && record.row.revision != 0 {
                record = r
                    .itr_returns(member_id)?
                    .into_iter()
                    .find(|x| x.row.ay_label == filed.ay_label && x.row.revision == 0)
                    .ok_or_else(|| not_found(record.row.id))?;
            }
            // A return on record as filed is never written over by another file: a revision
            // is added beside it, and a second original is refused. The same file again
            // changes nothing (owner's decision, migration log item 20; Python overwrote the
            // filed one).
            let same = record.row.output_json.as_deref() == Some(document.as_str());
            if record.row.status == "filed" && same {
                // Already on record: nothing is written, so a later revision's losses stay.
                return Ok((record, None));
            }
            if record.row.status == "filed" {
                if !filed.revised {
                    return Err(ServiceError::Conflict(
                        "This year's original return is already on record. A revised return is added beside it; a second original is not.".into(),
                    ));
                }
                // The return on record stays as it was filed.
                record = r.add_revision(&record.row)?;
            }
            let current = to_value(&load_input(&record.row)?)?;
            let mut identity = filed.identity.clone();
            identity.insert("pan".into(), json!(filed.pan));
            let inp = parse_input(&deep_merge(&current, &Value::Object(identity)))?;
            let saved = r.save_itr_filed(record.row.id, &to_json(&inp)?, &document, filed.form)?;
            fill_next_year(r, &inp, member_id, &filed.fy_label)?;
            if r.filed_through(member_id)?.as_deref() == Some(filed.fy_label.as_str()) {
                replace_losses(r, member_id, &filed)?;
            }
            Ok::<_, ServiceError>((saved, Some(inp)))
        })?;
        let Some(inp) = inp else {
            return Ok((record, filed.warnings.clone()));
        };
        let mut warnings = filed.warnings.clone();
        warnings.extend(schema_notes(&filed));
        self.archive
            .save(
                &upper(&filed.pan),
                &filed.ay_label,
                "filed",
                filed.form,
                text,
            )
            .map_err(ServiceError::Failed)?;
        drop(inp);
        Ok((record, warnings))
    }

    /// A copy of a filed return to correct and file again; the filed one stays as it is.
    ///
    /// # Errors
    /// `NotFound` for an unknown return; `Invalid` when the year has no filed return.
    pub fn revise(&self, id: i64) -> ServiceResult<Stored<ItrReturn>> {
        self.store.write(|r| {
            let record = r.itr_return(id)?.ok_or_else(|| not_found(id))?.row;
            let latest = r
                .latest_itr_return(record.member_id, &record.ay_label)?
                .ok_or_else(|| not_found(id))?;
            if latest.row.status != "filed" {
                if latest.row.revision != 0 {
                    return Ok(latest);
                }
                return Err(ServiceError::Invalid(
                    "Only a filed return can be revised. Add the filed JSON first".into(),
                ));
            }
            let mut inp = load_input(&latest.row)?;
            let filed_on = latest
                .row
                .output_json
                .as_deref()
                .map(|o| parse_filed_return(o.as_bytes()).map_err(invalid))
                .transpose()?
                .and_then(|f| f.filed_on)
                .unwrap_or_default();
            let first = if inp.filing.kind == FilingKind::Revised {
                inp.filing.clone()
            } else {
                FilingIn {
                    filed_on,
                    ..FilingIn::default()
                }
            };
            inp.filing = FilingIn {
                kind: FilingKind::Revised,
                receipt_no: first.receipt_no,
                filed_on: first.filed_on,
            };
            let copy = r.add_revision(&latest.row)?;
            Ok(r.save_itr_input(copy.row.id, &to_json(&inp)?)?)
        })
    }

    // ── documents ─────────────────────────────────────────────────────────────

    /// Reads a Form 16 PDF into the return's salary list. The same employer's Form 16 for
    /// the same period replaces the earlier one. Gives the input and what to check.
    ///
    /// # Errors
    /// `NotFound`, `Invalid` for a filed return or a file that cannot be read.
    pub fn attach_form16(&self, id: i64, file: &[u8]) -> ServiceResult<(ReturnInput, Vec<String>)> {
        // Read before the write starts, so a slow file holds nothing up.
        let parsed = pdf_text(file)
            .and_then(|text| parse_form16_text(&text))
            // The reason can quote a figure of the file: not sent back.
            .map_err(|_| ServiceError::Invalid("Could not read this Form 16 PDF".into()));
        self.store.write(|r| {
            let record = r.itr_return(id)?.ok_or_else(|| not_found(id))?.row;
            require_editable(&record)?;
            let mut summary = parsed?;
            let mut current = load_input(&record)?;
            let pan = if current.pan.is_empty() {
                r.member(record.member_id)?
                    .map_or_else(String::new, |m| m.row.pan.as_str().to_owned())
            } else {
                current.pan.clone()
            };
            refuse_another(&summary, &pan, &record.fy_label)?;
            if summary.basic_salary.is_none() {
                // Not every Form 16 states it: what was typed stays.
                summary.basic_salary = current
                    .salary
                    .iter()
                    .find(|f| f.employer_tan == summary.employer_tan && f.basic_salary.is_some())
                    .and_then(|f| f.basic_salary);
            }
            current.salary.retain(|f| {
                f.source != Form16Source::Prefill || f.employer_tan != summary.employer_tan
            });
            let key = |f: &dhan_itr::input::Form16SummaryIn| {
                (
                    f.employer_tan.clone(),
                    f.period_from.clone(),
                    f.period_to.clone(),
                )
            };
            let warnings = summary.warnings.clone();
            match current.salary.iter().position(|f| key(f) == key(&summary)) {
                Some(i) => current.salary[i] = summary,
                None => current.salary.push(summary),
            }
            recall_employers(&mut current);
            r.save_itr_input(id, &to_json(&current)?)?;
            Ok((current, warnings))
        })
    }

    /// Fills the return from a Form 26AS, an AIS or a challan receipt PDF.
    ///
    /// # Errors
    /// `NotFound`; `Invalid` for a filed return, a file that cannot be read, or one of
    /// another PAN or year.
    pub fn attach_tax_statement(
        &self,
        id: i64,
        file: &[u8],
    ) -> ServiceResult<(ReturnInput, Vec<String>)> {
        let statement = parse_tax_statement(file).map_err(|e| {
            // The app's own reasons are shown; one that quotes the file's text is not.
            let said = e.to_string();
            ServiceError::Invalid(if said.contains('\'') {
                "A figure in this statement could not be read".into()
            } else {
                said
            })
        })?;
        self.store.write(|r| {
            let record = r.itr_return(id)?.ok_or_else(|| not_found(id))?.row;
            require_editable(&record)?;
            let mut current = load_input(&record)?;
            if statement.pan() != upper(strip(&current.pan)) {
                return Err(ServiceError::Invalid(
                    "This document belongs to a different PAN than this return".into(),
                ));
            }
            if statement.fy_label() != record.fy_label {
                return Err(ServiceError::Invalid(format!(
                    "This document is not for FY {}",
                    record.fy_label
                )));
            }
            let warnings = match &statement {
                TaxStatement::Form26As(s) => merge_26as(&mut current, s),
                TaxStatement::Ais(s) => {
                    let mut w = merge_ais(&mut current, s);
                    w.extend(portfolio_notes(r, &record, s.dividends, s.sales)?);
                    w
                }
                TaxStatement::Challan(s) => {
                    merge_challan(&mut current, s);
                    Vec::new()
                }
            };
            r.save_itr_input(id, &to_json(&current)?)?;
            Ok((current, warnings))
        })
    }

    /// Fills the return's blanks from the department's pre-filled file, and keeps its
    /// figures to compare.
    ///
    /// # Errors
    /// `NotFound`; `Invalid` for a filed return, a file that cannot be read, or one of
    /// another PAN or year.
    pub fn attach_prefill(
        &self,
        id: i64,
        file: &[u8],
    ) -> ServiceResult<(ReturnInput, Vec<String>)> {
        let file = parse_prefill(file).map_err(invalid)?;
        self.store.write(|r| {
            let record = r.itr_return(id)?.ok_or_else(|| not_found(id))?.row;
            require_editable(&record)?;
            let mut current = load_input(&record)?;
            if file.pan != upper(strip(&current.pan)) {
                return Err(ServiceError::Invalid(
                    "This file belongs to a different PAN than this return".into(),
                ));
            }
            if let Some(problem) = wrong_year(&file, &record.ay_label).map_err(invalid)? {
                return Err(ServiceError::Invalid(problem));
            }
            recall_employers(&mut current);
            let mut notes = merge_prefill(&mut current, &file);
            if file.ay_label.is_none() {
                notes.push(format!(
                    "The file does not say which year it is for: make sure it is assessment year {}",
                    record.ay_label
                ));
            }
            recall_employers(&mut current);
            r.save_itr_input(id, &to_json(&current)?)?;
            Ok((current, notes))
        })
    }

    /// Decides about one figure that differs from the department's.
    ///
    /// # Errors
    /// `NotFound` for an unknown return or figure; `Invalid` for a decision that cannot be
    /// taken.
    pub fn settle_difference(
        &self,
        id: i64,
        key: &str,
        using: &str,
        amount: Option<f64>,
        reason: &str,
    ) -> ServiceResult<ReturnInput> {
        let record = self.record(id)?;
        require_editable(&record)?;
        let mut inp = load_input(&record)?;
        let draft = self.build_draft(&record, &inp)?;
        let row = draft
            .comparison
            .iter()
            .find(|r| r.key == key)
            .ok_or_else(|| {
                // The key sent is not quoted back.
                ServiceError::NotFound("There is nothing to compare for that figure".into())
            })?;
        let using = match using {
            "ours" => Use::Ours,
            "theirs" => Use::Theirs,
            "typed" => Use::Typed,
            _ => return Err(ServiceError::Invalid("Choose ours, theirs or typed".into())),
        };
        settle(&mut inp, row, using, amount, reason, draft.bond_interest).map_err(invalid)?;
        let text = to_json(&inp)?;
        self.save_input_if_editable(id, &text)?;
        Ok(inp)
    }

    // ── assemble ──────────────────────────────────────────────────────────────

    /// Builds the draft from the portfolio's gains and the return's input, and keeps it.
    ///
    /// # Errors
    /// `NotFound`; `Invalid` for a filed return or a draft that cannot be built.
    pub fn assemble(&self, id: i64) -> ServiceResult<ReturnDraft> {
        let record = self.record(id)?;
        require_editable(&record)?;
        let draft = self.build_draft(&record, &load_input(&record)?)?;
        let text = to_json(&draft)?;
        self.store.write(|r| {
            // Filed since it was read: it stays as filed.
            require_editable(&r.itr_return(id)?.ok_or_else(|| not_found(id))?.row)?;
            Ok::<_, ServiceError>(r.save_itr_draft(id, &text, Some(draft.form))?)
        })?;
        Ok(draft)
    }

    /// Saves an input worked out outside the write, unless the return was filed meanwhile.
    fn save_input_if_editable(&self, id: i64, text: &str) -> ServiceResult<()> {
        self.store.write(|r| {
            require_editable(&r.itr_return(id)?.ok_or_else(|| not_found(id))?.row)?;
            r.save_itr_input(id, text)?;
            Ok(())
        })
    }

    pub(crate) fn build_draft(
        &self,
        record: &ItrReturn,
        inp: &ReturnInput,
    ) -> ServiceResult<ReturnDraft> {
        let tax = TaxService::new(Arc::clone(&self.store), Arc::clone(&self.clock))
            .summary(&record.fy_label, Some(record.member_id))?;
        let summary: DraftSummary = serde_json::from_value(to_value(&tax)?)
            .map_err(|e| ServiceError::Unworkable(e.to_string()))?;
        let holdings = self.foreign_holdings(record.member_id, &record.fy_label)?;
        let portfolio = self
            .store
            .read(|r| portfolio_facts(r, record.member_id, &record.fy_label))?;
        let mut draft = assemble_draft(
            inp,
            &summary,
            &holdings,
            &portfolio.facts,
            FxRates::bundled(),
        )
        .map_err(|e| match e {
            // For example a foreign amount that needs a TT buying rate the table lacks.
            ItrError::Refused(m) => {
                ServiceError::Invalid(format!("Cannot assemble the draft: {m}"))
            }
            rules @ ItrError::Rules(_) => invalid(rules),
        })?;
        // Outstanding taxpayer details stop generation, never a draft.
        draft.blockers.extend(identity::missing_facts(inp));
        let due = due_date(&record.ay_label);
        let stops = filing::problems(inp, due);
        draft.blockers.extend(stops.iter().cloned());
        draft.warnings.extend(stops);
        draft.warnings.extend(filing::notes(
            inp,
            due,
            self.clock.today(),
            self.first_regime(record)?,
        ));
        Ok(draft)
    }

    /// The regime of the filed return this one revises, when it is on record.
    fn first_regime(&self, record: &ItrReturn) -> ServiceResult<Option<Regime>> {
        let earlier: Vec<Stored<ItrReturn>> = self
            .list_for_member(record.member_id)?
            .into_iter()
            .filter(|r| r.row.ay_label == record.ay_label && r.row.revision < record.revision)
            .collect();
        earlier
            .last()
            .map(|r| load_input(&r.row).map(|i| i.regime))
            .transpose()
    }

    /// What is still missing, without saving or stopping anything.
    ///
    /// # Errors
    /// `NotFound`; `Invalid` for a filed return.
    pub fn readiness(&self, id: i64) -> ServiceResult<Readiness> {
        let record = self.record(id)?;
        require_editable(&record)?;
        let inp = load_input(&record)?;
        let portfolio = self
            .store
            .read(|r| portfolio_facts(r, record.member_id, &record.fy_label))?;
        let mut missing = Vec::new();
        if inp.salary.is_empty()
            && (!inp.employers.is_empty() || portfolio.facts.vests != 0.0 || portfolio.vested)
        {
            missing.push("Attach the Form 16: this PAN has had an employer".to_owned());
        }
        let mut suggestions = Vec::new();
        if inp.prefill.is_none() {
            suggestions.push(
                "Add the department's pre-filled file: it fills in most of the return, brings the losses to carry \
                 forward, and shows where your figures differ from theirs"
                    .to_owned(),
            );
        }
        match self.build_draft(&record, &inp) {
            Ok(draft) => missing.extend(draft.blockers),
            Err(ServiceError::Invalid(m)) => missing.push(m),
            Err(other) => return Err(other),
        }
        Ok(Readiness {
            ready: missing.is_empty(),
            missing,
            suggestions,
            sold: portfolio.sold,
        })
    }

    /// Foreign shares held in the Schedule FA window, sold or not.
    fn foreign_holdings(
        &self,
        member_id: i64,
        fy_label: &str,
    ) -> ServiceResult<Vec<ForeignHolding>> {
        self.store.read(|r| {
            let mut found = Vec::new();
            let assets = r.assets(&AssetFilter {
                member_ids: Some(vec![member_id]),
                ..AssetFilter::default()
            })?;
            for a in assets {
                let a = a.row;
                if !FOREIGN_ASSET_TYPES.contains(&a.asset_type.as_str()) {
                    continue;
                }
                let txns: Vec<Txn> = r.txns_of_asset(a.id)?.into_iter().map(|t| t.row).collect();
                if let Some(h) =
                    detect_foreign_holding(a.id, &a.name, a.identifier.as_deref(), &txns, fy_label)
                        .map_err(|e| ServiceError::Unworkable(e.to_string()))?
                {
                    found.push(h);
                }
            }
            Ok(found)
        })
    }

    /// Works out Schedule FA's peak and closing values from prices and SBI rates. Fills
    /// blanks, and replaces what an earlier run filled; typed values stay.
    ///
    /// # Errors
    /// `NotFound`; `Invalid` for a filed return, a year not yet over, or rates that cannot
    /// be read; `Failed` without market data.
    #[allow(clippy::too_many_lines)] // one pass over the holdings, as Python's
    pub fn fill_foreign_values(&self, id: i64) -> ServiceResult<(ReturnInput, Vec<String>)> {
        let Some(market) = self.market.as_ref() else {
            return Err(ServiceError::Failed(
                "Foreign prices are not available".into(),
            ));
        };
        let record = self.record(id)?;
        require_editable(&record)?;
        let (start, end) = calendar_year_window(&record.fy_label).ok_or_else(|| {
            ServiceError::Invalid(format!("Invalid year label {}", py_repr(&record.fy_label)))
        })?;
        if self.clock.today() <= end {
            return Err(ServiceError::Invalid(format!(
                "Schedule FA needs the value on 31 December {}, which has not passed yet",
                end.year()
            )));
        }
        let holdings = self.foreign_holdings(record.member_id, &record.fy_label)?;
        let mut inp = load_input(&record)?;
        if holdings.is_empty() {
            return Ok((
                inp,
                vec![format!("No foreign shares were held in {}", end.year())],
            ));
        }
        let rates: Vec<(Date, f64)> = market
            .usd_rates()
            .map_err(ServiceError::Invalid)?
            .into_iter()
            .collect();
        let txns: BTreeMap<i64, Vec<Txn>> = self.store.read(|r| {
            holdings
                .iter()
                .map(|h| {
                    Ok((
                        h.asset_id,
                        r.txns_of_asset(h.asset_id)?
                            .into_iter()
                            .map(|t| t.row)
                            .collect(),
                    ))
                })
                .collect::<ServiceResult<_>>()
        })?;
        let mut notes = Vec::new();
        let rows = &mut inp.foreign.fa_asset_overrides;
        let mut together: BTreeMap<Date, f64> = BTreeMap::new();
        let mut all_lots: Vec<LotValue> = Vec::new();
        let mut complete = true;
        for h in &holdings {
            let matches: Vec<usize> = (0..rows.len())
                .filter(|i| describes(&rows[*i], h))
                .collect();
            let foreign_currency = matches.iter().any(|i| {
                let c = rows[*i]
                    .get("currency")
                    .filter(|v| truthy(v))
                    .map_or_else(|| "INR".to_owned(), py_str);
                upper(&c) != "INR"
            });
            // Rows of an earlier run name their lots; several others are the person's own.
            let lots_known = matches.iter().all(|i| rows[*i].contains_key("lot"));
            if (matches.len() > 1 && !lots_known) || foreign_currency {
                complete = false;
                notes.push(format!("{}: left as you entered it", h.name));
                continue;
            }
            // Only a ticker goes to the price feed, never a name the user typed.
            let ticker = !h.identifier.is_empty()
                && h.identifier.len() <= 12
                && h.identifier.bytes().all(|b| {
                    b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'.' || b == b'-'
                });
            if !ticker {
                complete = false;
                notes.push(format!(
                    "{}: no ticker to price it by, so enter its values",
                    h.name
                ));
                continue;
            }
            let symbol = &h.identifier;
            let failed = |e: String| format!("{}: {e}. Enter its values by hand", h.name);
            let history = match market.history(symbol, start) {
                Ok(h) => h,
                Err(e) => {
                    complete = false;
                    notes.push(failed(e));
                    continue;
                }
            };
            let of_year = &txns[&h.asset_id];
            let valued = value_holding(of_year, &record.fy_label, &history, &rates)
                .and_then(|v| Ok((v, value_lots(of_year, &record.fy_label, &history, &rates)?)));
            let (value, valued) = match valued {
                Ok(v) => v,
                Err(e) => {
                    complete = false;
                    notes.push(failed(e.to_string()));
                    continue;
                }
            };
            // Python's note fails for a year without a peak, and nothing is saved.
            let Some(peak_on) = value.peak_on else {
                return Err(ServiceError::Unworkable(format!(
                    "{}: no price was found for the year",
                    h.name
                )));
            };
            match matches[..] {
                // One row with the person's own figures stays one row for the whole holding.
                [only] if !lots_known && typed_figures(&rows[only]) => {
                    let figures = [
                        ("peak", whole(value.peak_inr)),
                        ("closing", whole(value.closing_inr)),
                        ("gross_paid", whole(value.dividends_inr)),
                    ];
                    fill_fa_row(&mut rows[only], h, &history, &figures);
                }
                _ => fill_lot_rows(rows, &matches, h, &history, &valued.lots),
            }
            for (day, v) in &valued.days {
                *together.entry(*day).or_insert(0.0) += v;
            }
            all_lots.extend(valued.lots);
            notes.push(format!(
                "{}: peak Rs {} on {}, closing Rs {}",
                h.name,
                thousands(value.peak_inr),
                peak_on.strftime("%d %b %Y"),
                thousands(value.closing_inr)
            ));
            if value.dividends_inr != 0.0 {
                notes.push(format!(
                    "{}: about Rs {} of dividends in {}. They are taxable: enter the financial year's foreign \
                     dividends from your broker's statement",
                    h.name,
                    thousands(value.dividends_inr),
                    end.year()
                ));
            }
        }
        notes.push(fill_foreign_account(
            &mut inp.foreign_accounts,
            &together,
            &all_lots,
            complete,
        ));
        let text = to_json(&inp)?;
        self.save_input_if_editable(id, &text)?;
        Ok((inp, notes))
    }

    // ── losses and edits ──────────────────────────────────────────────────────

    /// Keeps this year's unabsorbed losses as carry-forwards: each (member, year, type) is
    /// replaced with the draft's loss, or removed when there is none, so generating again
    /// never doubles a loss.
    ///
    /// # Errors
    /// `NotFound`; when the store cannot be written.
    pub fn write_back_carryforwards(&self, id: i64, filed_on: Option<Date>) -> ServiceResult<()> {
        let record = self.record(id)?;
        let Some(draft) = stored_draft(&record)? else {
            return Ok(());
        };
        let created = draft
            .pointer("/carryforward/created_this_year")
            .cloned()
            .filter(truthy)
            .unwrap_or_else(|| json!({}));
        let start: i32 = record
            .fy_label
            .split('-')
            .next()
            .and_then(|y| y.parse().ok())
            .ok_or_else(|| {
                ServiceError::Invalid(format!("Invalid year label {}", record.fy_label))
            })?;
        let expires = format!("{}-{:02}", start + 8, (start + 9) % 100);
        let filed = filed_on.unwrap_or_else(|| self.clock.today()).to_string();
        self.store.write(|r| {
            if record.fy_label.as_str()
                <= r.filed_through(record.member_id)?
                    .unwrap_or_default()
                    .as_str()
            {
                return Ok(()); // a filed return already settled this year's losses
            }
            for (loss_type, key) in [(LossType::Stcl, "stcl"), (LossType::Ltcl, "ltcl")] {
                let amount = created
                    .get(key)
                    .filter(|v| truthy(v))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                if amount > 0.0 {
                    r.set_loss(
                        record.member_id,
                        &record.fy_label,
                        loss_type,
                        amount,
                        &expires,
                        Some(&filed),
                    )?;
                } else {
                    r.delete_loss(record.member_id, &record.fy_label, loss_type)?;
                }
            }
            Ok::<_, ServiceError>(())
        })
    }

    /// Lays `patch` over the stored input and keeps it.
    ///
    /// # Errors
    /// `NotFound`; `Invalid` for a filed return or an input the patch makes invalid.
    pub fn update_input(&self, id: i64, patch: &Value) -> ServiceResult<ReturnInput> {
        self.store.write(|r| {
            let record = r.itr_return(id)?.ok_or_else(|| not_found(id))?.row;
            require_editable(&record)?;
            let current = match record.input_json.as_deref() {
                Some(text) if !text.is_empty() => {
                    serde_json::from_str(text).map_err(|e| unreadable(&e))?
                }
                _ => json!({
                    "member_id": record.member_id,
                    "fy_label": record.fy_label,
                    "ay_label": record.ay_label,
                }),
            };
            let mut merged = deep_merge(&current, patch);
            // Which return this is stays as it is (Python let a patch change it).
            merged["member_id"] = json!(record.member_id);
            merged["fy_label"] = json!(record.fy_label);
            merged["ay_label"] = json!(record.ay_label);
            let mut merged = parse_input(&merged)?;
            // The PAN decides whose documents the return takes, so it is the member's own.
            if let Some(member) = r.member(record.member_id)?
                && !merged.pan.is_empty()
                && upper(strip(&merged.pan)) != member.row.pan.as_str()
            {
                return Err(ServiceError::Invalid(
                    "The PAN of a return is its member's: change it on the member".into(),
                ));
            }
            recall_employers(&mut merged);
            r.save_itr_input(id, &to_json(&merged)?)?;
            Ok(merged)
        })
    }
}

/// The draft as last kept.
pub(crate) fn stored_draft(record: &ItrReturn) -> ServiceResult<Option<Value>> {
    record
        .draft_json
        .as_deref()
        .filter(|d| !d.is_empty())
        .map(|d| {
            serde_json::from_str(d).map_err(|e| {
                ServiceError::Unworkable(format!("The stored draft cannot be read: {e}"))
            })
        })
        .transpose()
}

/// Copy the blocks that carry over from the previous year's return into this one.
fn seed_fixed_blocks(
    r: &mut dyn Repos,
    inp: &mut ReturnInput,
    member_id: i64,
    ay_label: &str,
) -> ServiceResult<()> {
    // The previous assessment year shares the label of the previous financial year.
    let prior_ay = ay_to_fy(ay_label).map_err(invalid)?;
    let Some(prior) = r.latest_itr_return(member_id, &prior_ay)? else {
        return Ok(());
    };
    let Some(text) = prior.row.input_json.as_deref().filter(|t| !t.is_empty()) else {
        return Ok(());
    };
    // A stored input that cannot be read does not stop a new year.
    let Ok(prior_input) = serde_json::from_str::<ReturnInput>(text) else {
        return Ok(());
    };
    let prior_v = to_value(&prior_input)?;
    let mut v = to_value(&*inp)?;
    for block in SEED_BLOCKS {
        v[block] = prior_v[block].clone();
    }
    if let Some(al) = v["assets_liabilities"].as_object_mut() {
        // That year's only.
        al.insert("savings".into(), Value::Null);
        al.insert("typed".into(), json!([]));
    }
    *inp = parse_input(&v)?;
    inp.foreign_accounts = accounts_of_another_year(&prior_input);
    Ok(())
}

/// The foreign accounts of another year's return, without that year's figures.
fn accounts_of_another_year(prior: &ReturnInput) -> Vec<ForeignAccountIn> {
    prior
        .foreign_accounts
        .iter()
        .map(ForeignAccountIn::another_year)
        .collect()
}

/// Fills the blanks of a next-year return opened before the filed one was added.
fn fill_next_year(
    r: &mut dyn Repos,
    filed: &ReturnInput,
    member_id: i64,
    fy_label: &str,
) -> ServiceResult<()> {
    let next_ay = fy_to_ay(&fy_to_ay(fy_label).map_err(invalid)?).map_err(invalid)?;
    let Some(next) = r.latest_itr_return(member_id, &next_ay)? else {
        return Ok(());
    };
    if next.row.status == "filed" {
        return Ok(());
    }
    let filed_v = to_value(filed)?;
    let source: Map<String, Value> = SEED_BLOCKS
        .iter()
        .filter_map(|b| filed_v.get(*b).map(|v| ((*b).to_owned(), v.clone())))
        .collect();
    let Value::Object(base) = to_value(&load_input(&next.row)?)? else {
        return Ok(());
    };
    let mut merged = parse_input(&Value::Object(fill_blanks(&base, &source)))?;
    if merged.foreign_accounts.is_empty() {
        merged.foreign_accounts = accounts_of_another_year(filed);
    }
    r.save_itr_input(next.row.id, &to_json(&merged)?)?;
    Ok(())
}

fn replace_losses(r: &mut dyn Repos, member_id: i64, filed: &FiledReturn) -> ServiceResult<()> {
    for row in r.losses(member_id)? {
        if row.row.fy_label <= filed.fy_label {
            r.delete_loss(member_id, &row.row.fy_label, row.row.loss_type)?;
        }
    }
    for loss in &filed.losses {
        let loss_type = match loss.loss_type {
            dhan_itr::input::LossType::Stcl => LossType::Stcl,
            dhan_itr::input::LossType::Ltcl => LossType::Ltcl,
        };
        r.set_loss(
            member_id,
            &loss.fy_label,
            loss_type,
            loss.remaining,
            &loss.expires_fy_label,
            loss.date_of_filing.as_deref(),
        )?;
    }
    Ok(())
}

/// Notes a file unlike the official format: the places only, since its values are personal.
fn schema_notes(filed: &FiledReturn) -> Vec<String> {
    let Ok(ay) = filed.ay_label.parse() else {
        return Vec::new();
    };
    let form = format!("ITR-{}", filed.form.chars().last().unwrap_or('2'));
    // An older year, whose format is not bundled, is not checked.
    let Ok(report) = dhan_itr::validation::validate_itr_json(&filed.document, ay, &form) else {
        return Vec::new();
    };
    let mut places: Vec<String> = report
        .issues
        .iter()
        .filter(|i| i.rule == "schema")
        .map(|i| {
            if i.path.matches('/').count() > 1 {
                i.path.split('/').nth(2).unwrap_or_default().to_owned()
            } else {
                i.path.clone()
            }
        })
        .collect();
    places.sort();
    places.dedup();
    if places.is_empty() {
        return Vec::new();
    }
    vec![format!(
        "The file does not fully match the official format; check it is the filed one. Differs in: {}",
        places.join(", ")
    )]
}

/// Where the AIS and the portfolio disagree. Either one may be wrong.
fn portfolio_notes(
    r: &mut dyn Repos,
    record: &ItrReturn,
    ais_dividends: f64,
    ais_sales: f64,
) -> ServiceResult<Vec<String>> {
    let year: i16 = record
        .fy_label
        .get(..4)
        .and_then(|y| y.parse().ok())
        .ok_or_else(|| ServiceError::Invalid(format!("Invalid year label {}", record.fy_label)))?;
    let bad_year = || ServiceError::Invalid(format!("Invalid year label {}", record.fy_label));
    let start = Date::new(year, 4, 1).map_err(|_| bad_year())?;
    let end =
        Date::new(year.checked_add(1).ok_or_else(bad_year)?, 3, 31).map_err(|_| bad_year())?;
    let mut sold = 0.0;
    let mut dividends: IndexMap<String, f64> = IndexMap::new();
    let assets = r.assets(&AssetFilter {
        member_ids: Some(vec![record.member_id]),
        ..AssetFilter::default()
    })?;
    for a in assets {
        let a = a.row;
        if !matches!(
            a.asset_type,
            AssetType::StockIn | AssetType::Mf | AssetType::Gold | AssetType::Sgb
        ) {
            continue;
        }
        for t in r.txns_of_asset(a.id)? {
            let t = t.row;
            if !(start <= t.date && t.date <= end) {
                continue;
            }
            if matches!(
                t.kind,
                TxnType::Sell | TxnType::Redemption | TxnType::SwitchOut
            ) {
                sold += rupees(t.amount.0);
            } else if t.kind == TxnType::Dividend {
                *dividends.entry(a.name.clone()).or_insert(0.0) += rupees(t.amount.0);
            }
        }
    }
    let mut notes = Vec::new();
    let own = py_sum(dividends.values().copied());
    if own != 0.0 && (own - ais_dividends).abs() > 1.0 {
        let each: Vec<String> = dividends
            .iter()
            .map(|(name, v)| format!("{name} Rs {}", thousands(*v)))
            .collect();
        notes.push(format!(
            "The AIS reports Rs {} of dividends but your portfolio has Rs {}. Either may be wrong. Your portfolio's: {}",
            thousands(ais_dividends),
            thousands(own),
            each.join(", ")
        ));
    }
    if ais_sales == 0.0 && sold == 0.0 {
        return Ok(notes);
    }
    // Charges and rounding differ slightly between the two.
    if (ais_sales - sold).abs() <= f64::max(100.0, 0.005 * ais_sales) {
        notes.push(format!(
            "Share and fund sales of Rs {} in the AIS match your portfolio",
            thousands(ais_sales)
        ));
        return Ok(notes);
    }
    notes.push(format!(
        "The AIS reports Rs {} of share and fund sales but your portfolio has Rs {}: check which one is right",
        thousands(ais_sales),
        thousands(sold)
    ));
    Ok(notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_pans_or_years_form_16_is_refused() {
        let text = include_str!("../../../../tools/parity/reference/statements/form16_sample.txt");
        let f = parse_form16_text(text).expect("read");
        assert!(refuse_another(&f, "ABCDE1234F", "2025-26").is_ok());
        assert!(refuse_another(&f, "abcde1234f", "2025-26").is_ok());
        let pan = refuse_another(&f, "ABCPE1234F", "2025-26").unwrap_err();
        assert!(
            pan.to_string().contains("not the PAN of this return"),
            "{pan}"
        );
        let year = refuse_another(&f, "ABCDE1234F", "2024-25").unwrap_err();
        assert!(year.to_string().contains("not for FY 2024-25"), "{year}");
    }

    #[test]
    fn merges_lay_patches_over_and_fill_only_blanks() {
        let base = json!({"a": {"b": 1, "c": ""}, "d": [1], "e": 0});
        assert_eq!(
            deep_merge(&base, &json!({"a": {"c": "x"}, "d": [], "f": null})),
            json!({"a": {"b": 1, "c": "x"}, "d": [], "e": 0, "f": null})
        );
        let filled = fill_blanks(
            base.as_object().expect("object"),
            json!({"a": {"b": 2, "c": "y"}, "d": [2], "e": 5, "g": true})
                .as_object()
                .expect("object"),
        );
        assert_eq!(
            Value::Object(filled),
            json!({"a": {"b": 1, "c": "y"}, "d": [1], "e": 5, "g": true})
        );
    }

    #[test]
    fn an_employers_address_is_remembered_by_tan() {
        let mut inp: ReturnInput = parse_input(&json!({
            "member_id": 1, "fy_label": "2025-26", "ay_label": "2026-27",
            "employers": [{"tan": "ABCD12345E", "address": "1 Sample Street", "city": "Pune", "state_code": "19", "pin": 411001}],
            "salary": [
                {"employer_tan": " abcd12345e "},
                {"employer_tan": "WXYZ12345E", "employer_address": "2 Sample Road"},
                {"employer_tan": ""},
            ],
        }))
        .expect("input");
        recall_employers(&mut inp);
        assert_eq!(inp.salary[0].employer_address, "1 Sample Street");
        assert_eq!(inp.salary[0].employer_pin, Some(411_001));
        let tans: Vec<&str> = inp.employers.iter().map(|e| e.tan.as_str()).collect();
        assert_eq!(tans, ["ABCD12345E", "WXYZ12345E"]);
    }

    #[test]
    fn a_form16_of_another_person_or_year_is_pointed_out() {
        let f = dhan_itr::input::Form16SummaryIn {
            employee_pan: "ABCPE1234F".into(),
            period_from: Some("2024-04-01".into()),
            period_to: Some("2025-03-31".into()),
            ..Default::default()
        };
        assert_eq!(
            form16_mismatches(&f, "abcpe1234f", "2024-25"),
            Vec::<String>::new()
        );
        assert_eq!(
            form16_mismatches(&f, "ABCPX1234F", "2025-26"),
            [
                "This Form 16's employee PAN is not the PAN of this return",
                "This Form 16 is not for FY 2025-26"
            ]
        );
    }
}
