//! Reads an ITR-1 or ITR-2 file as it was filed. Ported from
//! `app/engine/itr/filed_return.py`.
//!
//! Only what outlives the year is taken: identity, contacts, bank accounts and the losses
//! carried forward. Income, gains and tax credits belong to the filed year. Messages never
//! quote the file's values, which are personal.

use serde_json::{Map, Value, json};

use crate::al::{self, truthy};
use crate::cfl::{BLOCK_KEYS, MAX_CARRY_YEARS};
use crate::error::ItrError;
use crate::input::{AccountStatus, LossType};
use crate::labels::{ay_to_fy, year_label};
use crate::rounding::AMOUNT_LIMIT;
use crate::text::py_str;
use dhan_pytext as pytext;

/// The largest file read: a filed return is well under a megabyte.
pub const MAX_FILED_BYTES: usize = 2 * 1024 * 1024;

/// What a year's return left of one loss.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct FiledLoss {
    pub fy_label: String,
    pub loss_type: LossType,
    /// Still available after this return.
    pub remaining: f64,
    pub date_of_filing: Option<String>,
    pub expires_fy_label: String,
}

/// A return as filed.
#[derive(Clone, PartialEq)]
pub struct FiledReturn {
    /// `ITR1` or `ITR2`.
    pub form: &'static str,
    pub ay_label: String,
    pub fy_label: String,
    pub pan: String,
    /// The file as it was read.
    pub document: Value,
    /// A partial return input: name, address, bank accounts, employers.
    pub identity: Map<String, Value>,
    pub losses: Vec<FiledLoss>,
    pub filed_on: Option<String>,
    /// Filed under s.139(5), revising an earlier return.
    pub revised: bool,
    pub warnings: Vec<String>,
}

shown_in_debug! {
    FiledReturn { form, ay_label, fy_label, losses, revised, warnings }
}

fn refused(message: &str) -> ItrError {
    ItrError::Refused(message.into())
}

/// Parts of the file are missing or of the wrong kind.
fn malformed() -> ItrError {
    refused("Could not read this return: parts of it are missing or malformed")
}

type Read<T> = Result<T, ItrError>;

/// Reads a filed ITR-1 or ITR-2 JSON file.
pub fn parse_filed_return(raw: &[u8]) -> Read<FiledReturn> {
    let not_json = || refused("This file is not valid JSON. Choose the .json file, not the PDF");
    if raw.len() > MAX_FILED_BYTES {
        return Err(refused("This file is too large to be a return"));
    }
    let text = crate::prefill::decode(raw).ok_or_else(not_json)?;
    let doc: Value = serde_json::from_str(&text).map_err(|_| not_json())?;
    let itr = doc
        .get("ITR")
        .and_then(Value::as_object)
        .filter(|m| !m.is_empty())
        .ok_or_else(|| refused("This is not an ITR JSON file"))?;
    let form = ["ITR1", "ITR2"]
        .into_iter()
        .find(|f| itr.get(*f).is_some_and(Value::is_object))
        .ok_or_else(|| refused("Only ITR-1 and ITR-2 returns can be imported"))?;
    let body = &itr[form];

    let year = whole(
        body.get(format!("Form_{form}"))
            .and_then(|f| f.get("AssessmentYear")),
    )?;
    // Far beyond any year, and far within what the arithmetic below can hold.
    if year.unsigned_abs() > 1_000_000_000_000 {
        return Err(malformed());
    }
    let ay_label = year_label(year);
    let fy_label = ay_to_fy(&ay_label).map_err(|_| malformed())?;
    let mut warnings = Vec::new();
    let mut facts = identity(body, form)?;
    facts.insert("employers".into(), employers(body)?.into());
    if let Some(found) = body.get("ScheduleAL").filter(|v| truthy(v)) {
        // Python reads it with `.get` throughout, and fails on a part of another kind.
        dict_or_empty(found.get("MovableAsset"))?;
        for home in rows(object(found)?.get("ImmovableDetails"))? {
            dict_or_empty(home.get("AddressAL"))?;
        }
        facts.insert(
            "assets_liabilities".into(),
            al::from_filed(found, &fy_label).into(),
        );
    }
    let accounts = foreign_accounts(body);
    if !accounts.is_empty() {
        facts.insert("foreign_accounts".into(), accounts.into());
    }
    let pan = personal(body, form)?
        .get("PAN")
        .and_then(Value::as_str)
        .ok_or_else(malformed)?
        .to_owned();
    let filed_on = filed_on(body)?;
    let losses = losses(
        dict_or_empty(body.get("ScheduleCFL"))?,
        year,
        filed_on.as_deref(),
        &mut warnings,
    )?;
    let revised = status(body, form)?
        .get("ReturnFileSec")
        .and_then(Value::as_f64)
        // Exactly 17, as Python's `== 17` (17.0 too).
        .is_some_and(|s| (s - 17.0).abs() == 0.0);
    Ok(FiledReturn {
        form,
        ay_label,
        fy_label,
        pan,
        document: doc,
        identity: facts,
        losses,
        filed_on,
        revised,
        warnings,
    })
}

/// The accounts of Table A2, so the next year's return need not ask for them. Python did not
/// read them, so one that cannot be read is left out and never refuses the file.
fn foreign_accounts(body: &Value) -> Vec<Value> {
    body.pointer("/ScheduleFA/DtlsForeignCustodialAcc")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .map(|a| {
            let status = a
                .get("Status")
                .filter(|s| serde_json::from_value::<AccountStatus>((*s).clone()).is_ok());
            json!({
                "country": text_of(a, "CountryName"),
                "institution": text_of(a, "FinancialInstName"),
                "address": text_of(a, "FinancialInstAddress"),
                "zip_code": text_of(a, "ZipCode"),
                "account_number": text_of(a, "AccountNumber"),
                "status": status.cloned().unwrap_or_else(|| "OWNER".into()),
                "opened": text_of(a, "AccOpenDate"),
                "peak": amount_of(a, "PeakBalanceDuringPeriod"),
                "closing": amount_of(a, "ClosingBalance"),
                "gross_paid": amount_of(a, "GrossAmtPaidCredited"),
                "nature": text_of(a, "NatureOfAmount"),
            })
        })
        .collect()
}

fn text_of(row: &Map<String, Value>, key: &str) -> String {
    row.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn amount_of(row: &Map<String, Value>, key: &str) -> f64 {
    row.get(key)
        .and_then(Value::as_f64)
        .filter(|v| (0.0..=AMOUNT_LIMIT).contains(v))
        .unwrap_or(0.0)
}

/// Python's `int()` of a value read from the file.
fn whole(v: Option<&Value>) -> Read<i128> {
    match v.ok_or_else(malformed)? {
        Value::Number(n) => n
            .as_i64()
            .map(i128::from)
            .or_else(|| n.as_u64().map(i128::from))
            .or_else(|| {
                #[allow(clippy::cast_possible_truncation)] // a year, or refused just after
                n.as_f64()
                    .filter(|f| f.abs() < 1e30)
                    .map(|f| f.trunc() as i128)
            })
            .ok_or_else(malformed),
        Value::Bool(b) => Ok(i128::from(*b)),
        Value::String(s) => pytext::py_int(s).ok_or_else(malformed),
        _ => Err(malformed()),
    }
}

fn object(v: &Value) -> Read<&Map<String, Value>> {
    v.as_object().ok_or_else(malformed)
}

/// Python's `(x or {})`: nothing for a value that is not there or empty; a value that is
/// there must be an object.
fn dict_or_empty(v: Option<&Value>) -> Read<&Map<String, Value>> {
    static EMPTY: std::sync::LazyLock<Map<String, Value>> = std::sync::LazyLock::new(Map::new);
    match v {
        Some(v) if truthy(v) => object(v),
        _ => Ok(&EMPTY),
    }
}

/// Python's `(x or [])` iterated as rows: each must be an object.
fn rows(v: Option<&Value>) -> Read<Vec<&Map<String, Value>>> {
    match v {
        Some(Value::Array(items)) => items.iter().map(object).collect(),
        Some(v) if truthy(v) => Err(malformed()),
        _ => Ok(Vec::new()),
    }
}

fn get<'a>(m: &'a Map<String, Value>, key: &str) -> Read<&'a Value> {
    m.get(key).ok_or_else(malformed)
}

fn personal<'a>(body: &'a Value, form: &str) -> Read<&'a Map<String, Value>> {
    let body = object(body)?;
    if form == "ITR1" {
        object(get(body, "PersonalInfo")?)
    } else {
        object(get(object(get(body, "PartA_GEN1")?)?, "PersonalInfo")?)
    }
}

fn status<'a>(body: &'a Value, form: &str) -> Read<&'a Map<String, Value>> {
    let body = object(body)?;
    if form == "ITR1" {
        object(get(body, "FilingStatus")?)
    } else {
        object(get(object(get(body, "PartA_GEN1")?)?, "FilingStatus")?)
    }
}

/// `dict.get(key, default)`.
fn or(m: &Map<String, Value>, key: &str, default: &str) -> Value {
    m.get(key).cloned().unwrap_or_else(|| default.into())
}

fn employers(body: &Value) -> Read<Vec<Value>> {
    let schedule = dict_or_empty(body.get("ScheduleS"))?;
    let mut out = Vec::new();
    for s in rows(schedule.get("Salaries"))? {
        let Some(tan) = s.get("TANofEmployer").filter(|v| truthy(v)) else {
            continue;
        };
        let Some(a) = s.get("AddressDetail").filter(|v| truthy(v)) else {
            continue;
        };
        let a = object(a)?;
        out.push(json!({
            "tan": tan, "address": or(a, "AddrDetail", ""), "city": or(a, "CityOrTownOrDistrict", ""),
            "state_code": or(a, "StateCode", ""), "pin": a.get("PinCode").cloned().unwrap_or(Value::Null),
        }));
    }
    Ok(out)
}

fn filed_on(body: &Value) -> Read<Option<String>> {
    match dict_or_empty(body.get("Verification"))?.get("Date") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(malformed()),
    }
}

/// A part of the name joined into the full name must be text.
fn name_part(v: &Value) -> Read<Option<&str>> {
    match v {
        Value::String(s) if !s.is_empty() => Ok(Some(s)),
        v if truthy(v) => Err(malformed()),
        _ => Ok(None),
    }
}

fn identity(body: &Value, form: &str) -> Read<Map<String, Value>> {
    let personal = personal(body, form)?;
    let status = status(body, form)?;
    let b = object(body)?;
    let refund = if form == "ITR1" {
        object(get(b, "Refund")?)?
    } else {
        object(get(object(get(b, "PartB_TTI")?)?, "Refund")?)?
    };
    let name = object(get(personal, "AssesseeName")?)?;
    let addr = object(get(personal, "Address")?)?;
    let verification = object(get(b, "Verification")?)?;
    let signer = object(get(verification, "Declaration")?)?;
    let parts: Vec<Value> = ["FirstName", "MiddleName", "SurNameOrOrgName"]
        .iter()
        .map(|k| or(name, k, ""))
        .collect();
    let mut joined = Vec::new();
    for p in &parts {
        if let Some(text) = name_part(p)? {
            joined.push(text);
        }
    }
    let is_huf = personal.get("Status") == Some(&Value::from("H"));
    let own = |i: usize| {
        if is_huf {
            Value::from("")
        } else {
            parts[i].clone()
        }
    };
    let flag = |k: &str| status.get(k) == Some(&Value::from("Y"));

    let mut banks = Vec::new();
    for bank in rows(dict_or_empty(refund.get("BankAccountDtls"))?.get("AddtnlBankDetails"))? {
        let kind = bank.get("AccountType");
        let account_type = match kind {
            Some(Value::Array(_) | Value::Object(_)) => return Err(malformed()),
            Some(Value::String(s)) if s == "SB" => Value::from("SBA"),
            Some(Value::String(s)) if s == "CGAS" => Value::from("OTH"),
            Some(other) => other.clone(),
            None => Value::from("SBA"),
        };
        banks.push(json!({
            "bank_name": or(bank, "BankName", ""), "account_number": or(bank, "BankAccountNo", ""),
            "ifsc": or(bank, "IFSCCode", ""), "account_type": account_type,
            "is_refund_account": bank.get("UseForRefund") == Some(&Value::from("true")),
        }));
    }
    let mobile = addr
        .get("MobileNo")
        .filter(|v| truthy(v))
        .map_or_else(String::new, py_str);
    let mut sign = json!({
        "father_name": or(signer, "FatherName", ""),
        "place": or(verification, "Place", ""),
    });
    if is_huf {
        // Someone else signs: the Karta.
        sign["name"] = or(signer, "AssesseeVerName", "");
        sign["pan"] = or(signer, "AssesseeVerPAN", "");
    }
    let out = json!({
        "name": joined.join(" "),
        "first_name": own(0),
        "middle_name": own(1),
        "last_name": own(2),
        "dob": personal.get("DOB").cloned().unwrap_or(Value::Null),
        "aadhaar": or(personal, "AadhaarCardNo", ""),
        "residential_status": or(status, "ResidentialStatus", "RES"),
        "residence_condition": or(status, "ConditionsResStatus", ""),
        "company_director": flag("CompDirectorPrvYrFlg"),
        "unlisted_shares": flag("HeldUnlistedEqShrPrYrFlg"),
        "regime": if flag("OptOutNewTaxRegime") { "old" } else { "new" },
        "address": {
            "line1": or(addr, "ResidenceNo", ""), "building": or(addr, "ResidenceName", ""),
            "road": or(addr, "RoadOrStreet", ""), "line2": or(addr, "LocalityOrArea", ""),
            "city": or(addr, "CityOrTownOrDistrict", ""), "state_code": or(addr, "StateCode", ""),
            "pin": addr.get("PinCode").cloned().unwrap_or(Value::Null),
            "country_code": or(addr, "CountryCode", "91"),
            "mobile": mobile, "email": or(addr, "EmailAddress", ""),
        },
        "bank_accounts": banks,
        "verification": sign,
    });
    match out {
        Value::Object(m) => Ok(m),
        _ => Err(malformed()),
    }
}

/// A figure of Schedule CFL: a number (or a flag, as Python counts it); anything else makes
/// the file unreadable.
fn figure(v: Option<&Value>) -> Read<f64> {
    match v {
        None => Ok(0.0),
        Some(Value::Number(n)) => n.as_f64().ok_or_else(malformed),
        Some(Value::Bool(b)) => Ok(f64::from(u8::from(*b))),
        Some(_) => Err(malformed()),
    }
}

fn day(v: Option<&Value>) -> Read<Option<String>> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(malformed()),
    }
}

/// What is left of each year's loss after this return's set-off, the oldest used first.
fn losses(
    cfl: &Map<String, Value>,
    ay_year: i128,
    filed_on: Option<&str>,
    warnings: &mut Vec<String>,
) -> Read<Vec<FiledLoss>> {
    let summary = |key: &str| -> Read<&Map<String, Value>> {
        dict_or_empty(dict_or_empty(cfl.get(key))?.get("LossSummaryDetail"))
    };
    let closing = summary("TotalLossCFSummary")?;
    let mut out = Vec::new();
    for (loss_type, cell, words) in [
        (LossType::Stcl, "TotalSTCGPTILossCF", "short"),
        (LossType::Ltcl, "TotalLTCGPTILossCF", "long"),
    ] {
        let mut used = figure(summary("AdjTotBFLossInBFLA")?.get(cell))?;
        let mut rows: Vec<(i128, f64, Option<String>)> = Vec::new();
        for (i, key) in BLOCK_KEYS.iter().enumerate().rev() {
            let index = i128::try_from(i + 1).unwrap_or(0);
            // Each year's block wraps its figures in one object of its own name.
            for detail in dict_or_empty(cfl.get(*key))?.values() {
                let detail = object(detail)?;
                rows.push((
                    ay_year - index - 1,
                    figure(detail.get(cell))?,
                    day(detail.get("DateOfFiling"))?,
                ));
            }
        }
        rows.push((
            ay_year - 1,
            figure(summary("CurrentAYloss")?.get(cell))?,
            filed_on.map(str::to_owned),
        ));
        let mut total = 0.0;
        for (start, amount, filed) in rows {
            let take = if start == ay_year - 1 {
                0.0
            } else {
                used.min(amount)
            };
            used -= take;
            let left = amount - take;
            total += left;
            if left > 0.0 {
                out.push(FiledLoss {
                    fy_label: year_label(start),
                    loss_type,
                    remaining: left,
                    date_of_filing: filed,
                    expires_fy_label: year_label(start + i128::from(MAX_CARRY_YEARS)),
                });
            }
        }
        if (total - figure(closing.get(cell))?).abs() > 1.0 {
            warnings.push(format!(
                "The {words}-term losses in this return do not add up to its own carried-forward \
                 total; check them before using them"
            ));
        }
    }
    if truthy(closing.get("TotalHPPTILossCF").unwrap_or(&Value::Null))
        || truthy(closing.get("OthSrcLossRaceHorseCF").unwrap_or(&Value::Null))
    {
        warnings.push(
            "This return also carries a house property or race-horse loss, which this app cannot \
             carry forward"
                .into(),
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_al(al: &str) -> String {
        format!(
            r#"{{"ITR":{{"ITR1":{{"Form_ITR1":{{"AssessmentYear":"2026"}},"PersonalInfo":{{"PAN":"ZZZPZ9999Z",
            "AssesseeName":{{"SurNameOrOrgName":"Test"}},"Address":{{}}}},"FilingStatus":{{}},"Refund":{{}},
            "Verification":{{"Declaration":{{}}}},"ScheduleAL":{al}}}}}}}"#
        )
    }

    #[test]
    fn schedule_al_of_another_shape_is_malformed_as_in_python() {
        assert!(
            parse_filed_return(with_al(r#"{"MovableAsset":{"DepositsInBank":5}}"#).as_bytes())
                .is_ok()
        );
        for bad in [
            r#"{"MovableAsset":"x"}"#,
            r#"{"ImmovableDetails":{"a":1}}"#,
            r#"{"ImmovableDetails":["x"]}"#,
            r#"{"ImmovableDetails":[{"AddressAL":[1]}]}"#,
            r#"{"ImmovableDetails":5}"#,
            r#""x""#,
        ] {
            assert_eq!(
                parse_filed_return(with_al(bad).as_bytes())
                    .unwrap_err()
                    .to_string(),
                "Could not read this return: parts of it are missing or malformed",
                "{bad}"
            );
        }
    }

    #[test]
    fn a_file_too_large_is_refused_before_it_is_read() {
        let raw = vec![b' '; MAX_FILED_BYTES + 1];
        assert_eq!(
            parse_filed_return(&raw).unwrap_err().to_string(),
            "This file is too large to be a return"
        );
    }
}
