//! Ported from the Python helper `tests/filed_return.py`: rebuilds an ITR-2 from the facts
//! inside an existing one, and compares the two.
//!
//! Only raw facts are read (pay, interest, sales, losses, tax paid); every total is left for
//! the app to work out again.
#![allow(dead_code, clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet};

use dhan_itr::filed::parse_filed_return;
use dhan_itr::forms::get_builder;
use dhan_itr::input::ReturnInput;
use dhan_itr::labels::ay_to_fy;
use serde_json::{Map, Value, json};

use crate::itr_support::{GENERATED_ON, assemble, merged, return_input, summary};

/// The schedules compared.
pub(crate) const COMPARED: [&str; 9] = [
    "ScheduleS",
    "ScheduleCGFor23",
    "ScheduleCYLA",
    "ScheduleBFLA",
    "ScheduleCFL",
    "ScheduleVIA",
    "ScheduleOS",
    "PartB-TI",
    "PartB_TTI",
];

/// Interest under 234A/B/C is left to the official utility, so what depends on it differs.
/// Natures of pay are finer in a payslip than in a Form 16; filing dates are not figures.
/// The fair market value of foreign shares is informative; some software leaves it at zero.
pub(crate) const SKIPPED: [&str; 8] = [
    "AddressDetail",
    "FairMrktValueUnqshr",
    "IntrstPay",
    "AggregateTaxInterestLiability",
    "BalTaxPayable",
    "Refund",
    "OthersIncDtls",
    "SurchargeOnAboveCroreBeforeMarginal",
];

/// Python's `schedule_cfl._BLOCK_KEYS`, from the first earlier year to the eighth.
const BLOCK_KEYS: [&str; 8] = [
    "LossCFFromPrevYrToAY",
    "LossCFFromPrev2ndYearFromAY",
    "LossCFFromPrev3rdYearFromAY",
    "LossCFFromPrev4thYearFromAY",
    "LossCFFromPrev5thYearFromAY",
    "LossCFFromPrev6thYearFromAY",
    "LossCFFromPrev7thYearFromAY",
    "LossCFFromPrev8thYearFromAY",
];

/// Python's truth of a JSON value.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
    }
}

/// `node.get(key, {})`, also when the value is not there or empty.
fn get<'a>(node: &'a Value, key: &str) -> &'a Value {
    static EMPTY: Value = Value::Null;
    node.get(key).unwrap_or(&EMPTY)
}

fn rows(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn asset(gain: f64, sale: f64, extra: &Value) -> Value {
    merged(
        json!({"asset_name": "X", "asset_type": "MF", "gain": gain, "sale_value": sale,
               "is_slab": false, "ltcg_exempt_eligible": false, "ltcg_lots": []}),
        std::slice::from_ref(extra),
    )
}

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

/// Python's `_identity(body, "ITR2")`: what the reader of filed returns takes of who files.
fn identity(body: &Value) -> Map<String, Value> {
    let doc = json!({"ITR": {"ITR2": body}});
    let filed = parse_filed_return(&serde_json::to_vec(&doc).unwrap()).unwrap();
    let mut out = filed.identity;
    out.shift_remove("employers");
    out.shift_remove("assets_liabilities");
    out
}

/// The Form 16s: pay, TDS, the first one also the exemptions and Chapter VI-A claims.
fn salary_rows(body: &Value) -> Vec<Value> {
    let via = get(get(body, "ScheduleVIA"), "UsrDeductUndChapVIA");
    let taxes: BTreeMap<&str, Value> = rows(get(get(body, "ScheduleTDS1"), "TDSonSalary"))
        .iter()
        .map(|t| {
            (
                t["EmployerOrDeductorOrCollectDetl"]["TAN"]
                    .as_str()
                    .unwrap(),
                t["TotalTDSSal"].clone(),
            )
        })
        .collect();
    let claimed: Map<String, Value> = via
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, v)| truthy(v) && *k != "TotalChapVIADeductions" && v.is_i64())
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    rows(get(get(body, "ScheduleS"), "Salaries"))
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let tan = s.get("TANofEmployer").and_then(Value::as_str);
            json!({
                "employer_name": s["NameOfEmployer"], "employer_tan": tan.unwrap_or(""),
                "gross_salary": s["Salarys"]["GrossSalary"],
                "perquisites": s["Salarys"]["ValueOfPerquisites"],
                "profits_in_lieu": s["Salarys"]["ProfitsinLieuOfSalary"],
                "tds": tan.and_then(|t| taxes.get(t)).cloned().unwrap_or(json!(0)),
                "exemptions_10": if i == 0 { body["ScheduleS"]["AllwncExtentExemptUs10"].clone() } else { json!(0) },
                "chapter_via": if i == 0 { Value::Object(claimed.clone()) } else { json!({}) },
            })
        })
        .collect()
}

/// The return input a filed ITR-2 states.
fn input_of(body: &Value, year: i64) -> ReturnInput {
    let ay = format!("{year}-{:02}", (year + 1) % 100);
    let os = &body["ScheduleOS"];
    let own = &os["IncOthThanOwnRaceHorse"];
    let salary = salary_rows(body);
    let tds_credits: Vec<Value> = rows(get(get(body, "ScheduleTDS2"), "TDSOthThanSalaryDtls"))
        .iter()
        .map(|t| {
            let section = match t["TDSSection"].as_str().unwrap() {
                "94A" => "194A",
                "94K" => "194K",
                other => other,
            };
            json!({
                "deductor_name": t["TDSCreditName"], "tan": t["TANOfDeductor"],
                "tds": t["TaxDeductCreditDtls"]["TaxClaimedOwnHands"],
                "gross_amount": t["GrossAmount"], "section": section,
            })
        })
        .collect();
    let challans: Vec<Value> = rows(get(get(body, "ScheduleIT"), "TaxPayment"))
        .iter()
        .map(|c| {
            let serial = match &c["SrlNoOfChaln"] {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            json!({"bsr_code": c["BSRCode"], "date": c["DateDep"], "serial": serial, "amount": c["Amt"]})
        })
        .collect();
    let mut doc = Value::Object(identity(body));
    doc = merged(
        doc,
        &[json!({
            "member_id": 1, "fy_label": ay_to_fy(&ay).unwrap(), "ay_label": ay,
            "pan": body["PartA_GEN1"]["PersonalInfo"]["PAN"], "salary": salary,
            "other_income": {
                "savings_interest": own["IntrstFrmSavingBank"], "other_interest": own["IntrstFrmOthers"],
                "term_deposit_interest_override": own["IntrstFrmTermDeposit"],
                "interest_on_it_refund": own["IntrstFrmIncmTaxRefund"], "dividends": own["DividendGross"],
                "dividend_quarters": os["DividendIncUs115BBDA"]["DateRange"],
            },
            "tds_credits": tds_credits,
            "challans": challans,
        })],
    );
    return_input(doc)
}

/// Short-term and long-term sales, as the tax summary lists them.
fn gains_of(body: &Value, year: i64) -> (Vec<Value>, Vec<Value>) {
    let short = &body["ScheduleCGFor23"]["ShortTermCapGainFor23"];
    let mut stcg: Vec<Value> = rows(get(short, "EquityMFonSTT"))
        .iter()
        .filter(|r| r["MFSectionCode"] == "1A")
        .map(|r| {
            let d = &r["EquityMFonSTTDtls"];
            asset(
                f(&d["CapgainonAssets"]),
                f(&d["FullConsideration"]),
                &json!({}),
            )
        })
        .collect();
    let other = get(short, "SaleOnOtherAssets");
    if truthy(other) {
        let kind = if truthy(get(other, "FullValueConsdRecvUnqshr")) {
            "STOCK_US"
        } else {
            "MF"
        };
        stcg.push(asset(
            f(&other["CapgainonAssets"]),
            f(&other["FullConsideration"]),
            &json!({"is_slab": true, "asset_type": kind}),
        ));
    }
    let lots: Vec<Value> = rows(get(&body["Schedule112A"], "Schedule112ADtls"))
        .iter()
        .map(|r| {
            json!({
                "buy_date": "2022-01-01", "sell_date": format!("{}-06-01", year - 1), "units": 1.0,
                "jan31_2018_price": null,
                "buy_price_per_unit": r["TotalDeductions"], "sell_price_per_unit": r["TotSaleValue"],
            })
        })
        .collect();
    let ltcg: Vec<Value> = if lots.is_empty() {
        Vec::new()
    } else {
        let gain = lots
            .iter()
            .map(|x| f(&x["sell_price_per_unit"]) - f(&x["buy_price_per_unit"]))
            .sum();
        let sale = lots.iter().map(|x| f(&x["sell_price_per_unit"])).sum();
        vec![asset(
            gain,
            sale,
            &json!({"ltcg_exempt_eligible": true, "ltcg_lots": lots}),
        )]
    };
    (stcg, ltcg)
}

/// Losses brought forward, as the tax summary lists them.
fn opening_of(body: &Value, year: i64) -> Value {
    let mut opening = json!({"stcl": [], "ltcl": []});
    let cfl = get(body, "ScheduleCFL");
    for (index, key) in (1..).zip(BLOCK_KEYS) {
        for d in get(cfl, key).as_object().into_iter().flat_map(Map::values) {
            let start = year - index - 1;
            for (name, cell) in [
                ("stcl", "TotalSTCGPTILossCF"),
                ("ltcl", "TotalLTCGPTILossCF"),
            ] {
                if truthy(get(d, cell)) {
                    opening[name].as_array_mut().unwrap().push(json!({
                        "fy_label": format!("{start}-{:02}", (start + 1) % 100),
                        "remaining_inr": f(&d[cell]),
                        "date_of_filing": d.get("DateOfFiling"),
                        "expires_fy_label": "",
                    }));
                }
            }
        }
    }
    opening
}

/// The return input and the tax summary a filed ITR-2 states.
pub(crate) fn facts(body: &Value) -> (ReturnInput, Value) {
    let year = body["Form_ITR2"]["AssessmentYear"]
        .as_str()
        .unwrap()
        .parse::<i64>()
        .unwrap();
    let (stcg, ltcg) = gains_of(body, year);
    let summary = json!({"stcg": {"assets": stcg}, "ltcg": {"assets": ltcg}, "interest": {"assets": []},
                         "carryforward_opening": opening_of(body, year)});
    (input_of(body, year), summary)
}

/// The ITR-2 body the app builds from the facts of `body`.
pub(crate) fn rebuild(body: &Value) -> Value {
    let (inp, facts) = facts(body);
    let draft = assemble(&inp, &summary(facts));
    let doc = get_builder("ITR-2", &inp.ay_label)
        .unwrap()
        .build(&draft, &inp, GENERATED_ON)
        .unwrap();
    doc["ITR"]["ITR2"].clone()
}

/// Every whole number under `node` by its path, but in the cells [`SKIPPED`].
fn figures(node: &Value, path: &str, out: &mut BTreeMap<String, i64>) {
    match node {
        Value::Object(m) => {
            for (k, v) in m {
                if !SKIPPED.iter().any(|s| k.contains(s)) {
                    figures(v, &format!("{path}/{k}"), out);
                }
            }
        }
        Value::Array(items) => {
            for (i, v) in items.iter().enumerate() {
                figures(v, &format!("{path}/{i}"), out);
            }
        }
        Value::Number(n) => {
            if let Some(x) = n.as_i64() {
                out.insert(path.to_owned(), x);
            }
        }
        _ => {}
    }
}

/// Places (never amounts) where a figure is not the same. A missing cell is zero.
pub(crate) fn differences(filed: &Value, ours: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for name in COMPARED {
        let (mut a, mut b) = (BTreeMap::new(), BTreeMap::new());
        figures(get(filed, name), "", &mut a);
        figures(get(ours, name), "", &mut b);
        let places: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
        for p in places {
            let (x, y) = (
                a.get(p).copied().unwrap_or(0),
                b.get(p).copied().unwrap_or(0),
            );
            if x != y {
                out.push(format!("{name}{p} (off by {})", x.abs_diff(y)));
            }
        }
    }
    out
}
