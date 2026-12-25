//! Ported from the Python tests of the pre-filled file (the engine's part of them; the rest
//! needs the API and comes with it). All details are made up.
#![allow(clippy::unwrap_used, clippy::float_cmp)]

use dhan_itr::comparison::{ComparisonRow, OwnLosses, Use, compare, settle};
use dhan_itr::input::{AccountType, ReturnInput};
use dhan_itr::prefill::{PrefillFile, merge_prefill, parse_prefill, wrong_year};
use serde_json::{Value, json};

const PAN: &str = "ZZZPZ9999Z";
const EMPLOYER: &str = "ZZZZ99999Z";
const BANK: &str = "YYYY99999Y";

fn party(tan: &str, name: &str) -> Value {
    json!({"tan": tan, "employerOrDeductorOrCollecterName": name})
}

fn document() -> Value {
    json!({
        "personalInfo": {
            "pan": PAN, "dob": "1985-04-12", "aadhaarCardNo": "AbCdEfG1hIj2kLm3", "fatherName": "TEST FATHER",
            "assesseeName": {"firstName": "TEST", "middleName": null, "surNameOrOrgName": "TAXPAYER"},
            "assesseeVerName": "TEST TAXPAYER", "assesseVerPan": PAN,
            "address": {"residenceNo": "1 Test House", "cityOrTownOrDistrict": "Test City", "stateCode": "15",
                        "pinCode": 999999, "countryCode": "91", "mobileNo": 9999999999u64, "emailAddress": "taxpayer@example.com"},
            "orgFirmInfo": {"DateOFFormOrIncorp": "1985-04-12"}
        },
        "form26as": {
            "taxPayments": {"taxPayment": [{"bsrCode": "0000001", "dateDep": "2026-06-20", "srlNoOfChaln": 1234, "amt": 26000}]},
            "tdsOnOthThanSals": {"tdSonOthThanSal": [
                {"sectionCode": "94A", "grossAmount": 60000, "taxDeductCreditDtls": {"taxDeductedOwnHands": 6000},
                 "employerOrDeductorOrCollectDetl": party(BANK, "TEST BANK LIMITED")},
                {"sectionCode": "2AA", "grossAmount": 20000, "taxDeductCreditDtls": {"taxDeductedOwnHands": 2000},
                 "employerOrDeductorOrCollectDetl": party("XXXX99999X", "TEST PROVIDENT FUND")}]},
            "tdsOnSalaries": {"tdsOnSalary": [{"totalTDSSal": 400000, "incChrgSal": 2425000,
                "employerOrDeductorOrCollectDetl": party(EMPLOYER, "TEST EMPLOYER LIMITED")}]},
            "incomeDeductionsOthersInc": [
                {"othSrcNatureDesc": "DIV", "othSrcOthAmount": 9000}, {"othSrcNatureDesc": "SAV", "othSrcOthAmount": 15000},
                {"othSrcNatureDesc": "IFD", "othSrcOthAmount": 60000}]
        },
        "form24q": {
            "salaries": {"salary": [{"nameOfEmployer": "TEST EMPLOYER LIMITED", "tanOfEmployer": EMPLOYER,
                "addressDetail": {"addDetail": "5 Example Park", "cityOrTownOrDistrict": "Test City", "pinCode": "999998"},
                "salarys": {"salary": 2000000, "valueOfPerquisites": 480000, "profitsinLieuOfSalary": 20000}}]},
            "incomeDeductions": {"professionalTaxUs16Iii": 2500},
            "usrDeductUndChapVIAType": {"section80C": 150000, "section80CCDEmployer": 100000, "section80TTA": 10000, "section80E": 0}
        },
        "scheduleCFL": {"CarryFwdLossDetail": [{"AssessmentYear": "2023-24", "DateOfFiling": "2023-06-26",
            "StcgLossCF": 300000, "LtcgLossCF": 100000}]},
        "bankAccountDtls": [{"addtnlBankDetails": [{"bankName": "TEST BANK", "bankAccountNo": "00000000001",
            "ifsccode": "ZZZZ0000001", "AccountType": "SB", "useForRefund": "true"}]}],
        "filingStatus": {"returnFileSec": 11, "receiptNo": null, "origRetFiledDate": null},
        "incDeductionsOthIncCPC": [{"itrAy": "2026"}]
    })
}

fn read(doc: &Value) -> PrefillFile {
    parse_prefill(doc.to_string().as_bytes()).unwrap()
}

fn empty() -> ReturnInput {
    ReturnInput::new(1, "2025-26".parse().unwrap())
}

fn row<'a>(rows: &'a [ComparisonRow], key: &str) -> Option<&'a ComparisonRow> {
    rows.iter().find(|r| r.key == key)
}

#[test]
fn an_empty_return_is_filled_from_it() {
    let mut inp = empty();
    merge_prefill(&mut inp, &read(&document()));
    assert_eq!(
        (
            inp.first_name.as_str(),
            inp.last_name.as_str(),
            inp.dob.as_deref()
        ),
        ("TEST", "TAXPAYER", Some("1985-04-12"))
    );
    assert_eq!(
        (inp.address.pin, inp.address.mobile.as_deref()),
        (Some(999_999), Some("9999999999"))
    );
    assert_eq!(inp.aadhaar, "");
    assert_eq!(inp.verification["father_name"], "TEST FATHER");
    assert!(
        inp.bank_accounts[0].is_refund_account
            && inp.bank_accounts[0].account_type == AccountType::Sba
    );
    let oi = &inp.other_income;
    assert_eq!(
        (
            oi.savings_interest,
            oi.term_deposit_interest_override,
            oi.dividends
        ),
        (15_000.0, Some(60_000.0), 9_000.0)
    );
    let job = &inp.salary[0];
    assert_eq!(
        (
            job.gross_salary,
            job.perquisites,
            job.profits_in_lieu,
            job.tds
        ),
        (2_500_000.0, 480_000.0, 20_000.0, 400_000.0)
    );
    assert_eq!(
        (job.employer_city.as_str(), job.employer_pin),
        ("Test City", Some(999_998))
    );
    let tds: Vec<_> = inp
        .tds_credits
        .iter()
        .map(|t| (t.section.as_str(), t.tds))
        .collect();
    assert_eq!(tds, [("194A", 6_000.0), ("192A", 2_000.0)]);
    let challans: Vec<_> = inp
        .challans
        .iter()
        .map(|c| (c.bsr_code.as_str(), c.serial.as_str(), c.amount))
        .collect();
    assert_eq!(challans, [("0000001", "1234", 26_000.0)]);
    let offered: Vec<_> = inp
        .prefill
        .as_ref()
        .unwrap()
        .deductions
        .iter()
        .map(|(k, v)| (k.as_str(), *v))
        .collect();
    assert_eq!(
        offered,
        [
            ("Section80C", 150_000.0),
            ("Section80CCDEmployer", 100_000.0)
        ]
    );
    // A second upload doubles nothing, and basic pay typed in stays.
    inp.salary[0].basic_salary = Some(900_000.0);
    let first = inp.clone();
    merge_prefill(&mut inp, &read(&document()));
    assert_eq!(inp, first);
}

#[test]
fn what_was_typed_stays_and_shows_as_a_difference() {
    let mut inp: ReturnInput = serde_json::from_value(json!({
        "member_id": 1, "fy_label": "2025-26", "ay_label": "2026-27", "last_name": "TYPED",
        "other_income": {"savings_interest": 14000},
        "tds_credits": [{"deductor_name": "Bank", "tan": BANK, "section": "194A", "gross_amount": 50000, "tds": 5000}],
        "challans": [{"bsr_code": "0000001", "date": "2026-06-20", "serial": "01234", "amount": 26000}]
    }))
    .unwrap();
    merge_prefill(&mut inp, &read(&document()));
    assert_eq!(
        (
            inp.last_name.as_str(),
            inp.other_income.savings_interest,
            inp.challans.len()
        ),
        ("TYPED", 14_000.0, 1)
    );
    assert_eq!(
        inp.tds_credits.iter().map(|t| t.tds).collect::<Vec<_>>(),
        [5_000.0, 2_000.0]
    );
    let rows = compare(&inp, 60_000.0, 0.0, OwnLosses::default()).unwrap();
    let savings = row(&rows, "savings_interest").unwrap();
    assert_eq!(
        (
            savings.ours,
            savings.theirs,
            savings.difference,
            savings.open
        ),
        (14_000.0, 15_000.0, -1_000.0, true)
    );
    let others = row(&rows, "tds_others").unwrap();
    assert_eq!((others.ours, others.theirs), (7_000.0, 8_000.0));
    assert!(!row(&rows, "dividends").unwrap().open);
}

#[test]
fn another_year_or_document_is_refused() {
    let mut old = document();
    old["incDeductionsOthIncCPC"] = json!([{"itrAy": "2025"}]);
    let said = wrong_year(&read(&old), "2026-27").unwrap().unwrap();
    assert_eq!(
        said,
        "This file is for FY 2024-25, but this return is for FY 2025-26"
    );
    for raw in [json!({"ITR": {"ITR2": {}}}), json!([])] {
        assert!(parse_prefill(raw.to_string().as_bytes()).is_err());
    }
    let mut undated = document();
    undated["incDeductionsOthIncCPC"] = Value::Null;
    undated["filingStatus"] = json!({"origRetFiledDate": "2025-07-28", "returnFileSec": 17});
    assert_eq!(read(&undated).ay_label.as_deref(), Some("2025-26"));
    undated["filingStatus"] = Value::Null;
    assert_eq!(read(&undated).ay_label, None);
    let err = parse_prefill(b"{not json").unwrap_err().to_string();
    assert_eq!(
        err,
        "This file is not valid JSON. Choose the pre-filled .json file"
    );
}

#[test]
fn losses_start_from_the_departments_figures() {
    let mut inp = empty();
    merge_prefill(&mut inp, &read(&document()));
    let mine = OwnLosses {
        stcl: 500_000.0,
        ltcl: 0.0,
    };
    let rows = compare(&inp, 60_000.0, 0.0, mine).unwrap();
    let stcl = row(&rows, "stcl").unwrap().clone();
    assert_eq!(
        (stcl.ours, stcl.theirs, stcl.used, stcl.open),
        (500_000.0, 300_000.0, 300_000.0, false)
    );
    settle(
        &mut inp,
        &stcl,
        Use::Ours,
        None,
        "As in the filed return",
        0.0,
    )
    .unwrap();
    let rows = compare(&inp, 60_000.0, 0.0, mine).unwrap();
    assert_eq!(
        (
            row(&rows, "stcl").unwrap().used,
            row(&rows, "stcl").unwrap().open
        ),
        (500_000.0, false)
    );
    assert_eq!(row(&rows, "ltcl").unwrap().used, 100_000.0);
    // Without losses in the file, ours stay and the difference is open.
    let mut doc = document();
    doc["scheduleCFL"] = Value::Null;
    let mut inp = empty();
    merge_prefill(&mut inp, &read(&doc));
    let stcl = compare(&inp, 60_000.0, 0.0, mine)
        .unwrap()
        .into_iter()
        .find(|r| r.key == "stcl")
        .unwrap();
    assert_eq!((stcl.used, stcl.open), (500_000.0, true));
    // Losses past their eighth year are left out.
    let mut doc = document();
    doc["scheduleCFL"]["CarryFwdLossDetail"][0]["AssessmentYear"] = json!("2017-18");
    let mut inp = empty();
    merge_prefill(&mut inp, &read(&doc));
    assert!(
        row(
            &compare(&inp, 60_000.0, 0.0, OwnLosses::default()).unwrap(),
            "stcl"
        )
        .is_none()
    );
}

#[test]
fn each_difference_is_settled_by_a_choice() {
    let mut inp: ReturnInput = serde_json::from_value(json!({
        "member_id": 1, "fy_label": "2025-26", "ay_label": "2026-27",
        "other_income": {"savings_interest": 14000, "dividends": 1},
        "tds_credits": [{"deductor_name": "Bank", "tan": BANK, "section": "194A", "gross_amount": 50000, "tds": 5000}]
    }))
    .unwrap();
    merge_prefill(&mut inp, &read(&document()));
    let rows = |inp: &ReturnInput| compare(inp, 60_000.0, 0.0, OwnLosses::default()).unwrap();
    let pick = |inp: &ReturnInput, key: &str| row(&rows(inp), key).unwrap().clone();
    let savings = pick(&inp, "savings_interest");
    settle(&mut inp, &savings, Use::Theirs, None, "", 0.0).unwrap();
    assert_eq!(inp.other_income.savings_interest, 15_000.0);
    let dividends = pick(&inp, "dividends");
    let err = settle(&mut inp, &dividends, Use::Typed, Some(8_000.0), "", 0.0)
        .unwrap_err()
        .to_string();
    assert_eq!(err, "Say why the amount differs from the department's");
    settle(
        &mut inp,
        &dividends,
        Use::Typed,
        Some(8_000.0),
        "One paid twice",
        0.0,
    )
    .unwrap();
    let others = pick(&inp, "tds_others");
    settle(&mut inp, &others, Use::Theirs, None, "", 0.0).unwrap();
    let salary = pick(&inp, "salary");
    assert!(settle(&mut inp, &salary, Use::Typed, Some(5.0), "x", 0.0).is_err());
    assert!(rows(&inp).iter().all(|r| !r.open));
    let now = pick(&inp, "dividends");
    assert_eq!((now.used, now.reason.as_str()), (8_000.0, "One paid twice"));
    inp.other_income.dividends = 7_000.0;
    assert!(pick(&inp, "dividends").open);
}

#[test]
fn a_huf_is_signed_for_by_its_karta() {
    let mut doc = document();
    doc["form24q"] = Value::Null;
    doc["form26as"]["tdsOnSalaries"] = Value::Null;
    let p = &mut doc["personalInfo"];
    p["pan"] = json!("ZZZHZ9999Z");
    p["dob"] = Value::Null;
    p["assesseeName"] = json!({"surNameOrOrgName": "TEST HUF"});
    p["orgFirmInfo"] = json!({"DateOFFormOrIncorp": "2015-04-01"});
    let mut inp = empty();
    inp.name = "Test HUF".into();
    merge_prefill(&mut inp, &read(&doc));
    assert_eq!(
        (
            inp.dob.as_deref(),
            inp.name.as_str(),
            inp.last_name.as_str()
        ),
        (Some("2015-04-01"), "Test HUF", "")
    );
    assert_eq!(
        (
            inp.verification["name"].as_str(),
            inp.verification["pan"].as_str()
        ),
        ("TEST TAXPAYER", PAN)
    );
}

/// Cases the reviews found, with Python 3.13's answers where Python has one.
#[test]
fn odd_labels_and_files() {
    let file = read(&document());
    let huge = wrong_year(&file, "170141183460469231731687303715884105727-28")
        .unwrap()
        .unwrap();
    assert_eq!(
        huge,
        "This file is for FY 2025-26, but this return is for FY 170141183460469231731687303715884105726-27"
    );
    let err = wrong_year(&file, "170141183460469231731687303715884105727-100")
        .unwrap_err()
        .to_string();
    assert!(err.ends_with("End year must be start year + 1."), "{err}");
    let err = wrong_year(&file, "²⁰²⁶-27").unwrap_err().to_string();
    assert_eq!(err, "invalid literal for int() with base 10: '²⁰²⁶'");
    // `int()` refuses the separator that `str.split()` drops.
    let mut doc = document();
    doc["personalInfo"]["address"]["pinCode"] = json!("\u{1c}999999");
    assert!(parse_prefill(doc.to_string().as_bytes()).is_err());
    // Letters that Unicode 16 maps to new capitals stay as they are, as in Python.
    let mut doc = document();
    doc["personalInfo"]["pan"] = json!("zzzƛz9999z");
    assert_eq!(read(&doc).pan, "ZZZƛZ9999Z");
    // A small list where text belongs reads as Python writes it; a large one is malformed.
    let mut doc = document();
    doc["personalInfo"]["fatherName"] = json!(["A", 1]);
    assert_eq!(read(&doc).identity.verification["father_name"], "['A', 1]");
    doc["personalInfo"]["fatherName"] = json!(vec![1; 1000]);
    assert!(parse_prefill(doc.to_string().as_bytes()).is_err());
    // More rows than a return holds.
    let mut doc = document();
    doc["form26as"]["taxPayments"]["taxPayment"] =
        json!(vec![json!({"bsrCode": "0000001", "amt": 1}); 1001]);
    assert!(parse_prefill(doc.to_string().as_bytes()).is_err());
    assert!(parse_prefill(&vec![b' '; dhan_itr::prefill::MAX_PREFILL_BYTES + 1]).is_err());
}

#[test]
fn a_typed_amount_beyond_any_return_is_refused() {
    let mut inp = empty();
    merge_prefill(&mut inp, &read(&document()));
    let dividends = row(
        &compare(&inp, 60_000.0, 0.0, OwnLosses::default()).unwrap(),
        "dividends",
    )
    .unwrap()
    .clone();
    let err = settle(&mut inp, &dividends, Use::Typed, Some(1e300), "x", 0.0)
        .unwrap_err()
        .to_string();
    assert_eq!(err, "Enter an amount");
}
